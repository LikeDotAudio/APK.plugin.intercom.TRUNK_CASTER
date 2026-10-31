// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The read-only views the old runtime served as GET routes, as RETAINED
//! documents under `trunk/View/…` (ROAD-3453).
//!
//! WHICH VIEWS. Only what a window reads and cannot rebuild from the
//! frame / trunk / connection / crosspoint documents it already holds:
//!
//!   View/Status            the caster's status (counts, clock, last lines)  /api/status
//!   View/Report            the current run's report, markdown              /api/report
//!   View/Regions           every site with its local time and load         /api/regions
//!   View/PhoneBook         who is reachable, by name                       /api/phonebook
//!   View/Bandwidth         voice bandwidth per frame and in total          /api/bandwidth
//!   View/Captures          the capture in progress and those on disk       /api/captures
//!   View/Capture/{id}      one capture analysed (summary + buckets)        /api/analyze/{id}
//!   View/Presets           the event presets the fader can take            /api/presets
//!   View/Productions       each production's latest sample                 /api/productions
//!   View/Globe             trunk trends (history, today) and the load      /api/globe (trends part)
//!   View/Taps/{frame}      one frame's tap strip (crosspoint gains)        /api/taps/{frame}
//!
//! Left out on purpose: the globe's node layout and clusters (the Globe
//! window lays out its own), `/api/land` (the soft app ships land.json),
//! `/api/tree` and `/api/device/` (the frame documents are the tree).
//!
//! THE CONTRACT. `trunk::view_topic` / `view_item_topic` (contracts/TRUNK.md,
//! `VIEW_NAMES`, `VIEW_ITEM_NAMES`, contracts 0.5.0) build every topic here.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::runtime::Runtime;
use crate::sdk::{Connection, Frame, RouteKind, presets};
use crate::util;

/// Share of a frame's ports or casters in use at which its light goes red.
pub const HOT_SHARE: f64 = 0.75;

/// `trunk/View/{name}` or `trunk/View/{name}/{key}`, through the contract.
pub fn topic(path: &[&str]) -> Option<String> {
    use apkaudio_contracts::trunk::{view_item_topic, view_topic};
    match path {
        [name] => view_topic(name).ok().map(|(t, _)| t),
        [name, key] => view_item_topic(name, key).ok().map(|(t, _)| t),
        _ => None,
    }
}

fn trimmed_status(rt: &Runtime) -> Value {
    let mut s = rt.status_message();
    if let Some(m) = s.as_object_mut() {
        // `productions` has its own view; the status's whole Fader and the
        // state folder's path are the caster's business, not a window's.
        for k in ["build", "dirty", "type", "productions"] {
            m.remove(k);
        }
        if let Some(Value::Object(st)) = m.get_mut("status") {
            st.remove("fader");
            st.remove("root");
        }
        for (k, keep) in [("lines", 12), ("log", 6), ("wardbeck", 4)] {
            if let Some(Value::Array(a)) = m.get_mut(k) {
                a.truncate(keep);
            }
        }
    }
    s
}

/// The trend part of the old globe data: what no other document carries.
pub fn globe_trends(rt: &Runtime) -> Value {
    let today = rt.sim_day();
    let history: Vec<Value> = rt
        .trends
        .summary(today)
        .into_iter()
        .map(|h| {
            json!({
                "a": h.a, "b": h.b, "uses": h.uses, "streak": h.streak, "ld": h.locked_days, "lt": h.locked_today,
                "d": h.days, "l": h.locked.iter().map(|x| u8::from(*x)).collect::<Vec<u8>>(),
                "hh": h.held.iter().map(|x| (x * 10.0).round() / 10.0).collect::<Vec<f64>>(),
                "lh": h.lock_hours, "hours": h.hours, "longest": h.longest, "last": h.last_used,
            })
        })
        .collect();
    json!({
        "site": rt.site, "load": rt.load_multiplier(), "today": today, "history": history,
        "lockHours": crate::trends::LOCK_SECONDS / 3600.0, "daysShown": crate::trends::DAYS_SHOWN,
    })
}

/// Every retained view the runtime implies now, keyed by topic.
pub fn documents(rt: &Runtime) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut put = |path: &[&str], v: Value| {
        if let Some(t) = topic(path) {
            out.insert(t, v.to_string());
        }
    };
    put(&["Status"], trimmed_status(rt));
    put(&["Report"], json!({ "markdown": crate::report::markdown(rt) }));
    put(&["Regions"], json!(rt.regions()));
    put(&["PhoneBook"], serde_json::to_value(rt.phone_book()).unwrap_or(Value::Null));
    let bw = {
        let v = rt.voices.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::to_value(v.bandwidth(&rt.state)).unwrap_or(Value::Null)
    };
    put(&["Bandwidth"], bw);
    let mut current = rt.capture.clone();
    if let Some(c) = &mut current {
        c.samples.clear();
    }
    let captures = crate::analyzer::list(&rt.layout);
    for c in &captures {
        if let Some(mut full) = crate::analyzer::load(&rt.layout, &c.id) {
            full.samples.clear();
            put(&["Capture", &c.id], serde_json::to_value(full).unwrap_or(Value::Null));
        }
    }
    put(&["Captures"], json!({ "current": current, "captures": captures }));
    put(&["Presets"], serde_json::to_value(presets(&rt.fader)).unwrap_or(Value::Null));
    put(&["Productions"], serde_json::to_value(rt.production_samples()).unwrap_or(Value::Null));
    put(&["Globe"], globe_trends(rt));
    for f in &rt.state.frames {
        if let Some(strip) = rt.tap_strip(&f.id) {
            put(&["Taps", &f.id], serde_json::to_value(strip).unwrap_or(Value::Null));
        }
    }
    out
}

/// What changed since the last pass: changed views, and the erasure of views
/// that left (a frame's tap strip when the frame goes).
#[derive(Default)]
pub struct ViewPublisher {
    sent: BTreeMap<String, String>,
}

impl ViewPublisher {
    pub fn clear(&mut self) {
        self.sent.clear();
    }

    /// See `Publisher::forget`.
    pub fn forget(&mut self, topic: &str) -> bool {
        self.sent.remove(topic).is_some()
    }

    pub fn pass(&mut self, rt: &Runtime) -> Vec<crate::bus::Publication> {
        let now = documents(rt);
        let mut out = Vec::new();
        let gone: Vec<String> = self.sent.keys().filter(|t| !now.contains_key(*t)).cloned().collect();
        for t in gone {
            self.sent.remove(&t);
            out.push((t, Vec::new(), true));
        }
        for (t, body) in now {
            if self.sent.get(&t) != Some(&body) {
                out.push((t.clone(), body.clone().into_bytes(), true));
                self.sent.insert(t, body);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// The globe stream the headless replay records (`simulate`): the old
// `globe_message`, without the page's node layout.
// ---------------------------------------------------------------------------

struct LightConn {
    to: String,
    since_unix: u64,
    left: f64,
    more: usize,
}

struct Light {
    state: &'static str,
    live: usize,
    conn: Option<LightConn>,
    casters: Vec<bool>,
}

/// One frame's light: red at high load, amber (stale) when a lease ran out,
/// grey (parked) when every line is muted, on while it carries calls.
fn light_of(rt: &Runtime, f: &Frame, lease: f64) -> Light {
    let st = &rt.state;
    let mine: Vec<&Connection> = st.connections.iter().filter(|c| c.from_frame == f.id || c.to_frame == f.id).collect();
    let live_ports = st.live_ports_of(&f.id).len();
    let used = st.used_casters(&f.id);
    let share = (live_ports as f64 / f.user_ports.max(1) as f64).max(used as f64 / f.casters.max(1) as f64);
    let stale = mine.iter().any(|c| c.lease_left(rt.sim_time, lease) <= 0.0);
    let parked = !mine.is_empty() && mine.iter().all(|c| c.muted);
    let state = if share >= HOT_SHARE {
        "red"
    } else if stale {
        "stale"
    } else if parked {
        "parked"
    } else if !mine.is_empty() {
        "on"
    } else {
        "idle"
    };
    let conn = mine.iter().min_by_key(|c| c.granted_unix).map(|c| LightConn {
        to: if c.from_frame == f.id { c.to_frame.clone() } else { c.from_frame.clone() },
        since_unix: c.granted_unix,
        left: c.lease_left(rt.sim_time, lease),
        more: mine.len() - 1,
    });
    let mut casters = vec![false; f.casters];
    for a in st.caster_ads(&f.id) {
        if a.trunk.is_some() && a.index < casters.len() {
            casters[a.index] = true;
        }
    }
    Light { state, live: mine.len(), conn, casters }
}

/// The light board: states, connections and caster keys per frame.
pub fn lights(rt: &Runtime) -> Value {
    let lease = rt.fader.lease_seconds;
    let (mut hot, mut stale, mut parked) = (Vec::new(), Vec::new(), Vec::new());
    let (mut live, mut conn, mut cas) = (serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new());
    for f in &rt.state.frames {
        let l = light_of(rt, f, lease);
        match l.state {
            "red" => hot.push(f.id.clone()),
            "stale" => stale.push(f.id.clone()),
            "parked" => parked.push(f.id.clone()),
            _ => {}
        }
        if l.live > 0 {
            live.insert(f.id.clone(), json!(l.live));
        }
        if let Some(c) = &l.conn {
            conn.insert(f.id.clone(), json!({ "to": c.to, "since": c.since_unix, "left": c.left, "more": c.more }));
        }
        if l.casters.iter().any(|x| *x) {
            cas.insert(f.id.clone(), Value::String(l.casters.iter().map(|x| if *x { '1' } else { '0' }).collect()));
        }
    }
    json!({ "now": util::now_unix(), "lease": lease, "hot": hot, "stale": stale, "parked": parked, "live": live, "conn": conn, "casters": cas })
}

fn kind_str(k: RouteKind) -> &'static str {
    match k {
        RouteKind::Direct => "direct",
        RouteKind::Via => "via",
    }
}

fn dur(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else if secs < 86_400 {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{}d {:02}h", secs / 86_400, (secs % 86_400) / 3600)
    }
}

/// The globe delta the old pages streamed: trunks, calls, trends, each
/// frame's live count, the red / parked frames and the lights.
pub fn globe_message(rt: &Runtime) -> Value {
    let st = &rt.state;
    let now = util::now_unix();
    let today = rt.sim_day();
    let badge_of = |frame: &str| st.frame(frame).and_then(|f| f.badge.clone());
    let trunks: Vec<Value> = st
        .trunks
        .iter()
        .map(|t| {
            json!({
                "id": t.id, "a": t.a_frame, "b": t.b_frame, "used": t.used(), "cap": t.capacity, "gain": t.gain_a_db + t.gain_b_db,
                "uses": rt.trends.uses_of(&t.a_frame, &t.b_frame), "streak": rt.trends.streak_of(&t.a_frame, &t.b_frame, today),
            })
        })
        .collect();
    let calls: Vec<Value> = st
        .connections
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "who": c.who, "why": c.why, "kind": kind_str(c.kind), "muted": c.muted,
                "badge": badge_of(&c.from_frame), "toBadge": badge_of(&c.to_frame),
                "proto": st.frame(&c.from_frame).map(|f| f.protocol_name.clone()),
                "from_site": st.frame(&c.from_frame).map(|f| f.site.clone()), "to_site": st.frame(&c.to_frame).map(|f| f.site.clone()),
                "hops": c.hops.iter().map(|h| json!([h.from, h.to])).collect::<Vec<_>>(),
                "gpio": c.gpio_sent, "for": dur(c.connected_for(now)), "gain": st.path_gain_db(c),
            })
        })
        .collect();
    let live: serde_json::Map<String, Value> = st
        .frames
        .iter()
        .filter_map(|f| {
            let n = st.live_ports_of(&f.id).len();
            (n > 0).then(|| (f.id.clone(), json!(n)))
        })
        .collect();
    let lease = rt.fader.lease_seconds;
    let mut red: Vec<&str> = Vec::new();
    let mut parked: serde_json::Map<String, Value> = serde_json::Map::new();
    for c in &st.connections {
        for f in [&c.from_frame, &c.to_frame] {
            if c.lease_left(rt.sim_time, lease) <= 0.0 && !red.contains(&f.as_str()) {
                red.push(f.as_str());
            }
            if c.muted {
                let e = parked.entry(f.clone()).or_insert(json!(0));
                *e = json!(e.as_u64().unwrap_or(0) + 1);
            }
        }
    }
    let blink: Vec<String> = rt.blinks.keys().cloned().collect();
    let trends = globe_trends(rt);
    json!({
        "type": "globe-delta",
        "frames": st.frames.len(), "sites": rt.sites.sites.len(), "trunks": st.trunks.len(), "calls": st.connections.len(),
        "sims": rt.remotes.frames.values().filter(|r| r.connected).count(),
        "clock": rt.clock(), "load": rt.load_multiplier(), "sim_time": rt.sim_time,
        "trunkList": trunks, "callList": calls,
        "history": trends["history"], "today": today, "lockHours": trends["lockHours"], "daysShown": trends["daysShown"],
        "live": live, "red": red, "parked": parked, "blink": blink,
        "lights": lights(rt),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_sit_under_the_trunk_family() {
        let t = topic(&["Taps", "berlin-01"]).unwrap();
        assert_eq!(t, "APK.audio/System/Protocols/trunk/View/Taps/berlin-01");
        // Every view this file publishes is one the contract names.
        for name in ["Status", "Report", "Regions", "PhoneBook", "Bandwidth", "Captures", "Presets", "Productions", "Globe"] {
            assert!(topic(&[name]).is_some(), "{name} is not a contract view");
        }
        assert!(topic(&["Capture", "c1"]).is_some());
        assert!(topic(&["Weather"]).is_none());
    }

    #[test]
    fn dur_reads_like_the_old_pages() {
        assert_eq!(dur(59), "59s");
        assert_eq!(dur(61), "1m 01s");
        assert_eq!(dur(3_660), "1h 01m");
        assert_eq!(dur(90_000), "1d 01h");
    }
}
