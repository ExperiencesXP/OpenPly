//! `openskak.game.v1` / `openskak.games.v1` interchange envelopes (OpenSkak `src/core/export.ts`).
//! Used by `archive.push` over Ply Link and by file import/export.

use crate::{Game, Result};

pub const GAME_FORMAT: &str = "openskak.game.v1";
pub const COLLECTION_FORMAT: &str = "openskak.games.v1";

/// Parse a single-game or collection envelope into games normalized for the archive
/// (`source = OpenSkak` when `pushed` is true, else the platform implied by the game).
/// Unknown extra fields are ignored; missing required fields are an error per game.
pub fn parse_envelope(json: &str, pushed: bool) -> Result<Vec<Result<Game>>> {
    let _ = (json, pushed);
    unimplemented!("lane A")
}

/// Export games as an `openskak.games.v1` collection that OpenSkak can import.
pub fn export_collection(games: &[Game], now_ms: i64) -> Result<String> {
    let _ = (games, now_ms);
    unimplemented!("lane A")
}
