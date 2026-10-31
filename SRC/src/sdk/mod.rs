// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The Trunk-Caster SDK's model, ported in (ROAD-3440).
//!
//! `types`, `labels`, `sites`, `voice`, `wardbeck` and `folders` are the
//! Trunk-Caster SDK's own files (imported as `INTERCOM.Caster/SRC/TRUNK-CASTER-SDK/src`; the crate retired there, ROAD-3453):
//! the caster's state is still these structs, persisted as before. What
//! crosses the bus is the APK contract, `apkaudio_contracts::trunk`, whose
//! documents carry these structs' field names (contracts/TRUNK.md).
//! `mqtt` is new: the old link's interface on rumqttc and the contract's topics.

pub mod folders;
pub mod labels;
pub mod mqtt;
pub mod sites;
pub mod types;
pub mod voice;
pub mod wardbeck;

pub use labels::Label;
pub use sites::{continent_of, ocean_between, Site, Sites, Tier};
pub use types::*;
pub use wardbeck::{Line as WbLine, Switch};

/// Wire-format version. Bump when a JSON shape changes incompatibly.
pub const WIRE_VERSION: u32 = 1;
