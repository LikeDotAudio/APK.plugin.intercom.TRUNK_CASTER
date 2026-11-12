//! The simulation recorder, capture and analysis.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// Simulation recorder
// ---------------------------------------------------------------------------

/// What one run of the simulation achieved. A run is the stretch between two
/// parameter changes: change the fader and a new run begins, so every metric
/// belongs to the parameters that produced it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunSummary {
    pub samples: usize,
    pub duration_sim_seconds: f64,
    pub granted: u64,
    pub granted_via: u64,
    pub denied: u64,
    pub released: u64,
    pub peak_live: usize,
    pub avg_live: f64,
    pub peak_muted: usize,
    pub avg_channel_utilization: f64,
    pub max_channel_utilization: f64,
    pub avg_caster_utilization: f64,
    pub crosschecks_failed: u64,
    pub blackout_samples: usize,
    /// What each production achieved over the run, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub productions: std::collections::BTreeMap<String, ProductionSummary>,
}

/// `TRUNK-SIMULATOR/runs/<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimRun {
    pub wire_version: u32,
    pub id: String,
    pub started_at: String,
    pub started_sim: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_sim: Option<f64>,
    /// Why the run started: "boot", "fader", "clock", "blackout-end".
    pub reason: String,
    /// The parameters this run ran under.
    pub fader: Fader,
    pub frames: usize,
    pub sites: usize,
    pub summary: RunSummary,
    #[serde(default)]
    pub samples: Vec<Sample>,
}

/// One person in the phone book: everyone who has called, and where.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneBookEntry {
    pub who: String,
    pub label: crate::sdk::labels::Label,
    /// Panels that carry this name right now, `frame:Unn`.
    pub panels: Vec<String>,
    /// Sites those panels are at.
    pub sites: Vec<String>,
    pub calls: usize,
    pub live_now: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_called: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
}

// ---------------------------------------------------------------------------
// Capture and analysis
// ---------------------------------------------------------------------------

/// One check-in of a capture: what happened in a window of the simulated
/// day (an hour, a half hour or a quarter hour).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bucket {
    /// Start of the window, simulated seconds.
    pub start_sim: f64,
    /// Start of the window as a UTC clock on the simulated day, "HH:MM".
    pub clock: String,
    pub samples: usize,
    pub avg_live: f64,
    pub peak_live: usize,
    pub avg_muted: f64,
    pub granted: u64,
    pub denied: u64,
    pub released: u64,
    pub avg_channel_utilization: f64,
    pub max_channel_utilization: f64,
    pub avg_load: f64,
    pub blackout: bool,
    pub crosschecks_failed: u64,
}

/// The same capture summarized three ways.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CaptureBuckets {
    pub hour: Vec<Bucket>,
    pub half_hour: Vec<Bucket>,
    pub quarter_hour: Vec<Bucket>,
}

/// A capture: telemetry recorded between START and STOP, kept as a file in
/// `TRUNK-SIMULATOR/captures/` for offline analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capture {
    pub wire_version: u32,
    pub id: String,
    pub note: String,
    pub started_at: String,
    pub started_sim: f64,
    pub started_clock: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_sim: Option<f64>,
    pub fader: Fader,
    pub frames: usize,
    pub sites: usize,
    pub summary: RunSummary,
    #[serde(default)]
    pub buckets: CaptureBuckets,
    #[serde(default)]
    pub samples: Vec<Sample>,
}

/// Runtime-wide status returned from `/api/status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub wire_version: u32,
    pub root: PathBuf,
    pub endpoint: String,
    pub shape: Shape,
    pub protocols: usize,
    pub frames: usize,
    pub trunks: usize,
    pub connections: usize,
    pub sim_time: f64,
    pub fader: Fader,
    pub updated_at: String,
    /// Frames hosted by remote processes on the Ward-Beck port.
    #[serde(default)]
    pub remote_frames: usize,
    #[serde(default)]
    pub remotes_connected: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wb_endpoint: Option<String>,
    #[serde(default)]
    pub sites: usize,
    #[serde(default)]
    pub clock: String,
    /// True during the daily disconnect window.
    #[serde(default)]
    pub blackout: bool,
    #[serde(default)]
    pub muted: usize,
    /// Id of the capture in progress, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capturing: Option<String>,
    /// The MQTT transport running in parallel with the Ward-Beck port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mqtt: Option<crate::sdk::mqtt::LinkStats>,
}
