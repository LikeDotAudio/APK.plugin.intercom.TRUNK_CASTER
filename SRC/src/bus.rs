// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The caster on the bus: boot, the tick loop, commands in, state out.
//!
//! WHAT REPLACED THE PAGES. The old runtime rendered its state as HTML and
//! streamed it down a WebSocket. Here the same state is the `trunk`
//! contract's RETAINED documents — one per frame (since contracts 0.8.0 the
//! frame's device, the trunks it anchors, the connections it starts and its
//! closed crosspoints folded into `trunk/Frame/{frame}`), booking, site and
//! relay binding — compared on every pass with what was last sent, so only a
//! change goes out (a frame at most once per pass), and a thing that left is
//! erased with a zero-length retained payload. What happened (crosspoint
//! deltas, GPIO, labels, gains, relay events) goes out once, unretained, as
//! an event, in sequence order.
//!
//! ONLY WHAT MOVED IS BUILT (ROAD-3469). Building, rendering and comparing
//! all ~710 frame documents every pass kept the caster at 65-98% CPU with
//! its fader stopped. A pass first compares the state a frame document is
//! made of (frames, trunks, connections, crosspoints, port names / labels,
//! last activity) with the copy it kept, by plain equality, and builds only
//! the frames whose share of it differs; an idle pass builds nothing. What
//! goes out is unchanged: the same documents, the same topics, at most once
//! per pass (`an_incremental_pass_says_what_a_full_pass_says`).
//!
//! WHAT A DOCUMENT LEAVES OUT. `endpoint` (the bus is the endpoint, contract)
//! and `seconds_since_last_connection`, which changes every second and would
//! make every frame "changed" on every pass; `last_connection.unix` carries it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use apkaudio_contracts::trunk;
use rumqttc::QoS;
use serde_json::Value;

use crate::runtime::Runtime;
use crate::sdk::labels::Label;
use crate::sdk::{Connection, Crosspoint, Frame, LastActivity, Trunk};
use crate::sdk::folders::Layout;
use crate::{Settings, self_test};

/// One publication: (topic, payload, retained).
pub type Publication = (String, Vec<u8>, bool);

/// What was last said, so a pass sends only what changed.
#[derive(Default)]
pub struct Publisher {
    pub(crate) retained: HashMap<String, String>,
    seq: BTreeMap<&'static str, u64>,
    /// Per frame: when its device and its crosspoints last changed, so a
    /// frame document restated for a connection keeps the stamps of the
    /// parts that did not move (a reader compares parts, not documents).
    stamps: HashMap<String, Stamps>,
    /// What the frame documents were last built from (ROAD-3469). A pass
    /// compares the runtime's frames, trunks, connections, crosspoints, port
    /// names / labels and last activity with this copy (plain equality: no
    /// JSON, no allocation while nothing moved) and rebuilds, renders and
    /// compares only the frames whose inputs differ. None: rebuild them all.
    seen: Option<Seen>,
    /// Frames rebuilt on the next pass whatever their inputs say (a frame
    /// document someone else erased, `forget`).
    force: HashSet<String>,
    /// The frames that had a document when they were last built: a held
    /// frame topic outside this set is not this caster's to keep.
    built: HashSet<String>,
}

/// The runtime state the frame documents are built from, as last seen.
#[derive(Default)]
struct Seen {
    frames: Vec<Frame>,
    trunks: Vec<Trunk>,
    connections: Vec<Connection>,
    crosspoints: HashSet<Crosspoint>,
    xp_seq: u64,
    port_names: BTreeMap<String, String>,
    port_labels: BTreeMap<String, Label>,
    last_activity: BTreeMap<String, LastActivity>,
}

/// The frames whose share of `old` → `new` differs, by the frames each item
/// feeds (`feeds`); false when nothing differs.
fn changed_items<'a, T: PartialEq>(old: &'a [T], new: &'a [T], feeds: impl Fn(&'a T) -> [&'a str; 2], dirty: &mut HashSet<String>) -> bool {
    if old == new {
        return false;
    }
    let group = |xs: &'a [T]| {
        let mut m: HashMap<&'a str, Vec<&'a T>> = HashMap::new();
        for x in xs {
            let [a, b] = feeds(x);
            m.entry(a).or_default().push(x);
            if b != a {
                m.entry(b).or_default().push(x);
            }
        }
        m
    };
    let (was, now) = (group(old), group(new));
    for (f, xs) in &was {
        if now.get(f) != Some(xs) {
            dirty.insert(f.to_string());
        }
    }
    dirty.extend(now.keys().filter(|f| !was.contains_key(*f)).map(|f| f.to_string()));
    true
}

/// The same for a keyed map: the frame is the key itself (`keyed`), or every
/// prefix of a `frame:port` key up to a colon.
fn changed_keys<V: PartialEq>(old: &BTreeMap<String, V>, new: &BTreeMap<String, V>, keyed: bool, dirty: &mut HashSet<String>) -> bool {
    if old == new {
        return false;
    }
    let mut mark = |k: &str| {
        if keyed {
            dirty.insert(k.to_string());
        } else {
            dirty.extend(k.match_indices(':').map(|(i, _)| k[..i].to_string()));
        }
    };
    for (k, v) in old {
        if new.get(k) != Some(v) {
            mark(k);
        }
    }
    for k in new.keys() {
        if !old.contains_key(k) {
            mark(k);
        }
    }
    true
}

#[derive(Default)]
struct Stamps {
    device: String,
    advertised_at: String,
    closed: String,
    xp_seq: u64,
    xp_at: String,
}

fn doc<T: serde::Serialize>(t: &T) -> Option<String> {
    serde_json::to_string(t).ok()
}

fn value<T: serde::Serialize>(t: &T) -> Option<Value> {
    serde_json::to_value(t).ok()
}

impl Publisher {
    /// Somebody else erased `topic` on the broker while this caster still
    /// holds the document: forget having sent it, so the next pass says it
    /// again. True when the caster did hold it.
    pub fn forget(&mut self, topic: &str) -> bool {
        let held = self.retained.remove(topic).is_some();
        if held && let Some(f) = trunk::parse_frame_doc_topic(topic) {
            self.force.insert(f);
        }
        held
    }

    /// A new broker session: forget everything said, so the next pass says
    /// every retained document again.
    pub fn clear(&mut self) {
        self.retained.clear();
        self.seen = None;
    }

    /// A pass that rebuilds every frame (what every pass did before
    /// ROAD-3469): the reference the incremental pass is tested against.
    #[cfg(test)]
    pub fn pass_full(&mut self, rt: &Runtime) -> Vec<Publication> {
        self.seen = None;
        self.pass(rt)
    }

    /// Which frames' documents may have changed since the last pass (None:
    /// all of them), and remember what they are built from now.
    fn dirty_frames(&mut self, rt: &Runtime) -> Option<HashSet<String>> {
        let st = &rt.state;
        let xp = &rt.crosspoints.current;
        let Some(seen) = self.seen.as_mut() else {
            self.seen = Some(Seen {
                frames: st.frames.clone(),
                trunks: st.trunks.clone(),
                connections: st.connections.clone(),
                crosspoints: xp.clone(),
                xp_seq: rt.crosspoints.seq,
                port_names: st.port_names.clone(),
                port_labels: st.port_labels.clone(),
                last_activity: st.last_activity.clone(),
            });
            self.force.clear();
            return None;
        };
        let mut dirty = std::mem::take(&mut self.force);
        if changed_items(&seen.frames, &st.frames, |f| [f.id.as_str(); 2], &mut dirty) {
            seen.frames = st.frames.clone();
        }
        if changed_items(&seen.trunks, &st.trunks, |t| [t.a_frame.as_str(), t.b_frame.as_str()], &mut dirty) {
            seen.trunks = st.trunks.clone();
        }
        if changed_items(&seen.connections, &st.connections, |c| [c.from_frame.as_str(), c.to_frame.as_str()], &mut dirty) {
            seen.connections = st.connections.clone();
        }
        // The set changes only in `Crosspoints::sync`, which numbers every
        // crosspoint it opens or closes: an unchanged seq is an unchanged set,
        // and the 15-30 thousand crosspoints need not be hashed to know it.
        if rt.crosspoints.seq != seen.xp_seq || seen.crosspoints.len() != xp.len() {
            seen.xp_seq = rt.crosspoints.seq;
            if seen.crosspoints != *xp {
                // A set: a crosspoint that came or went is its frame's change.
                dirty.extend(seen.crosspoints.symmetric_difference(xp).map(|x| x.frame.clone()));
                seen.crosspoints = xp.clone();
            }
        }
        if changed_keys(&seen.port_names, &st.port_names, false, &mut dirty) {
            seen.port_names = st.port_names.clone();
        }
        if changed_keys(&seen.port_labels, &st.port_labels, false, &mut dirty) {
            seen.port_labels = st.port_labels.clone();
        }
        if changed_keys(&seen.last_activity, &st.last_activity, true, &mut dirty) {
            seen.last_activity = st.last_activity.clone();
        }
        Some(dirty)
    }

    /// Every frame's folded state (contracts 0.8.0, `trunk/Frame/{frame}`),
    /// UNSTAMPED: the device without `advertised_at`, the crosspoints without
    /// `seq` / `at`, so two passes compare equal when nothing moved. A trunk
    /// sits in its `a_frame`'s document, a connection in its `from_frame`'s; a
    /// frame with nothing (no device of its own, no trunk, connection or
    /// closed crosspoint) has no document.
    pub fn frame_docs(rt: &Runtime) -> BTreeMap<String, trunk::FrameDoc> {
        Self::frame_docs_for(rt, None)
    }

    /// `frame_docs` for `only` these frames (all for None).
    fn frame_docs_for(rt: &Runtime, only: Option<&HashSet<String>>) -> BTreeMap<String, trunk::FrameDoc> {
        let want = |f: &str| only.is_none_or(|o| o.contains(f));
        let mut out: BTreeMap<String, trunk::FrameDoc> = BTreeMap::new();
        if only.is_some_and(HashSet::is_empty) {
            return out;
        }
        fn at<'a>(out: &'a mut BTreeMap<String, trunk::FrameDoc>, frame: &str) -> &'a mut trunk::FrameDoc {
            out.entry(frame.to_string()).or_insert_with(|| trunk::FrameDoc { frame: frame.to_string(), ..Default::default() })
        }
        for mut f in rt.advertisements_for(only) {
            f.endpoint = None;
            f.seconds_since_last_connection = None;
            let mut v = serde_json::to_value(&f).unwrap_or(Value::Null);
            if let Some(m) = v.as_object_mut() {
                m.remove("endpoint");
                m.remove("seconds_since_last_connection");
                m.remove("advertised_at");
            }
            at(&mut out, &f.id).device = Some(v);
        }
        for t in rt.state.trunks.iter().filter(|t| want(&t.a_frame)) {
            if let Some(v) = value(t) {
                at(&mut out, &t.a_frame).trunks.insert(t.id.clone(), v);
            }
        }
        for c in rt.state.connections.iter().filter(|c| want(&c.from_frame)) {
            if let Some(v) = value(c) {
                at(&mut out, &c.from_frame).connections.insert(c.id.clone(), v);
            }
        }
        // Crosspoints: each frame's closed set, whole, in (input, output) order,
        // ties by connection: the set's own order is arbitrary and would
        // otherwise reorder (and so "change") a document nothing moved in.
        let mut by_frame: BTreeMap<&str, Vec<&crate::sdk::Crosspoint>> = BTreeMap::new();
        for x in rt.crosspoints.current.iter().filter(|x| want(&x.frame)) {
            by_frame.entry(x.frame.as_str()).or_default().push(x);
        }
        for (frame, mut xs) in by_frame {
            xs.sort_by(|a, b| (&a.input, &a.output, &a.connection).cmp(&(&b.input, &b.output, &b.connection)));
            let closed: Vec<Value> =
                xs.iter().map(|x| serde_json::json!({"input": x.input, "output": x.output, "connection": x.connection})).collect();
            at(&mut out, frame).crosspoints = Some(serde_json::json!({"frame": frame, "closed": closed}));
        }
        // A frame id that is not one topic segment cannot be said (the contract refuses it).
        out.retain(|f, _| apkaudio_contracts::topics::is_segment(f));
        out
    }

    /// Every retained document but the frames', keyed by topic.
    pub(crate) fn other_documents(rt: &Runtime) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut put = |topic: Result<(String, bool), apkaudio_contracts::topics::TopicError>, body: Option<String>| {
            if let (Ok((t, _)), Some(b)) = (topic, body) {
                out.insert(t, b);
            }
        };
        for b in &rt.bookings.list {
            put(trunk::booking_topic(&b.id), doc(b));
        }
        for s in &rt.sites.sites {
            put(trunk::site_topic(&s.slug), doc(s));
        }
        for m in &rt.relay.matrices {
            for b in m.bindings.values() {
                put(trunk::relay_binding_topic(&b.matrix, b.port), doc(b));
            }
        }
        out
    }

    /// Every retained document the runtime implies now, keyed by topic
    /// (frame documents unstamped).
    pub fn documents(rt: &Runtime) -> BTreeMap<String, String> {
        let mut out = Self::other_documents(rt);
        for (frame, d) in Self::frame_docs(rt) {
            if let Ok((t, _)) = trunk::frame_doc_topic(&frame) {
                out.insert(t, trunk::render_frame_doc(&d));
            }
        }
        out
    }

    /// Stamp a frame document about to be sent: the device's `advertised_at`
    /// and the crosspoints' `seq` / `at` move only when that part moved.
    fn stamp(&mut self, mut d: trunk::FrameDoc, xp_seq: u64, now: &str) -> trunk::FrameDoc {
        let st = self.stamps.entry(d.frame.clone()).or_default();
        if let Some(Value::Object(m)) = d.device.as_mut() {
            let key = Value::Object(m.clone()).to_string();
            if st.device != key || st.advertised_at.is_empty() {
                st.device = key;
                st.advertised_at = now.to_string();
            }
            m.insert("advertised_at".into(), st.advertised_at.clone().into());
        } else {
            st.device.clear();
        }
        if let Some(Value::Object(m)) = d.crosspoints.as_mut() {
            let key = m.get("closed").map(Value::to_string).unwrap_or_default();
            if st.closed != key || st.xp_at.is_empty() {
                st.closed = key;
                st.xp_seq = xp_seq;
                st.xp_at = now.to_string();
            }
            m.insert("seq".into(), st.xp_seq.into());
            m.insert("at".into(), st.xp_at.clone().into());
        } else {
            st.closed.clear();
        }
        d
    }

    /// The changes since the last pass: new and changed documents (a frame
    /// document at most once per pass, however much of it moved), erased
    /// ones, and every event newer than the last one sent.
    pub fn pass(&mut self, rt: &Runtime) -> Vec<Publication> {
        let mut out = Vec::new();
        let dirty = self.dirty_frames(rt);
        let rebuilt = |f: &str| dirty.as_ref().is_none_or(|d| d.contains(f));
        let frames = Self::frame_docs_for(rt, dirty.as_ref());
        match &dirty {
            None => self.built = frames.keys().cloned().collect(),
            Some(d) => {
                for f in d {
                    if frames.contains_key(f) {
                        self.built.insert(f.clone());
                    } else {
                        self.built.remove(f);
                    }
                }
            }
        }
        let other = Self::other_documents(rt);
        // What left: a held frame document whose frame was rebuilt and has
        // none now; any other held document the runtime no longer implies.
        let gone: Vec<String> = self
            .retained
            .keys()
            .filter(|t| match trunk::parse_frame_doc_topic(t) {
                Some(f) => if rebuilt(&f) { !frames.contains_key(&f) } else { !self.built.contains(&f) },
                None => !other.contains_key(*t),
            })
            .cloned()
            .collect();
        for t in gone {
            self.retained.remove(&t);
            if let Some(f) = trunk::parse_frame_doc_topic(&t) {
                self.stamps.remove(&f);
            }
            out.push((t, Vec::new(), true));
        }
        let xp_seq = rt.crosspoints.seq;
        let at = crate::util::now_iso();
        // In topic order, as one map of every document would give them.
        let mut changed: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (t, body) in other {
            if self.retained.get(&t) == Some(&body) {
                continue;
            }
            changed.insert(t.clone(), body.clone().into_bytes());
            self.retained.insert(t, body);
        }
        for (frame, d) in frames {
            let Ok((t, _)) = trunk::frame_doc_topic(&frame) else { continue };
            let body = trunk::render_frame_doc(&d);
            if self.retained.get(&t) == Some(&body) {
                continue;
            }
            let sent = trunk::render_frame_doc(&self.stamp(d, xp_seq, &at));
            changed.insert(t.clone(), sent.into_bytes());
            self.retained.insert(t, body);
        }
        out.extend(changed.into_iter().map(|(t, b)| (t, b, true)));
        self.events(rt, &mut out);
        out
    }

    fn events(&mut self, rt: &Runtime, out: &mut Vec<Publication>) {
        fn emit<'a, E: serde::Serialize + 'a>(
            seqs: &mut BTreeMap<&'static str, u64>,
            out: &mut Vec<Publication>,
            kind: &'static str,
            items: impl Iterator<Item = (u64, &'a E)>,
        ) {
            let Ok((topic, _)) = trunk::event_topic(kind) else { return };
            let last = seqs.get(kind).copied();
            let mut high = last.unwrap_or(0);
            for (seq, e) in items {
                // The first pass after boot sends nothing old: events are news.
                // Only news is serialized (ROAD-3469: the whole backlog was, every pass).
                if last.is_some_and(|l| seq > l)
                    && let Some(b) = doc(e)
                {
                    out.push((topic.clone(), b.into_bytes(), false));
                }
                high = high.max(seq);
            }
            seqs.insert(kind, high);
        }
        let seqs = &mut self.seq;
        emit(seqs, out, "Crosspoint", rt.crosspoints.recent.iter().map(|e| (e.seq, e)));
        emit(seqs, out, "Gpio", rt.recent_gpio.iter().map(|e| (e.seq, e)));
        emit(seqs, out, "Label", rt.recent_labels.iter().map(|e| (e.seq, e)));
        emit(seqs, out, "Gain", rt.recent_gains.iter().map(|e| (e.seq, e)));
        emit(seqs, out, "Relay", rt.recent_relay_events.iter().map(|e| (e.seq, e)));
    }
}

/// The replayed retained topics this caster does not hold: left by an earlier
/// run (or anyone else), so they are erased. A topic it holds is kept even if
/// its body differs — the next pass sends what changed.
pub fn stale_topics(heard: &[String], docs: &BTreeMap<String, String>, views: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = heard.iter().filter(|t| !docs.contains_key(*t) && !views.contains_key(*t)).cloned().collect();
    out.sort();
    out.dedup();
    out
}

/// The caster's own panel: one device, `trunk_caster/Device/Caster/<site>/<field>`.
pub fn panel_leaves(rt: &Runtime, site: &str) -> Vec<Publication> {
    let key = trunk::slugify(site);
    let key = if key.is_empty() { "caster".to_string() } else { key };
    let remotes = rt.remote_list();
    let fields: Vec<(&str, String)> = vec![
        ("last_online", "-1".into()),
        ("model", "Trunk-Caster".into()),
        ("name", site.to_string()),
        ("protocols", rt.repertoire.protocols.len().to_string()),
        ("frames", rt.state.frames.len().to_string()),
        ("trunks", rt.state.trunks.len().to_string()),
        ("connections", rt.state.connections.len().to_string()),
        ("crosspoints", rt.crosspoints.current.len().to_string()),
        ("bookings", rt.bookings.list.len().to_string()),
        ("remote_frames", remotes.len().to_string()),
        ("wardbeck", rt.wb_endpoint.clone().unwrap_or_else(|| "off".into())),
        ("clock", rt.clock()),
        ("speed", format!("{}", rt.fader.speed)),
        ("running", rt.fader.running.to_string()),
        ("granted", rt.state.counters.granted.to_string()),
        ("denied", rt.state.counters.denied.to_string()),
    ];
    fields
        .into_iter()
        .filter_map(|(f, v)| {
            apkaudio_contracts::topics::protocols(self_test::MODULE, &["Device", "Caster", &key, f])
                .ok()
                .map(|t| (t, v.into_bytes(), false))
        })
        .collect()
}

/// One line for `incoming/detail`: what the caster is doing, honestly.
pub fn detail(rt: &Runtime, twin: bool) -> String {
    format!(
        "{} protocols → {} frames; {} trunks, {} connections, {} crosspoints closed; {} remote frames on Ward-Beck {}; MQTT twin {}; clock {}",
        rt.repertoire.protocols.len(),
        rt.state.frames.len(),
        rt.state.trunks.len(),
        rt.state.connections.len(),
        rt.crosspoints.current.len(),
        rt.remote_list().len(),
        rt.wb_endpoint.clone().unwrap_or_else(|| "(off)".into()),
        if twin { "on" } else { "off" },
        rt.clock(),
    )
}

/// Boot the runtime on the state volume.
pub fn boot(s: &Settings) -> Result<Runtime, String> {
    let root = std::path::PathBuf::from(&s.state_dir);
    std::fs::create_dir_all(&root).map_err(|e| format!("state_dir {}: {e}", root.display()))?;
    let (written, kept) = crate::seed::lay(&root).map_err(|e| format!("seed onto {}: {e}", root.display()))?;
    eprintln!("🌱 [TRUNK_CASTER] seed laid on {}: {written} written, {kept} operator file(s) kept", root.display());
    let endpoint = apkaudio_contracts::trunk::caster_wildcard();
    Runtime::boot(Layout::new(root), s.shape, endpoint, s.site.clone()).map_err(|e| format!("boot: {e}"))
}

/// The agent's whole life. Blocking.
pub fn run(s: &Settings, mqtt_host: &str, mqtt_port: u16) {
    let mut rt = match boot(s) {
        Ok(rt) => rt,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [TRUNK_CASTER] {why}");
            apk_plugin_runner::loopback::fatal(why);
            return;
        }
    };
    let broker = format!("{mqtt_host}:{mqtt_port}");
    if let Some(port) = s.wb_port {
        let addr = format!("{}:{port}", s.wb_bind);
        match rt.listen_wb(&addr) {
            Ok(()) => eprintln!("📞 [TRUNK_CASTER] Ward-Beck port open on {addr}"),
            Err(e) => apk_plugin_runner::elog!(warn, "⚠️  [TRUNK_CASTER] Ward-Beck port not opened on {addr}: {e}"),
        }
        if s.mqtt_twin {
            rt.hub.attach_mqtt(&broker, &format!("apkaudio-trunk-caster-wb-{}", std::process::id()), s.batch, s.batch_max);
        }
    }
    if s.voices {
        crate::voices::Voices::listen(&rt.voices, &broker, &format!("apkaudio-trunk-caster-voice-{}", std::process::id()));
    }
    let rt = Arc::new(Mutex::new(rt));

    // The bus connection: commands in, documents and results out.
    let mut options = rumqttc::MqttOptions::new(format!("apkaudio-trunk-caster-{}", std::process::id()), mqtt_host, mqtt_port);
    options.set_keep_alive(Duration::from_secs(30));
    options.set_max_packet_size(1 << 20, 1 << 20);
    if let Some((u, p)) = apkaudio_contracts::broker_auth::credentials() {
        options.set_credentials(u, p);
    }
    let (client, mut connection) = rumqttc::Client::new(options, 4096);
    let (command_topic, _) = trunk::command_topic();
    let (result_topic, _) = trunk::result_topic();
    let resend = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // THE READBACK (ROAD-3453). A retained document lives on the broker, not
    // here: another client clearing it (`-r -n`, a fixture cleanup) leaves the
    // caster believing it was said. The caster listens to its own retained
    // families and, when one of them is emptied while it still holds the
    // document, says it again on the next pass. Its own erasures arrive too,
    // and find nothing held.
    let erased: Arc<Mutex<Vec<String>>> = Arc::default();
    // And the other way round: at subscribe the broker replays every retained
    // document in those families. One this caster does not hold was left by an
    // earlier run (or by anyone): it is stale, and the caster erases it — the
    // publisher only ever erases what it sent itself.
    let replayed: Arc<Mutex<Vec<String>>> = Arc::default();
    // The 0.7.0 per-device-frame / per-trunk / per-connection / per-crosspoint
    // families are subscribed too, though this caster no longer writes them
    // (contracts 0.8.0 folds them into `Frame/+`): whatever an older caster
    // left there is replayed once at subscribe, held by nobody, and so erased
    // as stale, once. Nothing writes them after that.
    let readback: Vec<String> = ["Frame/+", "Device/Frame/+", "Trunk/+", "Connection/+", "Crosspoint/+", "Booking/+", "Site/+", "Relay/+/+", "View/#"]
        .iter()
        .map(|f| format!("{}{f}", trunk::caster_wildcard().trim_end_matches('#')))
        .collect();
    {
        let (client, rt, resend, erased, replayed) = (client.clone(), rt.clone(), resend.clone(), erased.clone(), replayed.clone());
        let command_topic = command_topic.clone();
        let readback = readback.clone();
        std::thread::spawn(move || {
            for event in connection.iter() {
                match event {
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                        let _ = client.try_subscribe(command_topic.clone(), QoS::AtLeastOnce);
                        for f in &readback {
                            let _ = client.try_subscribe(f.clone(), QoS::AtMostOnce);
                        }
                        // A new session: say every retained document again.
                        resend.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) if p.topic == command_topic => {
                        // A retained command is a stale order, not a request.
                        if p.retain {
                            continue;
                        }
                        let answer = {
                            let mut rt = rt.lock().unwrap_or_else(|e| e.into_inner());
                            crate::command::answer(&mut rt, &p.payload)
                        };
                        apk_plugin_runner::loopback::published(client.try_publish(result_topic.clone(), QoS::AtLeastOnce, false, answer.into_bytes()).is_ok());
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) if p.payload.is_empty() => {
                        erased.lock().unwrap_or_else(|e| e.into_inner()).push(p.topic.clone());
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) if p.retain => {
                        replayed.lock().unwrap_or_else(|e| e.into_inner()).push(p.topic.clone());
                    }
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_secs(2)),
                }
            }
        });
    }

    let mut publisher = Publisher::default();
    let mut views = crate::views::ViewPublisher::default();
    let (mut last, mut last_publish, mut last_restate) = (Instant::now(), Instant::now() - s.publish, Instant::now() - s.restate);
    let mut last_views = Instant::now() - s.views;
    loop {
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64();
        last = now;
        let writes = {
            let mut g = rt.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = g.tick(dt) {
                apk_plugin_runner::elog!(warn, "⚠️  [TRUNK_CASTER] tick: {e}");
            }
            g.take_writes()
        };
        // Disk I/O with the lock released, as the old run loop did.
        for p in Runtime::flush(writes) {
            let _ = std::fs::remove_file(p);
        }
        if resend.swap(false, std::sync::atomic::Ordering::Relaxed) {
            publisher.clear();
            views.clear();
        }
        let gone: Vec<String> = std::mem::take(&mut *erased.lock().unwrap_or_else(|e| e.into_inner()));
        let mut restored = 0usize;
        for t in &gone {
            if publisher.forget(t) || views.forget(t) {
                restored += 1;
            }
        }
        if restored > 0 {
            eprintln!("♻️  [TRUNK_CASTER] {restored} retained document(s) were erased by another client; saying them again");
        }
        let heard: Vec<String> = std::mem::take(&mut *replayed.lock().unwrap_or_else(|e| e.into_inner()));
        if !heard.is_empty() {
            let stale = {
                let g = rt.lock().unwrap_or_else(|e| e.into_inner());
                stale_topics(&heard, &Publisher::documents(&g), &crate::views::documents(&g))
            };
            for t in &stale {
                apk_plugin_runner::loopback::published(client.try_publish(t.clone(), QoS::AtLeastOnce, true, Vec::new()).is_ok());
            }
            if !stale.is_empty() {
                eprintln!("🧹 [TRUNK_CASTER] {} retained document(s) on the broker are not this caster's state; erased", stale.len());
            }
        }
        if last_publish.elapsed() >= s.publish {
            last_publish = Instant::now();
            let out = {
                let g = rt.lock().unwrap_or_else(|e| e.into_inner());
                publisher.pass(&g)
            };
            for (t, body, retain) in out {
                apk_plugin_runner::loopback::published(client.try_publish(t, if retain { QoS::AtLeastOnce } else { QoS::AtMostOnce }, retain, body).is_ok());
            }
        }
        if last_views.elapsed() >= s.views {
            last_views = Instant::now();
            let out = {
                let g = rt.lock().unwrap_or_else(|e| e.into_inner());
                views.pass(&g)
            };
            for (t, body, retain) in out {
                apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, retain, body).is_ok());
            }
        }
        if last_restate.elapsed() >= s.restate {
            last_restate = Instant::now();
            let (detail, panel) = {
                let g = rt.lock().unwrap_or_else(|e| e.into_inner());
                (detail(&g, s.mqtt_twin), panel_leaves(&g, &s.site))
            };
            let state = apkaudio_contracts::agent_state::AgentReport::listening(self_test::MODULE, &detail)
                .and_then(|r| r.publications())
                .unwrap_or_default();
            for (t, payload, retain) in state {
                apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtMostOnce, retain, payload).is_ok());
            }
            for (t, body, retain) in panel {
                apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtMostOnce, retain, body).is_ok());
            }
        }
        apk_plugin_runner::tick();
        let spent = now.elapsed();
        if spent < s.tick {
            std::thread::sleep(s.tick - spent);
        }
    }
}
