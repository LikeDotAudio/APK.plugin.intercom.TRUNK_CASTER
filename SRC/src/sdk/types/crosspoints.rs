//! TRUNK-CROSS POINTS.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// TRUNK-CROSS POINTS
// ---------------------------------------------------------------------------

/// A closed crosspoint inside one frame. Ports are named `U<nn>` for user
/// ports and `C<n>` for casters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Crosspoint {
    pub frame: String,
    pub input: String,
    pub output: String,
    pub connection: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeltaOp {
    Set,
    Clear,
}

/// One line of `deltas.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrosspointEvent {
    pub seq: u64,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_time: Option<f64>,
    pub op: DeltaOp,
    #[serde(flatten)]
    pub crosspoint: Crosspoint,
}

/// Editable from the crosspoint display (`/api/crosspoints/settings`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrosspointSettings {
    /// The delta log ends after this many events.
    pub max_events: u64,
    /// Every frame restates its closed crosspoints (Ward-Beck check-in)
    /// this often, in wall-clock seconds.
    #[serde(default = "default_checkin")]
    pub checkin_every_seconds: f64,
}

fn default_checkin() -> f64 {
    30.0
}

impl Default for CrosspointSettings {
    fn default() -> Self {
        CrosspointSettings { max_events: 1000, checkin_every_seconds: default_checkin() }
    }
}

/// Snapshot written to `crosspoints.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrosspointSnapshot {
    pub wire_version: u32,
    pub updated_at: String,
    pub settings: CrosspointSettings,
    pub events_logged: u64,
    /// True once `events_logged >= settings.max_events`; the log stops.
    pub log_ended: bool,
    pub crosspoints: Vec<Crosspoint>,
}

/// Someone looking for a panel. Dropped as `seeks/<id>.json` or POSTed to
/// `/api/panel-seek`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelSeek {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub who: String,
    /// Frame the seeker is on.
    pub from: String,
    /// Frame that hosts the wanted panel.
    pub panel_frame: String,
    /// User port of the wanted panel, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_port: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// One trunk route the seeker is allowed to take.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllowedTrunk {
    pub kind: RouteKind,
    /// Frames along the path, endpoints included.
    pub path: Vec<String>,
    /// Existing trunk ids reused along the path (None = new trunk needed).
    pub trunks: Vec<Option<String>>,
    pub new_trunks_needed: usize,
    pub free_channels: usize,
}

/// The runtime's advertisement of a seek and what it is allowed to use.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelOffer {
    pub wire_version: u32,
    pub seek: PanelSeek,
    pub seek_id: String,
    pub offered_at: String,
    pub allowed_trunks: Vec<AllowedTrunk>,
}
