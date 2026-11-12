//! TRUNK-USERS: who asked whom, when, why, where, how.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// TRUNK-USERS: who asked whom, when, why, where, how
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct How {
    pub kind: RouteKind,
    pub hops: Vec<Hop>,
    pub via: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRecord {
    pub wire_version: u32,
    pub id: String,
    pub who: String,
    /// The frame (and panel port) being reached.
    pub whom: String,
    pub from: String,
    pub when: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub where_: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
    pub status: ReplyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    /// Wall-clock seconds the connection lasted, filled on release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_seconds: Option<u64>,
    /// Simulated seconds the connection lasted, filled on release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_sim_seconds: Option<f64>,
    #[serde(default)]
    pub gpio_sent: u32,
}
