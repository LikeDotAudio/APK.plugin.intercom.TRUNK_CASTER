//! The Ward-Beck port: remote frames (the per-protocol simulator
//! containers, later real frames) connect over TCP and speak crosspoint
//! lines, newline terminated.
//!
//! * A remote announces the frames it hosts by sending a CHECKIN line per
//!   frame. From then on the caster sends it every CLOSE/OPEN line for
//!   those frames, starting with a full state.
//! * The remote echoes every line it applied: that is its acknowledgement.
//! * The remote checks in periodically (CHECKIN header then CLOSE lines);
//!   the caster records what it reports and compares.
//! * With a broker configured (`TRUNK_MQTT`), every line sent down the port
//!   is also published to MQTT. The remote applies a line only when both
//!   copies agree, then acks over MQTT too; lone copies come back as
//!   rejects. See `crate::sdk::mqtt`.
//! * Since contracts 0.6.0 (ROAD-3457) the MQTT copies travel in BATCHES, and
//!   since 0.7.0 (ROAD-3467) one batch per PROTOCOL: every frame's twins of a
//!   protocol collect in a `trunk::Batcher` as (frame, line) and leave as one
//!   `trunk_sim/{protocol}/Frames/line` message `{"lines": {"<frame>": [...]}}`
//!   once the oldest has waited `batch_ms`, or at once at `batch_max` entries;
//!   a flusher thread checks every few milliseconds, so the final partial batch
//!   always goes. Acks arrive batched the same way (`…/Frames/ack`) and are
//!   counted per line, onto their frame; a 0.6.0 sim's per-frame
//!   `…/Frame/{frame}/ack` is still read for one release.

use crate::util;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use apkaudio_contracts::trunk::{self, Batcher};
use crate::sdk::mqtt;
use crate::sdk::wardbeck::Line;
use crate::sdk::RemoteFrame;

struct Client {
    id: u64,
    peer: String,
    stream: TcpStream,
    frames: HashSet<String>,
    alive: bool,
}

#[derive(Default)]
struct HubState {
    clients: Vec<Client>,
    /// (client id, line) received, drained by the runtime each tick.
    inbox: VecDeque<(u64, Line)>,
    bad_lines: u64,
    next_id: u64,
    /// The parallel transport, when a broker is configured.
    mqtt: Option<mqtt::Link>,
    /// The twins waiting for their protocol's batch to be due, as (frame, line)
    /// (contracts 0.7.0). Present exactly when the parallel transport is on.
    twins: Option<Batcher<(String, String)>>,
    /// Ack payloads that were not a batch (counted, never a panic).
    bad_acks: u64,
    /// Frame id → protocol, for MQTT topics.
    protocol_of: HashMap<String, String>,
}

/// Shared between the listener threads and the runtime.
#[derive(Clone, Default)]
pub struct Hub {
    state: Arc<Mutex<HubState>>,
}

/// What the runtime learned about remote frames.
#[derive(Default)]
pub struct Remotes {
    pub frames: HashMap<String, RemoteFrame>,
    pub lines_in: u64,
}

pub enum Event {
    /// A remote announced (or re-announced) that it hosts `frame`.
    Announce { client: u64, frame: String },
    /// A remote echoed a line we sent: an acknowledgement.
    Ack,
    /// A remote checked in with its full state; the lines follow as acks.
    Checkin { frame: String, reported_closed: usize },
}

impl Hub {
    /// Run MQTT in parallel with the Ward-Beck port: publish every line to
    /// `broker`, batched per protocol (`window`, `cap`), and listen for the
    /// remotes' acks (per protocol, and a 0.6.0 sim's per frame) and rejects.
    pub fn attach_mqtt(&self, broker: &str, client_id: &str, window: Duration, cap: usize) {
        let filters = vec![mqtt::protocol_filter("ack"), mqtt::leaf_filter("ack"), mqtt::leaf_filter("reject")];
        let link = mqtt::Link::start(broker, client_id, filters);
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.mqtt = Some(link);
            st.twins = Some(Batcher::new(window, cap));
        }
        // The flusher: a batch is due `window` after its oldest line, whether
        // or not another line comes. A fifth of the window (≥ 5 ms) keeps a
        // twin's wait within 1.2 × the window.
        let hub = self.clone();
        let every = (window / 5).max(Duration::from_millis(5));
        thread::spawn(move || {
            loop {
                thread::sleep(every);
                hub.flush_twins(Instant::now());
            }
        });
    }

    /// Publish every twin batch due by `now`. The number of messages sent.
    pub fn flush_twins(&self, now: Instant) -> usize {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let due = st.twins.as_mut().map(|b| b.due(now)).unwrap_or_default();
        Self::publish_batches(&st, due)
    }

    fn publish_batches(st: &HubState, batches: Vec<(String, Vec<(String, String)>)>) -> usize {
        let Some(link) = &st.mqtt else { return 0 };
        let mut n = 0;
        for (topic, entries) in batches {
            if !entries.is_empty() {
                link.publish(&topic, &trunk::render_protocol_line_batch(&trunk::by_frame(entries)));
                n += 1;
            }
        }
        n
    }

    pub fn mqtt_stats(&self) -> Option<mqtt::LinkStats> {
        self.state.lock().ok()?.mqtt.as_ref().map(|l| l.stats())
    }

    /// Add a line's MQTT copy for `frame` to its protocol's batch, under the
    /// frame; a batch that reached the cap goes at once, the rest when the
    /// flusher finds it due.
    fn publish(st: &mut HubState, frame: &str, line: &Line) {
        let Some(proto) = st.protocol_of.get(frame) else { return };
        let topic = mqtt::protocol_line_topic(proto);
        let Some(twins) = st.twins.as_mut() else { return };
        if let Some(full) = twins.push(&topic, (frame.to_string(), line.to_string()), Instant::now()) {
            Self::publish_batches(st, vec![full]);
        }
    }

    /// Start listening. Each connection gets a reader thread that parses
    /// lines into the inbox.
    pub fn listen(&self, addr: &str) -> io::Result<()> {
        let listener = TcpListener::bind(addr)?;
        let hub = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_else(|_| "?".into());
                let id = {
                    let mut st = hub.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.next_id += 1;
                    let id = st.next_id;
                    if let Ok(w) = stream.try_clone() {
                        st.clients.push(Client { id, peer: peer.clone(), stream: w, frames: HashSet::new(), alive: true });
                    }
                    id
                };
                let hub = hub.clone();
                thread::spawn(move || hub.read_loop(id, stream));
            }
        });
        Ok(())
    }

    fn read_loop(&self, id: u64, stream: TcpStream) {
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let Ok(text) = line else { break };
            if text.trim().is_empty() {
                continue;
            }
            // TRAFFIC, counted for the loopback telemetry (ROAD-3478): one
            // line a remote frame sent down the Ward-Beck port, parseable or not.
            apk_plugin_runner::loopback::packet_received();
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match Line::parse(&text) {
                Ok(l) => st.inbox.push_back((id, l)),
                Err(_) => st.bad_lines += 1,
            }
            if st.inbox.len() > 50_000 {
                st.inbox.pop_front();
            }
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = st.clients.iter_mut().find(|c| c.id == id) {
            c.alive = false;
        }
    }

    /// Drain received lines into events, updating client→frame ownership.
    /// `by_protocol` resolves wildcard announces (`FRAME = dante-*`: "I host
    /// every dante frame") to the actual frame ids.
    pub fn drain(&self, remotes: &mut Remotes, by_protocol: &HashMap<String, Vec<String>>) -> Vec<Event> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.mqtt.is_some() && st.protocol_of.len() != by_protocol.values().map(Vec::len).sum::<usize>() {
            st.protocol_of = by_protocol.iter().flat_map(|(p, fs)| fs.iter().map(move |f| (f.clone(), p.clone()))).collect();
        }
        // The parallel transport: acks and rejects from the remotes.
        let msgs = st.mqtt.as_ref().map(|l| l.drain()).unwrap_or_default();
        Self::wire(&mut st, remotes, msgs);
        let mut events = Vec::new();
        while let Some((cid, line)) = st.inbox.pop_front() {
            remotes.lines_in += 1;
            let now = util::now_iso();
            let Some(client) = st.clients.iter_mut().find(|c| c.id == cid) else { continue };
            if line.is_checkin() {
                if line.frame == "*" {
                    continue;
                }
                let frames: Vec<String> = match line.frame.strip_suffix("-*") {
                    Some(proto) => by_protocol.get(proto).cloned().unwrap_or_default(),
                    None => vec![line.frame.clone()],
                };
                let reported: usize = line.output.parse().unwrap_or(0);
                // "<when> @<host>": the host (container name) the simulator
                // announced itself from.
                let host: Option<String> = line.input_name.rsplit_once('@').map(|(_, h)| h.trim().to_string()).filter(|h| !h.is_empty());
                for frame in frames {
                    let first = !client.frames.contains(&frame);
                    client.frames.insert(frame.clone());
                    let peer = client.peer.clone();
                    let r = remotes.frames.entry(frame.clone()).or_insert_with(|| RemoteFrame {
                        frame: frame.clone(),
                        peer: peer.clone(),
                        connected_at: now.clone(),
                        last_seen: now.clone(),
                        last_checkin: None,
                        reported_closed: 0,
                        lines_sent: 0,
                        acks: 0,
                        checkins: 0,
                        mqtt_acks: 0,
                        rejects: 0,
                        connected: true,
                        host: host.clone(),
                    });
                    if !r.connected || r.peer != peer {
                        r.connected_at = now.clone();
                        r.peer = peer;
                        r.connected = true;
                    }
                    if host.is_some() {
                        r.host = host.clone();
                    }
                    r.last_seen = now.clone();
                    if first {
                        events.push(Event::Announce { client: cid, frame });
                    } else {
                        r.last_checkin = Some(now.clone());
                        r.reported_closed = reported;
                        r.checkins += 1;
                        events.push(Event::Checkin { frame, reported_closed: reported });
                    }
                }
            } else if client.frames.contains(&line.frame) {
                if let Some(r) = remotes.frames.get_mut(&line.frame) {
                    r.acks += 1;
                    r.last_seen = now;
                }
                events.push(Event::Ack);
            }
        }
        // Mark remotes whose client went away.
        let dead: Vec<String> = st
            .clients
            .iter()
            .filter(|c| !c.alive)
            .flat_map(|c| c.frames.iter().cloned())
            .collect();
        for f in dead {
            if let Some(r) = remotes.frames.get_mut(&f) {
                r.connected = false;
            }
        }
        st.clients.retain(|c| c.alive);
        events
    }

    /// What came back over the parallel transport: acks (a batch, counted per
    /// line onto its frame) and rejects (one per message), onto the remote frames.
    fn wire(st: &mut HubState, remotes: &mut Remotes, msgs: Vec<(String, String)>) {
        for (topic, payload) in msgs {
            // A protocol's batch of acks (contracts 0.7.0): every frame's, counted onto it.
            if let Some((protocol, leaf)) = trunk::parse_sim_protocol_topic(&topic) {
                if leaf != "ack" {
                    continue;
                }
                match trunk::parse_protocol_ack_batch(&payload) {
                    Ok(by) => {
                        for (frame, acks) in by {
                            if let Some(r) = remotes.frames.get_mut(&frame) {
                                r.mqtt_acks += acks.len() as u64;
                            }
                        }
                    }
                    Err(why) => {
                        st.bad_acks += 1;
                        if st.bad_acks <= 20 || st.bad_acks.is_multiple_of(100) {
                            apk_plugin_runner::elog!(warn, "remote {protocol}: ack batch refused (#{}) {why}", st.bad_acks);
                        }
                    }
                }
                continue;
            }
            let Some((_, frame, kind)) = mqtt::parse_topic(&topic) else { continue };
            let Some(r) = remotes.frames.get_mut(&frame) else { continue };
            match kind.as_str() {
                // A 0.6.0 sim's per-frame batch of acks: one per applied line.
                "ack" => match trunk::parse_ack_batch(&payload) {
                    Ok(acks) => r.mqtt_acks += acks.len() as u64,
                    Err(why) => {
                        st.bad_acks += 1;
                        if st.bad_acks <= 20 || st.bad_acks.is_multiple_of(100) {
                            apk_plugin_runner::elog!(warn, "remote {frame}: ack batch refused (#{}) {why}", st.bad_acks);
                        }
                    }
                },
                "reject" => {
                    r.rejects += 1;
                    if r.rejects <= 20 || r.rejects % 100 == 0 {
                        apk_plugin_runner::elog!(warn, "remote {frame} rejected (#{}) {payload}", r.rejects);
                    }
                }
                _ => {}
            }
        }
    }

    /// Send a line to whichever remote hosts `frame`. Returns true if sent.
    pub fn send(&self, frame: &str, line: &Line, remotes: &mut Remotes) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Both copies go only to a frame a remote hosts, so a twin is never
        // published to a frame whose Ward-Beck copy has nowhere to go.
        if !st.clients.iter().any(|c| c.alive && c.frames.contains(frame)) {
            return false;
        }
        Self::publish(&mut st, frame, line);
        let Some(client) = st.clients.iter_mut().find(|c| c.alive && c.frames.contains(frame)) else { return false };
        let ok = writeln!(client.stream, "{line}").and_then(|_| client.stream.flush()).is_ok();
        if !ok {
            client.alive = false;
        } else if let Some(r) = remotes.frames.get_mut(frame) {
            r.lines_sent += 1;
        }
        ok
    }

    /// Send a batch to one client by id (used for the full state after an
    /// announce).
    pub fn send_to(&self, client: u64, lines: &[Line], remotes: &mut Remotes) -> usize {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(hosted) = st.clients.iter().find(|c| c.id == client && c.alive).map(|c| c.frames.clone()) else { return 0 };
        for l in lines {
            // An end-to-end line may be in the state for its far end: its
            // twin goes on the topic of the end this client hosts.
            let frame = if hosted.contains(&l.frame) || l.is_local() { &l.frame } else { &l.out_frame };
            Self::publish(&mut st, frame, l);
        }
        let Some(c) = st.clients.iter_mut().find(|c| c.id == client && c.alive) else { return 0 };
        let mut n = 0;
        for l in lines {
            if writeln!(c.stream, "{l}").is_err() {
                c.alive = false;
                break;
            }
            n += 1;
            if let Some(r) = remotes.frames.get_mut(&l.frame) {
                r.lines_sent += 1;
            }
        }
        let _ = c.stream.flush();
        n
    }

    pub fn bad_lines(&self) -> u64 {
        self.state.lock().map(|s| s.bad_lines).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: usize, frame: &str) -> Line {
        Line::parse(&format!("HQ,{frame},U{n:02},A,CLOSE,B,U{:02},{frame},HQ", n + 1)).unwrap()
    }

    fn twinning(window_ms: u64, cap: usize) -> HubState {
        let mut st = HubState { twins: Some(Batcher::new(Duration::from_millis(window_ms), cap)), ..Default::default() };
        st.protocol_of.insert("dante-01".into(), "dante".into());
        st.protocol_of.insert("dante-02".into(), "dante".into());
        st.protocol_of.insert("sip-02".into(), "sip".into());
        st
    }

    /// ROAD-3467 / contracts 0.7.0: lines to several frames of one protocol
    /// inside one window are ONE `…/Frames/line` message, each frame's lines
    /// under it in TCP order; another protocol is another message.
    #[test]
    fn a_protocols_twins_in_one_window_are_one_batch() {
        let mut st = twinning(100, 200);
        let t0 = Instant::now();
        let a: Vec<Line> = (0..37).map(|n| line(n, "dante-01")).collect();
        let a2: Vec<Line> = (0..4).map(|n| line(n, "dante-02")).collect();
        let b: Vec<Line> = (0..5).map(|n| line(n, "sip-02")).collect();
        // Interleaved across the two dante frames, as the runtime sends them.
        for (i, l) in a.iter().enumerate() {
            Hub::publish(&mut st, "dante-01", l);
            if let Some(l2) = a2.get(i) {
                Hub::publish(&mut st, "dante-02", l2);
            }
        }
        for l in &b {
            Hub::publish(&mut st, "sip-02", l);
        }
        let twins = st.twins.as_mut().unwrap();
        assert_eq!(twins.pending(), 46, "nothing leaves before the window");
        let mut due = twins.due(t0 + Duration::from_millis(150));
        due.sort();
        assert_eq!(due.len(), 2, "one message per protocol");
        let (ta, la) = &due[0];
        assert_eq!(ta, &mqtt::protocol_line_topic("dante"));
        let back = trunk::parse_protocol_line_batch(&trunk::render_protocol_line_batch(&trunk::by_frame(la.clone()))).unwrap();
        assert_eq!(back["dante-01"], a.iter().map(Line::to_string).collect::<Vec<_>>(), "every line of dante-01, in order");
        assert_eq!(back["dante-02"], a2.iter().map(Line::to_string).collect::<Vec<_>>(), "and dante-02's, under its own frame");
        assert_eq!(due[1].0, mqtt::protocol_line_topic("sip"));
        assert_eq!(due[1].1.len(), 5);
        assert_eq!(twins.pending(), 0);
    }

    /// The cap sends a batch at once; a frame nobody maps to a protocol has no topic.
    #[test]
    fn the_cap_flushes_at_once_and_an_unmapped_frame_is_not_twinned() {
        let mut st = twinning(60_000, 10);
        for n in 0..25 {
            Hub::publish(&mut st, "dante-01", &line(n, "dante-01"));
        }
        assert_eq!(st.twins.as_ref().unwrap().pending(), 5, "two full batches left at the cap");
        Hub::publish(&mut st, "nowhere-01", &line(0, "nowhere-01"));
        assert_eq!(st.twins.as_ref().unwrap().pending(), 5);
        assert_eq!(st.twins.as_mut().unwrap().drain()[0].1.len(), 5, "the final partial batch is kept for the flush");
    }

    /// Acks come back batched and are counted per line onto their frame — a
    /// 0.7.0 protocol batch and a 0.6.0 per-frame one; a broken batch counts nothing.
    #[test]
    fn acks_are_counted_per_line_inside_a_batch() {
        let mut st = twinning(100, 200);
        let mut remotes = Remotes::default();
        remotes.frames.insert(
            "dante-01".into(),
            RemoteFrame {
                frame: "dante-01".into(),
                peer: String::new(),
                connected_at: String::new(),
                last_seen: String::new(),
                last_checkin: None,
                reported_closed: 0,
                lines_sent: 0,
                acks: 0,
                checkins: 0,
                mqtt_acks: 0,
                rejects: 0,
                connected: true,
                host: None,
            },
        );
        let topic = trunk::ack_topic("dante", "dante-01").unwrap().0;
        let acks: Vec<String> = (0..12).map(|n| line(n, "dante-01").to_string()).collect();
        let reject = (trunk::reject_topic("dante", "dante-01").unwrap().0, trunk::render_reject("only via mqtt", &acks[0]));
        Hub::wire(&mut st, &mut remotes, vec![(topic.clone(), trunk::render_ack_batch(&acks)), (topic.clone(), acks[0].clone()), reject, (topic, "{\"acks\":[]}".into())]);
        let r = &remotes.frames["dante-01"];
        assert_eq!(r.mqtt_acks, 13, "12 in the batch, plus a 0.5.0 bare ack");
        assert_eq!(r.rejects, 1);
        assert_eq!(st.bad_acks, 1);
        // 0.7.0: one protocol message, acks for dante-01 and a frame nobody hosts.
        let by: std::collections::BTreeMap<String, Vec<String>> = [("dante-01".to_string(), acks[..5].to_vec()), ("dante-99".to_string(), acks[..2].to_vec())].into();
        let ptopic = trunk::protocol_ack_topic("dante").unwrap().0;
        Hub::wire(&mut st, &mut remotes, vec![(ptopic.clone(), trunk::render_protocol_ack_batch(&by)), (ptopic, "{\"acks\":{}}".into())]);
        assert_eq!(remotes.frames["dante-01"].mqtt_acks, 18, "five more, onto their frame");
        assert_eq!(st.bad_acks, 2);
    }
}
