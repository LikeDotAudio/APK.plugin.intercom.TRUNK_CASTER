//! Every JSON shape exchanged between Trunk-Caster components.
//!
//! Naming: a **frame** is a virtual intercom matrix advertised per
//! protocol (56 user ports + 8 casters). A **caster** is a trunk port. A
//! **trunk** is a link between two casters on two frames carrying up to
//! `channels_per_trunk` conversations. A **connection** is one conversation
//! routed over one or more trunks (hops). A **panel** is a user port on a
//! frame. A **crosspoint** is a closed input→output switch inside one
//! frame's matrix.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// One file per family under `types/`; every name is re-exported here, so
// `crate::sdk::types::X` and `crate::sdk::X` are unchanged.
mod repertoire;
mod frames;
mod requests;
mod connections;
mod taps;
mod users;
mod crosspoints;
mod simulator;
mod relay;
mod globe;
mod recorder;

pub use repertoire::*;
pub use frames::*;
pub use requests::*;
pub use connections::*;
pub use taps::*;
pub use users::*;
pub use crosspoints::*;
pub use simulator::*;
pub use relay::*;
pub use globe::*;
pub use recorder::*;

#[cfg(test)]
mod tests;
