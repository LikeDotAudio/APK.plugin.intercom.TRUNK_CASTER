//! TRUNK-GLOBAL: the globe and the user's preferences.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;
use super::simulator::one;

// ---------------------------------------------------------------------------
// TRUNK-GLOBAL: the globe and the user's preferences
// ---------------------------------------------------------------------------

/// How the globe is drawn. `TRUNK-GLOBAL/globe.json`, editable from the page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobeConfig {
    /// Degrees of rotation per second. 0 holds still.
    pub rotate_deg_per_s: f64,
    /// Tilt in degrees; negative looks slightly down on the globe.
    pub tilt_deg: f64,
    pub show_capitals: bool,
    pub show_provinces: bool,
    pub show_cities: bool,
    /// Draw a graticule every this many degrees.
    pub graticule_deg: f64,
    /// "globe" (orthographic sphere) or "map" (flat equirectangular).
    #[serde(default = "default_projection")]
    pub projection: String,
    /// Zoom factor, 1 = whole globe in view.
    #[serde(default = "one")]
    pub zoom: f64,
    /// The clocks across the bottom of every page. The anchor zone is the
    /// one the broadcast-day strip is labelled in.
    #[serde(default = "default_zones")]
    pub zones: Vec<Zone>,
}

/// A world clock in the footer. Offsets are fixed (no daylight saving):
/// Saskatchewan is the anchor precisely because it never changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    pub offset_hours: f64,
    #[serde(default)]
    pub anchor: bool,
}

fn default_zones() -> Vec<Zone> {
    let z = |name: &str, offset_hours: f64, anchor: bool| Zone { name: name.into(), offset_hours, anchor };
    vec![
        z("Los Angeles", -8.0, false),
        z("Saskatchewan", -6.0, true),
        z("New York", -5.0, false),
        z("London", 0.0, false),
        z("Paris", 1.0, false),
        z("Kyiv", 2.0, false),
        z("Riyadh", 3.0, false),
        z("Dubai", 4.0, false),
        z("New Delhi", 5.5, false),
        z("Tokyo", 9.0, false),
        z("Sydney", 10.0, false),
    ]
}

impl GlobeConfig {
    pub fn anchor(&self) -> Zone {
        self.zones.iter().find(|z| z.anchor).cloned().unwrap_or_else(|| default_zones()[1].clone())
    }
}

fn default_projection() -> String {
    "both".into()
}

impl Default for GlobeConfig {
    fn default() -> Self {
        GlobeConfig {
            rotate_deg_per_s: 2.5,
            tilt_deg: -18.0,
            show_capitals: true,
            show_provinces: true,
            show_cities: true,
            graticule_deg: 30.0,
            projection: default_projection(),
            zoom: 1.0,
            zones: default_zones(),
        }
    }
}

/// One line of `TRUNK-GLOBAL/preferences.jsonl`: something a user set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preference {
    pub seq: u64,
    pub at: String,
    /// "fader", "fader-quick", "clock", "gain", "rename", "relay-bind",
    /// "relay-unbind", "crosspoint-settings", "crosspoint-reset", "globe".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    pub value: serde_json::Value,
}
