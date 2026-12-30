//! OpenPly core: the domain model shared by every crate, the SQLite archive of record, game
//! identity (dedupe ids compatible with OpenSkak), time-control parsing and the
//! `openskak.game(s).v1` interchange envelope.
//!
//! FROZEN CONTRACT: the public types and function signatures in this crate are the integration
//! surface between parallel work lanes. Implementations may change freely; public shapes change
//! only through the orchestrator.

pub mod analysis;
pub mod archive;
pub mod backup;
pub mod class;
pub mod engine_profile;
pub mod envelope;
pub mod error;
pub mod ids;
pub mod model;
pub mod paths;
pub mod pgn_tags;
pub mod position_index;
pub mod setting_keys;
pub mod timecontrol;

pub use analysis::*;
pub use class::MoveClass;
pub use engine_profile::{Backend, EngineProfile};
pub use error::{CoreError, Result};
pub use model::*;
