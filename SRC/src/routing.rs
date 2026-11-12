//! Trunk state and any-to-any routing.
//!
//! A `Trunk` is a link between one caster on frame A and one caster on
//! frame B, carrying up to `capacity` channels. A `Connection` is one
//! conversation routed over one or more trunks (hops) between a user port
//! on A and a user port on B. The router prefers a direct trunk; when
//! direct capacity is exhausted it goes via one or two intermediate frames.

use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use crate::sdk::{AllowedTrunk, CasterAd, Connection, Frame, Hop, Label, LastActivity, RouteKind, Shape, Trunk};

mod connect;
mod planner;

use planner::ViaIndex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Counters {
    pub granted: u64,
    pub granted_via: u64,
    pub denied: u64,
    pub released: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub shape: Shape,
    pub frames: Vec<Frame>,
    pub trunks: Vec<Trunk>,
    pub connections: Vec<Connection>,
    pub counters: Counters,
    pub updated_at: String,
    /// User ports renamed after the people who called through them,
    /// keyed `"<frame>:U<nn>"`. Names persist until the next caller.
    #[serde(default)]
    pub port_names: BTreeMap<String, String>,
    /// The same names cut for 6-, 8- and 16-character panels.
    #[serde(default)]
    pub port_labels: BTreeMap<String, Label>,
    /// Last connection seen on each frame.
    #[serde(default)]
    pub last_activity: BTreeMap<String, LastActivity>,
    /// Gain on one crosspoint inside a frame, keyed
    /// `"<frame>|<input>|<output>"` (the TAPS and Mixes faders).
    #[serde(default)]
    pub xp_gains: BTreeMap<String, f64>,
    #[serde(default)]
    next_trunk: u64,
    /// See `ViaIndex`; `trunks_changed` marks its trunk part stale.
    #[serde(skip)]
    via_cache: std::cell::RefCell<Option<ViaIndex>>,
    #[serde(skip)]
    via_stale: std::cell::Cell<bool>,
}

/// A request to route, with everything the connection should remember.
#[derive(Debug, Clone, Default)]
pub struct RouteAsk<'a> {
    pub id: &'a str,
    pub who: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub from_port: Option<usize>,
    pub to_port: Option<usize>,
    pub why: Option<&'a str>,
    pub where_: Option<&'a str>,
    pub origin: &'a str,
    pub sim_now: f64,
    pub expires_at_sim: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CrossCheck {
    pub checked: usize,
    pub ok: usize,
    pub failures: Vec<String>,
}

/// One frame's advertisement parts (`State::ad_parts`).
#[derive(Debug, Clone, Default)]
pub struct AdParts {
    pub casters: usize,
    pub caster_ads: Vec<CasterAd>,
    pub free_casters: usize,
    pub port_names: BTreeMap<String, String>,
    pub port_labels: BTreeMap<String, Label>,
    pub live_ports: BTreeMap<String, String>,
    /// Carries a connection now (`seconds_since_last` is then 0).
    pub connected: bool,
}

/// A routing plan before it is committed: each step is
/// (from, to, existing trunk id or None for a new trunk).
#[derive(Debug, Clone)]
struct Plan {
    steps: Vec<(String, String, Option<String>)>,
}

impl Plan {
    fn new_trunks(&self) -> usize {
        self.steps.iter().filter(|s| s.2.is_none()).count()
    }
    fn path(&self) -> Vec<String> {
        let mut p: Vec<String> = self.steps.iter().map(|s| s.0.clone()).collect();
        if let Some(last) = self.steps.last() {
            p.push(last.1.clone());
        }
        p
    }
}

impl State {
    pub fn new(frames: Vec<Frame>, shape: Shape) -> Self {
        State {
            shape,
            frames,
            trunks: Vec::new(),
            connections: Vec::new(),
            counters: Counters::default(),
            updated_at: util::now_iso(),
            port_names: BTreeMap::new(),
            port_labels: BTreeMap::new(),
            last_activity: BTreeMap::new(),
            xp_gains: BTreeMap::new(),
            next_trunk: 1,
            via_cache: Default::default(),
            via_stale: Default::default(),
        }
    }

    pub fn port_key(frame: &str, port: usize) -> String {
        format!("{frame}:{}", crate::crosspoints::user_port(port))
    }

    /// Name of a user port, if anyone has called through it.
    pub fn port_name(&self, frame: &str, port: usize) -> Option<&str> {
        self.port_names.get(&Self::port_key(frame, port)).map(String::as_str)
    }

    /// Rename a user port. Returns the previous name. The 6/8/16 cuts are
    /// derived; use [`State::set_label`] for explicit ones.
    pub fn rename_port(&mut self, frame: &str, port: usize, name: &str) -> Option<String> {
        let key = Self::port_key(frame, port);
        self.port_labels.insert(key.clone(), Label::new(name));
        self.port_names.insert(key, name.to_string())
    }

    pub fn set_label(&mut self, frame: &str, port: usize, label: Label) -> Option<String> {
        let key = Self::port_key(frame, port);
        let old = self.port_names.insert(key.clone(), label.full.clone());
        self.port_labels.insert(key, label);
        old
    }

    pub fn label_of(&self, frame: &str, port: usize) -> Option<&Label> {
        self.port_labels.get(&Self::port_key(frame, port))
    }

    /// Labels on one frame, keyed `U<nn>`.
    pub fn labels_of(&self, frame: &str) -> BTreeMap<String, Label> {
        let prefix = format!("{frame}:");
        self.port_labels
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|p| (p.to_string(), v.clone())))
            .collect()
    }

    /// The site a frame lives at, if known.
    pub fn site_of(&self, frame: &str) -> Option<&str> {
        self.frame(frame).map(|f| f.site.as_str()).filter(|s| !s.is_empty())
    }

    // ----------------------------------------------------------------------
    // Volume: trunks can be adjusted at multiple points
    // ----------------------------------------------------------------------

    /// Set the gain at one end ("a" or "b") of a trunk. Returns the old value.
    pub fn set_trunk_gain(&mut self, trunk: &str, end: &str, db: f64) -> Result<f64, String> {
        let t = self.trunks.iter_mut().find(|t| t.id == trunk).ok_or_else(|| format!("no trunk {trunk}"))?;
        let db = db.clamp(-60.0, 20.0);
        let slot = match end {
            "a" | "A" => &mut t.gain_a_db,
            "b" | "B" => &mut t.gain_b_db,
            other => return Err(format!("end must be a or b, got {other}")),
        };
        let was = *slot;
        *slot = db;
        Ok(was)
    }

    /// Set the gain on one hop of one call. Returns the old value.
    pub fn set_hop_gain(&mut self, conn: &str, hop: usize, db: f64) -> Result<f64, String> {
        let c = self.connections.iter_mut().find(|c| c.id == conn).ok_or_else(|| format!("no live connection {conn}"))?;
        if hop >= c.hops.len() {
            return Err(format!("{conn} has {} hop(s)", c.hops.len()));
        }
        if c.hop_gains_db.len() < c.hops.len() {
            c.hop_gains_db.resize(c.hops.len(), 0.0);
        }
        let was = c.hop_gains_db[hop];
        c.hop_gains_db[hop] = db.clamp(-60.0, 20.0);
        Ok(was)
    }

    /// Set the gain on one crosspoint inside a frame. Returns the old value.
    pub fn set_xp_gain(&mut self, frame: &str, input: &str, output: &str, db: f64) -> Result<f64, String> {
        if self.frame(frame).is_none() {
            return Err(format!("no frame {frame}"));
        }
        let key = format!("{frame}|{input}|{output}");
        let db = db.clamp(-60.0, 20.0);
        let was = if db == 0.0 { self.xp_gains.remove(&key) } else { self.xp_gains.insert(key, db) };
        Ok(was.unwrap_or(0.0))
    }

    pub fn xp_gain_db(&self, frame: &str, input: &str, output: &str) -> f64 {
        self.xp_gains.get(&format!("{frame}|{input}|{output}")).copied().unwrap_or(0.0)
    }

    /// Total gain along a call: every trunk end it passes, its hop gains
    /// and every crosspoint it closes in the caller-to-callee direction.
    pub fn path_gain_db(&self, c: &Connection) -> f64 {
        let mut g = 0.0;
        for (i, h) in c.hops.iter().enumerate() {
            if let Some(t) = self.trunk(&h.trunk) {
                g += t.gain_a_db + t.gain_b_db;
            }
            g += c.hop_gains_db.get(i).copied().unwrap_or(0.0);
        }
        if !self.xp_gains.is_empty() {
            for x in crate::crosspoints::crosspoints_of(self, c).iter().step_by(2) {
                g += self.xp_gain_db(&x.frame, &x.input, &x.output);
            }
        }
        g
    }

    /// Port names on one frame, keyed `U<nn>`.
    pub fn port_names_of(&self, frame: &str) -> BTreeMap<String, String> {
        let prefix = format!("{frame}:");
        self.port_names
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|p| (p.to_string(), v.clone())))
            .collect()
    }

    /// Who is live on each user port of a frame, keyed `U<nn>`.
    pub fn live_ports_of(&self, frame: &str) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for c in &self.connections {
            if c.from_frame == frame {
                m.insert(crate::crosspoints::user_port(c.from_port), c.who.clone());
            }
            if c.to_frame == frame {
                m.insert(crate::crosspoints::user_port(c.to_port), c.who.clone());
            }
        }
        m
    }

    /// Seconds since the frame last carried a connection (wall clock).
    pub fn seconds_since_last(&self, frame: &str, now_unix: u64) -> Option<u64> {
        if self.connections.iter().any(|c| c.from_frame == frame || c.to_frame == frame) {
            return Some(0);
        }
        self.last_activity.get(frame).map(|a| now_unix.saturating_sub(a.unix))
    }

    fn touch(&mut self, frame: &str, who: &str, conn: &str, sim_now: f64) {
        let now = util::now_unix();
        self.last_activity.insert(
            frame.to_string(),
            LastActivity { at: util::iso(now), unix: now, sim_time: sim_now, who: who.to_string(), connection: conn.to_string() },
        );
    }

    /// Load persisted state, then reconcile it with the freshly discovered
    /// fleet: frames are replaced, trunks and connections that reference a
    /// frame no longer advertised are dropped.
    pub fn load_or_new(path: &Path, frames: Vec<Frame>, shape: Shape) -> Self {
        let mut st: State = match util::read_json(path) {
            Ok(s) => s,
            Err(_) => return State::new(frames, shape),
        };
        let ids: HashSet<String> = frames.iter().map(|f| f.id.clone()).collect();
        st.frames = frames;
        st.shape = shape;
        st.connections
            .retain(|c| c.hops.iter().all(|h| ids.contains(&h.from) && ids.contains(&h.to)));
        let live: HashSet<String> = st.connections.iter().map(|c| c.id.clone()).collect();
        st.trunks.retain(|t| ids.contains(&t.a_frame) && ids.contains(&t.b_frame));
        for t in &mut st.trunks {
            t.connections.retain(|c| live.contains(c));
        }
        st.trunks.retain(|t| !t.connections.is_empty());
        let max_trunk = st
            .trunks
            .iter()
            .filter_map(|t| t.id.strip_prefix("trunk-").and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0);
        if st.next_trunk <= max_trunk {
            st.next_trunk = max_trunk + 1;
        }
        st
    }

    pub fn frame(&self, id: &str) -> Option<&Frame> {
        self.frames.iter().find(|f| f.id == id)
    }
    /// `frame` for many lookups: every frame by id (the first of an id, as
    /// `frame` finds it), built once instead of a scan per lookup.
    pub fn frame_index(&self) -> HashMap<&str, &Frame> {
        let mut m = HashMap::with_capacity(self.frames.len());
        for f in &self.frames {
            m.entry(f.id.as_str()).or_insert(f);
        }
        m
    }
    pub fn trunk(&self, id: &str) -> Option<&Trunk> {
        self.trunks.iter().find(|t| t.id == id)
    }
    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }

    /// Casters this frame has (frames may differ, e.g. the local relay).
    pub fn casters_of(&self, frame: &str) -> usize {
        self.frame(frame).map(|f| f.casters).unwrap_or(self.shape.casters_per_frame)
    }
    /// User ports this frame has.
    pub fn user_ports_of(&self, frame: &str) -> usize {
        self.frame(frame).map(|f| f.user_ports).unwrap_or(self.shape.user_ports)
    }

    /// Casters on `frame` already bound to a trunk.
    pub fn used_casters(&self, frame: &str) -> usize {
        self.trunks.iter().filter(|t| t.touches(frame)).count()
    }
    pub fn free_casters(&self, frame: &str) -> usize {
        self.casters_of(frame).saturating_sub(self.used_casters(frame))
    }

    fn free_caster_indices(&self, frame: &str) -> Vec<usize> {
        let used: HashSet<usize> = self.trunks.iter().filter_map(|t| t.caster_on(frame)).collect();
        (0..self.casters_of(frame)).filter(|i| !used.contains(i)).collect()
    }

    /// Caster status for an advertisement.
    pub fn caster_ads(&self, frame: &str) -> Vec<CasterAd> {
        (0..self.casters_of(frame))
            .map(|i| {
                let t = self.trunks.iter().find(|t| t.caster_on(frame) == Some(i));
                CasterAd {
                    index: i,
                    state: if t.is_some() { "trunked" } else { "free" }.to_string(),
                    trunk: t.map(|t| t.id.clone()),
                    peer_frame: t.and_then(|t| t.peer_of(frame)).map(String::from),
                }
            })
            .collect()
    }

    /// Every frame's advertisement parts at once (ROAD-3469): one sweep over
    /// the trunks, names, labels and connections instead of one per frame.
    /// The per-frame helpers above (`caster_ads`, `free_casters`,
    /// `port_names_of`, `labels_of`, `live_ports_of`, `seconds_since_last`)
    /// each rescan the whole state, so calling them for all ~700 frames was
    /// O(frames × state) — most of the caster's idle CPU. Same answers, in
    /// the same order, for every frame in `self.frames`.
    /// `only`: just these frames (the sweep still reads everything, but
    /// builds nothing for the rest).
    pub fn ad_parts(&self, only: Option<&HashSet<String>>) -> HashMap<&str, AdParts> {
        let mut out: HashMap<&str, AdParts> = HashMap::with_capacity(only.map_or(self.frames.len(), HashSet::len));
        for f in self.frames.iter().filter(|f| only.is_none_or(|o| o.contains(&f.id))) {
            out.entry(f.id.as_str()).or_insert_with(|| AdParts { casters: f.casters, ..Default::default() });
        }
        // The first trunk on each (frame, caster), and how many trunks touch a frame.
        let mut on: HashMap<(&str, usize), &Trunk> = HashMap::new();
        for t in &self.trunks {
            on.entry((t.a_frame.as_str(), t.a_caster)).or_insert(t);
            if let Some(p) = out.get_mut(t.a_frame.as_str()) {
                p.free_casters += 1;
            }
            if t.b_frame != t.a_frame {
                on.entry((t.b_frame.as_str(), t.b_caster)).or_insert(t);
                if let Some(p) = out.get_mut(t.b_frame.as_str()) {
                    p.free_casters += 1;
                }
            }
        }
        for (frame, p) in out.iter_mut() {
            // `free_casters` held the used count until here.
            p.free_casters = p.casters.saturating_sub(p.free_casters);
            p.caster_ads = (0..p.casters)
                .map(|i| {
                    let t = on.get(&(*frame, i)).copied();
                    CasterAd {
                        index: i,
                        state: if t.is_some() { "trunked" } else { "free" }.to_string(),
                        trunk: t.map(|t| t.id.clone()),
                        peer_frame: t.and_then(|t| t.peer_of(frame)).map(String::from),
                    }
                })
                .collect();
        }
        // "frame:port" keys: every prefix up to a colon that names a frame.
        fn split(key: &str) -> impl Iterator<Item = (&str, &str)> {
            key.match_indices(':').map(move |(i, _)| (&key[..i], &key[i + 1..]))
        }
        for (k, v) in &self.port_names {
            for (frame, port) in split(k) {
                if let Some(p) = out.get_mut(frame) {
                    p.port_names.insert(port.to_string(), v.clone());
                }
            }
        }
        for (k, v) in &self.port_labels {
            for (frame, port) in split(k) {
                if let Some(p) = out.get_mut(frame) {
                    p.port_labels.insert(port.to_string(), v.clone());
                }
            }
        }
        for (frame, live) in self.live_ports_by_frame() {
            if let Some(p) = out.get_mut(frame) {
                p.live_ports = live;
                p.connected = true;
            }
        }
        out
    }

    /// `live_ports_of` for every frame that carries a connection, in one
    /// sweep; a frame absent here carries none.
    pub fn live_ports_by_frame(&self) -> HashMap<&str, BTreeMap<String, String>> {
        let mut out: HashMap<&str, BTreeMap<String, String>> = HashMap::new();
        for c in &self.connections {
            out.entry(c.from_frame.as_str()).or_default().insert(crate::crosspoints::user_port(c.from_port), c.who.clone());
            out.entry(c.to_frame.as_str()).or_default().insert(crate::crosspoints::user_port(c.to_port), c.who.clone());
        }
        out
    }

    /// User ports on `frame` currently in a conversation.
    pub fn used_user_ports(&self, frame: &str) -> HashSet<usize> {
        let mut s = HashSet::new();
        for c in &self.connections {
            if c.from_frame == frame {
                s.insert(c.from_port);
            }
            if c.to_frame == frame {
                s.insert(c.to_port);
            }
        }
        s
    }

    fn alloc_user_port(&self, frame: &str, wanted: Option<usize>, taken: &HashSet<usize>) -> Result<usize, String> {
        let used = self.used_user_ports(frame);
        let n = self.user_ports_of(frame);
        match wanted {
            Some(p) if p >= n => Err(format!("{frame} has no user port {p}")),
            Some(p) if used.contains(&p) || taken.contains(&p) => Err(format!("{frame} user port {p} is busy")),
            Some(p) => Ok(p),
            None => (0..n)
                .find(|p| !used.contains(p) && !taken.contains(p))
                .ok_or_else(|| format!("{frame} has no free user port")),
        }
    }

    fn existing_with_room(&self, x: &str, y: &str) -> Option<&Trunk> {
        self.trunks.iter().find(|t| t.joins(x, y) && t.free() > 0)
    }

    /// Channel utilization over all existing trunks, 0..1.
    pub fn channel_utilization(&self) -> f64 {
        let cap: usize = self.trunks.iter().map(|t| t.capacity).sum();
        if cap == 0 {
            0.0
        } else {
            self.trunks.iter().map(Trunk::used).sum::<usize>() as f64 / cap as f64
        }
    }

    /// Fraction of all casters in the fleet bound to a trunk, 0..1.
    pub fn caster_utilization(&self) -> f64 {
        let total: usize = self.frames.iter().map(|f| f.casters).sum();
        if total == 0 {
            0.0
        } else {
            (self.trunks.len() * 2) as f64 / total as f64
        }
    }
}

#[cfg(test)]
mod tests;
