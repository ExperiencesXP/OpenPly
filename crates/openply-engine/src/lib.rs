//! Native engine layer.
//!
//! * [`uci`]: UCI protocol parsing (pure).
//! * [`process`]: one supervised engine process (spawn, handshake, options, `go`, stop, restart on
//!   crash, kill on drop).
//! * [`analyze`]: whole-game analysis in passes (fast -> deep), emitting progress events.
//! * [`sealed`]: during-game analysis store. FAIR-PLAY INVARIANT: stored evals of a live game
//!   leave this module only through `end()`, which consumes the entry; there is no other getter.
//!   The positions themselves go to the background worker in `openply-link` as opaque jobs.
//!
//! FROZEN CONTRACT: public signatures are the integration surface.

pub mod analyze;
mod board;
pub mod budget;
pub mod discover;
pub mod ladder;
pub mod managed;
pub mod options;
pub mod process;
pub mod sealed;
pub mod timed;
pub mod trust;
pub mod uci;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("engine binary not found: {0}")]
    NotFound(String),
    #[error("engine failed to start: {0}")]
    Spawn(String),
    #[error("engine protocol error: {0}")]
    Protocol(String),
    #[error("engine exited unexpectedly")]
    Crashed,
    #[error("engine timed out after {0} ms")]
    Timeout(u64),
    #[error("analysis cancelled")]
    Cancelled,
    #[error("invalid position: {0}")]
    InvalidPosition(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, EngineError>;
