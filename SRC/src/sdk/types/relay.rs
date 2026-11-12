//! TRUNK-RELAY (a relay hosted on this computer) and remote frames (Ward-Beck over TCP).
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// TRUNK-RELAY: a relay hosted on this computer
// ---------------------------------------------------------------------------

/// One matrix of the local relay: `io` local inputs/outputs against
/// `casters` trunk ports into the caster. Appears as a frame of protocol
/// `relay`, so anything can be routed to and from it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayMatrix {
    pub id: String,
    pub label: String,
    pub io: usize,
    pub casters: usize,
    /// Names for the local ports, keyed `U<nn>` (e.g. "Mic", "Headphones").
    #[serde(default)]
    pub port_names: std::collections::BTreeMap<String, String>,
    /// Local sound devices bound to ports, keyed `U<nn>`.
    #[serde(default)]
    pub bindings: std::collections::BTreeMap<String, RelayBinding>,
}

/// `TRUNK-RELAY/relay.json`: what this computer offers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayConfig {
    pub host: String,
    #[serde(default = "default_relay_name")]
    pub protocol_name: String,
    pub matrices: Vec<RelayMatrix>,
    /// VU meters log an event when a device's peak goes over this (dBFS).
    #[serde(default = "default_threshold")]
    pub over_threshold_dbfs: f64,
}

fn default_relay_name() -> String {
    "Local Sound Card Relay".into()
}

fn default_threshold() -> f64 {
    -6.0
}

impl Default for RelayConfig {
    fn default() -> Self {
        let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "this-computer".into());
        let m = |id: &str, label: &str, io: usize, casters: usize| RelayMatrix {
            id: id.into(),
            label: label.into(),
            io,
            casters,
            port_names: std::collections::BTreeMap::new(),
            bindings: std::collections::BTreeMap::new(),
        };
        // The 2x2 is the person at this computer: it carries their Windows
        // user name and is where their microphone and speakers land.
        let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "local".into());
        let mut me = m("relay-2x2", &user, 2, 2);
        me.port_names.insert("U00".into(), format!("{user} mic"));
        me.port_names.insert("U01".into(), format!("{user} speakers"));
        RelayConfig {
            host,
            protocol_name: default_relay_name(),
            matrices: vec![m("relay-a", "Relay 8x8 A", 8, 8), m("relay-b", "Relay 8x8 B", 8, 8), me],
            over_threshold_dbfs: default_threshold(),
        }
    }
}

/// One local port of a relay matrix, as it stands now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayPort {
    pub port: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_who: Option<String>,
    /// Far end as `frame:U<nn>`, when connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<RelayBinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayMatrixState {
    pub id: String,
    pub label: String,
    pub io: usize,
    pub casters: usize,
    pub ports: Vec<RelayPort>,
    pub caster_status: Vec<CasterAd>,
    pub crosspoints: Vec<Crosspoint>,
}

/// `TRUNK-RELAY/state.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelaySnapshot {
    pub wire_version: u32,
    pub host: String,
    pub updated_at: String,
    pub matrices: Vec<RelayMatrixState>,
}

// ---------------------------------------------------------------------------
// Remote frames: simulators (or real frames) speaking Ward-Beck over TCP
// ---------------------------------------------------------------------------

/// A frame hosted by a remote process that connected to the caster's
/// Ward-Beck port, announced the frame with a CHECKIN line, and now
/// receives CLOSE/OPEN lines for it and echoes them back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteFrame {
    pub frame: String,
    pub peer: String,
    pub connected_at: String,
    pub last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checkin: Option<String>,
    /// Crosspoints the remote says it has closed, from its last check-in.
    #[serde(default)]
    pub reported_closed: usize,
    /// Lines we sent it.
    #[serde(default)]
    pub lines_sent: u64,
    /// Lines it echoed back.
    #[serde(default)]
    pub acks: u64,
    #[serde(default)]
    pub checkins: u64,
    /// Lines it acknowledged over MQTT: applied only after the copy over
    /// the Ward-Beck port and the copy over MQTT agreed.
    #[serde(default)]
    pub mqtt_acks: u64,
    /// Lines it rejected because only one transport delivered them.
    #[serde(default)]
    pub rejects: u64,
    pub connected: bool,
    /// The host the simulator announced itself from: its Docker container
    /// name (`sim-dante`) or machine name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}
