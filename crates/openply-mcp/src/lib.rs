//! `openply-mcp`: a local server for the Model Context Protocol. An AI agent hands over a finished
//! game as PGN and gets it back graded, with the comments of OpenPly's built-in coach.
//!
//! * [`server`]: the protocol side, one tool per method, over stdio.
//! * [`annotate`]: from a game and its analysis to the answer an agent reads.
//! * [`engine`]: finds and runs the local Stockfish.
//! * [`app`]: what is read from OpenPly's own database, always read-only.
//!
//! The server is optional and separate: OpenPly neither starts nor needs it. FAIR PLAY: a game
//! without a final result is refused, and no tool takes a bare position. Nothing here writes to
//! OpenPly's data or uses the network.

pub mod annotate;
pub mod app;
pub mod engine;
pub mod server;

/// Milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}
