//! Connections, hops, replies, trunks and gain.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

/// When a frame last carried a connection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LastActivity {
    pub at: String,
    pub unix: u64,
    pub sim_time: f64,
    pub who: String,
    pub connection: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RouteKind {
    Direct,
    Via,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hop {
    pub trunk: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Connection {
    pub id: String,
    pub who: String,
    pub from_frame: String,
    pub from_port: usize,
    pub to_frame: String,
    pub to_port: usize,
    pub kind: RouteKind,
    pub hops: Vec<Hop>,
    pub granted_at: String,
    #[serde(default)]
    pub granted_unix: u64,
    #[serde(default)]
    pub granted_sim: f64,
    /// What the connection is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub where_: Option<String>,
    /// "interface", "http" or "simulator".
    pub origin: String,
    /// Simulated-clock expiry, if the simulator owns this connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_sim: Option<f64>,
    /// GPIO commands delivered over this connection so far.
    #[serde(default)]
    pub gpio_sent: u32,
    /// Volume adjustment per hop, dB, aligned with `hops` (0 = unity).
    #[serde(default)]
    pub hop_gains_db: Vec<f64>,
    /// Parked: the call ended but the line stays connected and muted until
    /// the next round-robin sweep.
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_at_sim: Option<f64>,
    /// How many times this parked line was picked up again before a sweep.
    #[serde(default)]
    pub reconnects: u32,
    /// Simulated time the line was last used (granted, picked up again,
    /// GPIO sent). The green lease counts down from here.
    #[serde(default)]
    pub last_used_sim: f64,
    /// Key latched: the line stays up, never parked, swept or reclaimed.
    #[serde(default)]
    pub latched: bool,
    /// Listen-only.
    #[serde(default)]
    pub listen: bool,
}

impl Connection {
    /// Seconds of lease left: green while positive, red ("may be dead") at
    /// or below zero.
    pub fn lease_left(&self, sim_now: f64, lease_seconds: f64) -> f64 {
        lease_seconds - (sim_now - self.last_used_sim)
    }
    /// Wall-clock seconds this connection has been up.
    pub fn connected_for(&self, now_unix: u64) -> u64 {
        now_unix.saturating_sub(self.granted_unix)
    }
    /// Simulated seconds this connection has been up.
    pub fn connected_for_sim(&self, sim_now: f64) -> f64 {
        (sim_now - self.granted_sim).max(0.0)
    }
    /// Intermediate frames, in order.
    pub fn via_frames(&self) -> Vec<&str> {
        self.hops.iter().skip(1).map(|h| h.from.as_str()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReplyStatus {
    Granted,
    Denied,
    Released,
}

/// The runtime's answer, written as `<id>.reply.json` next to the request
/// or returned from `/api/request`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reply {
    pub wire_version: u32,
    pub id: String,
    pub status: ReplyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub replied_at: String,
}

/// A trunk link between two casters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Trunk {
    pub id: String,
    pub a_frame: String,
    pub a_caster: usize,
    pub b_frame: String,
    pub b_caster: usize,
    pub capacity: usize,
    pub connections: Vec<String>,
    pub created_at: String,
    /// Volume adjustment at the A caster, dB (0 = unity).
    #[serde(default)]
    pub gain_a_db: f64,
    /// Volume adjustment at the B caster, dB.
    #[serde(default)]
    pub gain_b_db: f64,
}

/// Adjust volume at one point. POST `/api/gain`. Give `trunk` + `end`
/// ("a" or "b") for a caster, or `connection` + `hop` for one hop of one
/// call, or `frame` + `input` + `output` for one crosspoint inside a frame
/// (the TAPS and Mixes faders). `db` is absolute; 0 is unity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GainSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hop: Option<usize>,
    pub db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// One line of `TRUNK-USAGE/gains.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GainEvent {
    pub seq: u64,
    pub at: String,
    pub set: GainSet,
    pub was_db: f64,
    /// Total gain along the affected call(s) after the change, by connection id.
    pub path_gain_db: std::collections::BTreeMap<String, f64>,
}
