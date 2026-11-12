//! Requests: routing asks, GPIO, renames, labels, relay bindings and the vendor policy.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// Requests, replies, connections
// ---------------------------------------------------------------------------

/// A seeker asking for a trunk. Dropped as `<id>.json` into
/// TRUNK-CASTER-INTERFACE, or POSTed to `/api/request`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    /// Caller-chosen id. If omitted, the runtime assigns one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Who is asking (a person, a panel, a system).
    pub who: String,
    /// Frame the conversation starts on.
    pub from: String,
    /// Frame the conversation must reach.
    pub to: String,
    /// User port on `from`; lowest free port if omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_port: Option<usize>,
    /// User port on `to`; lowest free port if omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_port: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, rename = "where", skip_serializing_if = "Option::is_none")]
    pub where_: Option<String>,
    /// Hold time in simulated seconds. Omitted means: until the request
    /// file is removed or `/api/release` is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_seconds: Option<f64>,
    /// GPIO commands to send down the same trunk path as soon as the
    /// connection is granted (call light, tally, relay).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gpio: Vec<GpioCommand>,
}

/// What each GPIO pin does: the intercom key functions. A command carries
/// the pin; the function follows from it (or is named explicitly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GpioFunction {
    /// Pin 1: blink the panel's light at both ends.
    BlinkPanel,
    /// Pin 2: check the status of the lights on the frames of this call.
    CheckLights,
    /// Pin 3: latch the key: the line stays up, never parked or swept.
    SetLatch,
    /// Pin 4: listen: the line is listen-only.
    SetListen,
    /// Pin 5: unlatch.
    UnsetLatch,
    /// Pin 6: clear: latch and listen off, lease reset.
    Clear,
    /// Pin 7: last caller: who last called each end, shown on the light.
    LastCaller,
    /// Pin 8: ping, acknowledged and logged, nothing else.
    Ping,
}

impl GpioFunction {
    pub fn from_pin(pin: u32) -> GpioFunction {
        match pin {
            1 => GpioFunction::BlinkPanel,
            2 => GpioFunction::CheckLights,
            3 => GpioFunction::SetLatch,
            4 => GpioFunction::SetListen,
            5 => GpioFunction::UnsetLatch,
            6 => GpioFunction::Clear,
            7 => GpioFunction::LastCaller,
            _ => GpioFunction::Ping,
        }
    }
    pub fn pin(self) -> u32 {
        match self {
            GpioFunction::BlinkPanel => 1,
            GpioFunction::CheckLights => 2,
            GpioFunction::SetLatch => 3,
            GpioFunction::SetListen => 4,
            GpioFunction::UnsetLatch => 5,
            GpioFunction::Clear => 6,
            GpioFunction::LastCaller => 7,
            GpioFunction::Ping => 8,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GpioFunction::BlinkPanel => "blink panel",
            GpioFunction::CheckLights => "check lights",
            GpioFunction::SetLatch => "set latch",
            GpioFunction::SetListen => "set listen",
            GpioFunction::UnsetLatch => "unset latch",
            GpioFunction::Clear => "clear",
            GpioFunction::LastCaller => "last caller",
            GpioFunction::Ping => "ping",
        }
    }
    pub fn all() -> [GpioFunction; 8] {
        [
            GpioFunction::BlinkPanel,
            GpioFunction::CheckLights,
            GpioFunction::SetLatch,
            GpioFunction::SetListen,
            GpioFunction::UnsetLatch,
            GpioFunction::Clear,
            GpioFunction::LastCaller,
            GpioFunction::Ping,
        ]
    }
}

/// A GPIO command that travels through the trunk caster along a
/// connection's path. POST `/api/gpio` or include in a `Request`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpioCommand {
    /// Connection to ride on. Filled in by the runtime when sent with a
    /// request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    pub pin: u32,
    /// Closed (true) or open (false).
    pub state: bool,
    /// The key function; derived from the pin when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<GpioFunction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A GPIO command as delivered: one line of `gpio.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpioEvent {
    pub seq: u64,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_time: Option<f64>,
    pub connection: String,
    pub who: String,
    pub pin: u32,
    pub state: bool,
    pub from_frame: String,
    pub to_frame: String,
    /// Frames the command passed through, endpoints included.
    pub path: Vec<String>,
    pub trunks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What the pin did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<GpioFunction>,
    /// What came back: light states for check-lights, the last callers for
    /// last-caller, the latch/listen state after a set or clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
}

/// Rename a user port. POST `/api/rename`. The 6/8/16 cuts are derived
/// from `name` unless given explicitly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rename {
    pub frame: String,
    pub port: usize,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l6: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l8: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l16: Option<String>,
}

/// Logged whenever a name is longer than a 6- or 8-character panel shows:
/// one line of `TRUNK-USERS/labels.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelEvent {
    pub seq: u64,
    pub at: String,
    pub frame: String,
    pub port: String,
    pub label: crate::sdk::labels::Label,
    /// "over6", "over8" or "over6,over8".
    pub over: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    pub origin: String,
}

/// A local sound device seen by the relay page (browser side).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundDevice {
    pub device_id: String,
    pub label: String,
    /// "input" or "output".
    pub kind: String,
}

/// Bind a local sound device to a relay port. POST `/api/relay/bind`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayBinding {
    pub matrix: String,
    pub port: usize,
    pub device_id: String,
    pub device_label: String,
    pub kind: String,
}

/// Something the local sound card relay noticed: a level over the
/// threshold, a device appearing or a binding. POST `/api/relay/event`,
/// appended to `TRUNK-RELAY/events.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayEvent {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub at: String,
    /// "over", "device", "bind", "unbind".
    pub kind: String,
    pub device_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<usize>,
    /// Peak level in dBFS when `kind == "over"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_dbfs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_dbfs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How a rename reaches one vendor's equipment. Lives in
/// `TRUNK-CASTER-SDK/vendor-policy.json`, keyed by vendor folder name, with
/// a `default` entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameTransport {
    /// "sdk" (stays inside Trunk-Caster), "snmp" (SNMP SET), "native"
    /// (vendor API, not yet wired).
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Host or host:port to send to. None = build the PDU, log it, do not send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// OID prefix; the user-port index is appended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorPolicy {
    pub renames: std::collections::BTreeMap<String, RenameTransport>,
}

impl Default for VendorPolicy {
    fn default() -> Self {
        let mut renames = std::collections::BTreeMap::new();
        renames.insert(
            "default".to_string(),
            RenameTransport {
                transport: "sdk".into(),
                version: None,
                community: None,
                port: None,
                target: None,
                oid: None,
                note: Some("Rename is kept inside Trunk-Caster and shown in advertisements.".into()),
            },
        );
        renames.insert(
            "RTS".to_string(),
            RenameTransport {
                transport: "snmp".into(),
                version: Some("2c".into()),
                community: Some("private".into()),
                port: Some(161),
                target: None,
                oid: Some("1.3.6.1.4.1.99999.1.2.1.3".into()),
                note: Some(
                    "RTS port label over SNMP SET (ODIN/ADAM). The RTS SNMP manual lists monitoring only: \
                     confirm the writable port-name OID against the RTS MIB and set `target` to the frame's address."
                        .into(),
                ),
            },
        );
        VendorPolicy { renames }
    }
}

impl VendorPolicy {
    pub fn for_vendor(&self, vendor: &str) -> Option<&RenameTransport> {
        self.renames.get(vendor).or_else(|| self.renames.get("default"))
    }
}

/// One rename as dispatched to one vendor: a line of `renames.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameDispatch {
    pub seq: u64,
    pub at: String,
    pub frame: String,
    pub port: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_name: Option<String>,
    pub new_name: String,
    pub vendor: String,
    pub transport: String,
    /// Human-readable description of what was built, e.g. the OID and value.
    pub detail: String,
    /// Encoded packet, hex, when the transport builds one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub sent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
}
