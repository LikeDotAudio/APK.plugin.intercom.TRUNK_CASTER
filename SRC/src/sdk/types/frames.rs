//! Fleet shape and frames.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// Fleet shape and frames
// ---------------------------------------------------------------------------

/// Shape of the fleet the runtime advertises.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    /// Frames advertised per discovered protocol.
    pub frames_per_protocol: usize,
    /// User (panel) ports per frame.
    pub user_ports: usize,
    /// Casters (trunk ports) per frame.
    pub casters_per_frame: usize,
    /// Conversations one trunk link can carry at once.
    pub channels_per_trunk: usize,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { frames_per_protocol: 10, user_ports: 56, casters_per_frame: 8, channels_per_trunk: 8 }
    }
}

impl Shape {
    /// Total matrix size: user ports plus casters.
    pub fn matrix_size(&self) -> usize {
        self.user_ports + self.casters_per_frame
    }
}

/// A vendor's colour and emoji. Flows carry it so you can see at a glance
/// whose iron a call is riding, even though trunks are addressed by
/// protocol, never by brand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    pub vendor: String,
    pub emoji: String,
    pub color: String,
}

pub fn vendor_badge(vendor: &str) -> Badge {
    let v = vendor.to_ascii_lowercase();
    let (emoji, color) = if v.contains("rts") {
        ("🟣", "#8957e5")
    } else if v.contains("clear") {
        ("🔵", "#1f6feb")
    } else if v.contains("riedel") {
        ("🔴", "#c62828")
    } else if v.contains("telos") || v.contains("telex") {
        ("🟡", "#f6c343")
    } else if v.contains("intracom") {
        ("🟢", "#1a7f37")
    } else if v.contains("ward") {
        ("🟠", "#e3a35a")
    } else if v.is_empty() || v.contains("relay") {
        ("⚪", "#cfd6e4")
    } else {
        ("⚫", "#9aa3ad")
    };
    Badge { vendor: vendor.to_string(), emoji: emoji.into(), color: color.into() }
}

/// A caster (trunk port) as advertised.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CasterAd {
    pub index: usize,
    /// "free" or "trunked".
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_frame: Option<String>,
}

/// A frame advertised by the runtime. Identity is `<protocol>-<nn>`.
/// This is the JSON one device posts about itself in TRUNK-ADVERTISEMENT.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Frame {
    pub wire_version: u32,
    pub id: String,
    pub protocol: String,
    pub protocol_name: String,
    pub family: Family,
    /// Where the frame lives. Fills the SITE field of its Ward-Beck lines.
    #[serde(default)]
    pub site: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    /// Vendors that implement this protocol. Informational only: a trunk
    /// is never addressed by brand.
    pub implemented_by: Vec<String>,
    /// The vendor whose iron this particular frame is (one of
    /// `implemented_by`, assigned round-robin), with its colour and emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    pub user_ports: usize,
    pub casters: usize,
    pub channels_per_trunk: usize,
    /// Live caster status at the time of advertising.
    #[serde(default)]
    pub caster_status: Vec<CasterAd>,
    #[serde(default)]
    pub free_casters: usize,
    /// User ports renamed after the people who called through them,
    /// keyed `U<nn>`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub port_names: std::collections::BTreeMap<String, String>,
    /// The same names cut for 6-, 8- and 16-character panels.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub port_labels: std::collections::BTreeMap<String, crate::sdk::labels::Label>,
    /// Who is on this frame right now, keyed `U<nn>`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub live_ports: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_connection: Option<LastActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds_since_last_connection: Option<u64>,
    #[serde(default)]
    pub advertised_at: String,
    /// Where the runtime that advertises this frame can be reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}
