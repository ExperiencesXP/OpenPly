//! Getting games in: PGN text (one or many games), chess.com public API (monthly archives) and
//! Lichess export API (NDJSON with PGN). Everything normalizes to `openply_core::Game` with ids
//! from `openply_core::ids`, think times from `openply_core::timecontrol::think_times` and the
//! platform's stated speed category kept verbatim.
//!
//! FROZEN CONTRACT: public signatures are the integration surface.

pub mod chesscom;
pub mod lichess;
pub mod pgn;
pub mod server_evals;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("PGN parse error in game {index}: {message}")]
    Pgn { index: usize, message: String },
    #[error("illegal move {san} at ply {ply} in game {index}")]
    IllegalMove {
        index: usize,
        ply: usize,
        san: String,
    },
    #[error("network error: {0}")]
    Network(String),
    #[error("HTTP {status} from {url}")]
    Http { status: u16, url: String },
    #[error("rate limited by {0}; retry later")]
    RateLimited(String),
    #[error("user not found: {0}")]
    UserNotFound(String),
    #[error("unexpected response: {0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, ImportError>;

/// User agent for every API request (both platforms ask for an identifying UA).
pub const USER_AGENT: &str = concat!(
    "OpenPly/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/ExperiencesXP/OpenPly)"
);
