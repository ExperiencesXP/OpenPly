//! PGN import. Handles multi-game files, `%clk` comments (H:MM:SS and H:MM:SS.f), FEN/SetUp
//! starts, chess.com and Lichess header conventions, BOM and CRLF.

use openply_core::{Game, Platform};

use crate::Result;

/// Parse every game in `text`. Each game is parsed independently: one bad game does not stop the
/// rest. `platform_hint` is used when headers do not reveal the platform.
pub fn parse_pgn(text: &str, platform_hint: Option<Platform>, now_ms: i64) -> Vec<Result<Game>> {
    let _ = (text, platform_hint, now_ms);
    unimplemented!("lane I")
}

/// Render a game back to PGN: original headers, SAN moves, `%clk` comments, and (when given)
/// class annotations as NAG glyphs.
pub fn to_pgn(game: &Game, annotations: Option<&[Option<&'static str>]>) -> String {
    let _ = (game, annotations);
    unimplemented!("lane I")
}
