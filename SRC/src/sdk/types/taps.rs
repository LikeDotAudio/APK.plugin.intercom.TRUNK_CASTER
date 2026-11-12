//! TAPS and Mixes, voices, bandwidth (GET /api/taps, /api/voices, /api/bandwidth).
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// TAPS and Mixes, voices, bandwidth (GET /api/taps, /api/voices, /api/bandwidth)
// ---------------------------------------------------------------------------

/// One little fader: one closed crosspoint inside a frame, the thing coming
/// in on `input` crossed to `output`. Set it with `POST /api/gain`
/// `{frame, input, output, db}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapFader {
    pub input: String,
    pub output: String,
    pub connection: String,
    #[serde(default)]
    pub who: String,
    /// -60..+20, 0 is unity.
    pub db: f64,
}

/// One frame's strip on the mixer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapStrip {
    pub frame: String,
    pub site: String,
    pub protocol: String,
    #[serde(default)]
    pub vendor: String,
    /// The espeak-ng voice the frame speaks in (`voice::accent_of`).
    pub accent: String,
    /// What the frame's voice puts on the wire right now, both cuts.
    pub kbps: f64,
    pub faders: Vec<TapFader>,
}

/// `GET /api/taps`: the whole mixer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Taps {
    pub frames: usize,
    pub crosspoints: usize,
    /// Crosspoints off unity.
    pub trimmed: usize,
    pub strips: Vec<TapStrip>,
}

/// `POST /api/taps/unity` `{frame?, who?}`: every crosspoint (of one frame,
/// or of all) back to 0 dB.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TapsUnity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// The reply to `POST /api/taps/unity`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapsUnityResult {
    pub reset: usize,
}

/// `GET /api/voices/<frame>`: one frame's voice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameVoice {
    pub frame: String,
    pub site: String,
    pub country: String,
    pub airport: String,
    pub accent: String,
    pub kbps: f64,
    /// Bytes heard from this frame since the caster started.
    pub bytes: u64,
    /// The newest re-assembled recordings, and where to fetch their WAVs.
    pub ident: Option<crate::sdk::voice::Assembled>,
    pub call: Option<crate::sdk::voice::Assembled>,
    pub ident_wav: Option<String>,
    pub call_wav: Option<String>,
}

/// `GET /api/voices`: everything heard so far.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceSummary {
    pub chunks_in: u64,
    pub bad_chunks: u64,
    pub recordings: u64,
    pub corrected_seconds: u64,
    pub lost_seconds: u64,
    /// Recordings still waiting for chunks.
    pub waiting: usize,
    pub kbps: f64,
    pub talking: usize,
    pub by_protocol_kbps: std::collections::BTreeMap<String, f64>,
    pub link: Option<crate::sdk::mqtt::LinkStats>,
    pub latest: Vec<crate::sdk::voice::Assembled>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolLoad {
    pub protocol: String,
    pub talking: usize,
    pub kbps: f64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameLoad {
    pub frame: String,
    pub protocol: String,
    pub calls: usize,
    pub kbps: f64,
    pub bytes: u64,
}

/// One trunk's share of the voice: every call it carries brings the voices of
/// both its ends (each frame's rate shared between its calls).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrunkLoad {
    pub trunk: String,
    pub a_frame: String,
    pub b_frame: String,
    pub calls: usize,
    pub capacity: usize,
    pub kbps: f64,
    pub kbps_per_channel: f64,
}

/// `GET /api/bandwidth`: the bandwidth simulation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bandwidth {
    /// Seconds the rates average over.
    pub window_s: u64,
    /// Voice on the wire into the caster, both cuts, kbit/s.
    pub kbps: f64,
    /// The same voice summed over every trunk hop it rides.
    pub carried_kbps: f64,
    pub talking: usize,
    pub bytes: u64,
    pub by_protocol: Vec<ProtocolLoad>,
    /// Busiest first.
    pub frames: Vec<FrameLoad>,
    /// Busiest first.
    pub trunks: Vec<TrunkLoad>,
}

/// `GET /api/airports`: every site with its airport code and accent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Airport {
    pub site: String,
    pub country: String,
    pub airport: String,
    /// The accent of the site (variant left out: each frame adds its own).
    pub accent: String,
}

impl Trunk {
    pub fn used(&self) -> usize {
        self.connections.len()
    }
    pub fn free(&self) -> usize {
        self.capacity.saturating_sub(self.used())
    }
    pub fn joins(&self, x: &str, y: &str) -> bool {
        (self.a_frame == x && self.b_frame == y) || (self.a_frame == y && self.b_frame == x)
    }
    pub fn touches(&self, f: &str) -> bool {
        self.a_frame == f || self.b_frame == f
    }
    /// Caster used on `frame`, if this trunk touches it.
    pub fn caster_on(&self, frame: &str) -> Option<usize> {
        if self.a_frame == frame {
            Some(self.a_caster)
        } else if self.b_frame == frame {
            Some(self.b_caster)
        } else {
            None
        }
    }
    pub fn peer_of(&self, frame: &str) -> Option<&str> {
        if self.a_frame == frame {
            Some(&self.b_frame)
        } else if self.b_frame == frame {
            Some(&self.a_frame)
        } else {
            None
        }
    }
}
