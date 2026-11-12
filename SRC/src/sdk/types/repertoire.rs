//! Repertoire: protocols and their vendor implementations.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// Repertoire: protocols and their vendor implementations
// ---------------------------------------------------------------------------

/// Broad family a protocol belongs to. Used for grouping in advertisements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Family {
    /// Analog party-line / point-to-point audio (2-Wire, 4-Wire).
    AnalogAudio,
    /// Audio over IP (Dante, AES67, Livewire, OMNEO, RVON, IVC-32).
    AudioOverIp,
    /// Telephony-style signalling (SIP).
    Telephony,
    /// Discrete control and monitoring (GPIO, SNMP).
    Control,
    /// Wireless beltpack systems (FreeSpeak, Bolero, TETRA).
    Wireless,
    /// Video / media transport (SMPTE-2110, MediorNet).
    MediaTransport,
    /// Vendor-specific partyline or digital variants not otherwise classed.
    Other,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::AnalogAudio => "Analog audio",
            Family::AudioOverIp => "Audio over IP",
            Family::Telephony => "Telephony",
            Family::Control => "Control",
            Family::Wireless => "Wireless",
            Family::MediaTransport => "Media transport",
            Family::Other => "Other",
        }
    }
}

/// What the runtime learned from reading one manual.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManualDigest {
    /// The `**Type:**` line, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Body of the "Trunking notes" section, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunking_notes: Option<String>,
    /// Body of the "Talking to the panel" section, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_notes: Option<String>,
    /// Section headings found, in order.
    #[serde(default)]
    pub sections: Vec<String>,
}

/// One vendor's implementation of a protocol, as found in the manuals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Implementation {
    /// Vendor folder name, e.g. "Riedel".
    pub vendor: String,
    /// Vendor flavour of the protocol, e.g. "Performer" for Riedel 2-Wire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flavor: Option<String>,
    /// Manuals and API references found, relative to the protocol folder.
    pub documents: Vec<PathBuf>,
    /// Where the documents live (absolute).
    pub source: PathBuf,
    #[serde(default)]
    pub digest: ManualDigest,
}

/// A protocol in the discovered repertoire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Protocol {
    /// Stable kebab-case identifier, e.g. "dante", "2-wire".
    pub id: String,
    /// Human-readable name, e.g. "Dante".
    pub name: String,
    pub family: Family,
    /// Every vendor that implements this protocol, in discovery order.
    pub implementations: Vec<Implementation>,
    /// Brand-neutral manuals for the protocol itself (a folder named after
    /// the protocol under KNOWN PROTOCOLS with documents directly inside).
    #[serde(default)]
    pub documents: Vec<PathBuf>,
    #[serde(default)]
    pub digest: ManualDigest,
}

impl Protocol {
    pub fn vendors(&self) -> Vec<&str> {
        self.implementations.iter().map(|i| i.vendor.as_str()).collect()
    }
    pub fn document_count(&self) -> usize {
        self.documents.len() + self.implementations.iter().map(|i| i.documents.len()).sum::<usize>()
    }

    /// The `**Type:**` line: the protocol's own manual first, then any vendor's.
    pub fn kind(&self) -> Option<&str> {
        self.digest.kind.as_deref().or_else(|| self.implementations.iter().find_map(|i| i.digest.kind.as_deref()))
    }
}
