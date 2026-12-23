//! Finished games as `archive.add` carries them, turned into archive records.
//!
//! An entry is either a complete PGN, or PGN headers with the moves in UCI notation (and optional
//! clocks). The second form lets an extension forward a game without a chess library of its own:
//! the moves are replayed and written as SAN here, and both forms go through the app's PGN parser,
//! so a game added from a browser is stored exactly like an imported one.
//!
//! A game without a final result is refused. That is the host's half of the fair-play rule; the
//! extension already stops before it reads the moves of a game that is still being played.

use std::fmt::Write as _;

use openply_core::{Game, GameResult, Platform, START_FEN};
use serde::Deserialize;
use serde_json::Value;
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Position};

/// Longest PGN one entry may carry, in bytes.
pub const MAX_PGN_BYTES: usize = 256 * 1024;
/// Most moves one entry may carry (the longest legal games stay far below this).
pub const MAX_MOVES: usize = 2_000;
/// Most headers one entry may carry.
pub const MAX_HEADERS: usize = 64;
/// Longest header value, in bytes.
pub const MAX_HEADER_VALUE: usize = 1024;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Entry {
    Pgn(PgnEntry),
    Moves(MovesEntry),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PgnEntry {
    pgn: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MovesEntry {
    headers: serde_json::Map<String, Value>,
    moves: Vec<String>,
    /// Time left after each move; shorter than `moves` when the tail is unknown.
    #[serde(default)]
    clocks_ms: Vec<u64>,
}

/// Reads one `archive.add` entry. The error is a sentence for the extension's user.
pub fn read(entry: &Value, now_ms: i64) -> Result<Game, String> {
    let entry: Entry = serde_json::from_value(entry.clone())
        .map_err(|_| "a game needs either pgn, or headers and moves".to_string())?;
    let pgn = match entry {
        Entry::Pgn(entry) => entry.pgn,
        Entry::Moves(entry) => pgn_from_moves(&entry)?,
    };
    if pgn.len() > MAX_PGN_BYTES {
        return Err(format!("the game is longer than {MAX_PGN_BYTES} bytes"));
    }
    let mut games = openply_import::pgn::parse_pgn(&pgn, None, now_ms);
    let game = match games.len() {
        1 => games.remove(0).map_err(|error| error.to_string())?,
        0 => return Err("the PGN holds no game".to_string()),
        _ => return Err("an entry holds exactly one game".to_string()),
    };
    if game.result == GameResult::Unknown {
        return Err("the game has no final result, so it is not finished".to_string());
    }
    if !matches!(game.platform, Platform::ChessCom | Platform::Lichess)
        || game.external_id.is_none()
    {
        return Err("the game does not name its chess.com or Lichess page".to_string());
    }
    if game.moves.is_empty() {
        return Err("the game has no moves".to_string());
    }
    Ok(game)
}

fn pgn_from_moves(entry: &MovesEntry) -> Result<String, String> {
    if entry.headers.len() > MAX_HEADERS {
        return Err(format!("a game carries at most {MAX_HEADERS} headers"));
    }
    if entry.moves.len() > MAX_MOVES {
        return Err(format!("a game carries at most {MAX_MOVES} moves"));
    }
    let mut pgn = String::new();
    let (mut fen, mut result) = (START_FEN, "*");
    for (name, value) in &entry.headers {
        let valid_name = !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let value = value
            .as_str()
            .filter(|text| text.len() <= MAX_HEADER_VALUE && !text.chars().any(char::is_control));
        let (true, Some(value)) = (valid_name, value) else {
            return Err("a header is not a short name and a short text".to_string());
        };
        match name.as_str() {
            "FEN" if !value.is_empty() => fen = value,
            "Result" => result = value,
            _ => {}
        }
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(pgn, "[{name} \"{escaped}\"]");
    }
    pgn.push('\n');

    let mut position: Chess = fen
        .parse::<Fen>()
        .ok()
        .and_then(|fen| fen.into_position(CastlingMode::Standard).ok())
        .ok_or("the start position is not a legal position")?;
    for (index, text) in entry.moves.iter().enumerate() {
        let illegal = || format!("move {} is not legal", index + 1);
        let played = text
            .parse::<UciMove>()
            .ok()
            .and_then(|uci| uci.to_move(&position).ok())
            .ok_or_else(illegal)?;
        let number = position.fullmoves();
        match position.turn() {
            Color::White => _ = write!(pgn, "{number}. "),
            Color::Black => _ = write!(pgn, "{number}... "),
        }
        let san = SanPlus::from_move_and_play_unchecked(&mut position, played);
        let _ = write!(pgn, "{san} ");
        if let Some(ms) = entry.clocks_ms.get(index) {
            let seconds = ms / 1000;
            let _ = write!(
                pgn,
                "{{[%clk {}:{:02}:{:02}.{}]}} ",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60,
                ms % 1000 / 100
            );
        }
    }
    // Anything but a real result would only corrupt the movetext; `read` refuses it by result.
    pgn.push_str(match result {
        "1-0" | "0-1" | "1/2-1/2" => result,
        _ => "*",
    });
    pgn.push('\n');
    Ok(pgn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_735_689_600_000;

    fn with_moves(result: &str, moves: &[&str]) -> Value {
        json!({
            "headers": {
                "Event": "Live Chess", "Site": "Chess.com", "Date": "2026.12.01",
                "White": "alex \"the\" rook", "Black": "sam", "Result": result,
                "TimeControl": "180+2", "Link": "https://www.chess.com/game/live/1234567"
            },
            "moves": moves,
            "clocksMs": [180_900, 179_100]
        })
    }

    #[test]
    fn moves_are_replayed_into_the_same_record_as_a_pgn() {
        let game = read(&with_moves("0-1", &["f2f3", "e7e5", "g2g4", "d8h4"]), NOW).unwrap();
        assert_eq!(game.id.as_str(), "chesscom:1234567");
        assert_eq!(game.white.name, "alex \"the\" rook");
        assert_eq!(game.result, GameResult::BlackWins);
        let sans: Vec<&str> = game
            .moves
            .iter()
            .map(|m| m.san.trim_end_matches(['#', '+']))
            .collect();
        assert_eq!(sans, ["f3", "e5", "g4", "Qh4"]);
        assert_eq!(game.moves[0].clock_ms, Some(180_900));
        assert_eq!(game.moves[2].clock_ms, None);
        assert_eq!(game.time_control.initial_ms, 180_000);

        let again = read(&json!({ "pgn": game.pgn }), NOW).unwrap();
        assert_eq!(again.id, game.id);
        assert_eq!(again.moves, game.moves);
    }

    #[test]
    fn castling_and_promotion_survive_the_replay() {
        let mut entry = with_moves("1-0", &["e1g1", "h7h6", "a7a8q"]);
        entry["headers"]["SetUp"] = json!("1");
        entry["headers"]["FEN"] = json!("4k3/P6p/8/8/8/8/8/4K2R w K - 0 1");
        let game = read(&entry, NOW).unwrap();
        assert_eq!(game.moves[0].san, "O-O");
        assert!(
            game.moves[2].san.starts_with("a8=Q"),
            "{}",
            game.moves[2].san
        );
    }

    #[test]
    fn an_unfinished_game_is_refused_in_both_forms() {
        for entry in [
            with_moves("*", &["e2e4"]),
            with_moves("1-0 *", &["e2e4"]),
            json!({ "pgn": "[Site \"https://lichess.org/abcd1234\"]\n[Result \"*\"]\n\n1. e4 e5 *" }),
        ] {
            let error = read(&entry, NOW).unwrap_err();
            assert!(error.contains("not finished"), "{error}");
        }
    }

    #[test]
    fn unusable_entries_are_explained() {
        for (entry, reason) in [
            (json!({}), "either pgn"),
            (json!({ "pgn": 1 }), "either pgn"),
            (json!({ "pgn": "" }), "no game"),
            (json!({ "pgn": "1. e4 e5 1-0" }), "does not name its"),
            (with_moves("1-0", &["e2e5"]), "move 1 is not legal"),
            (with_moves("1-0", &[]), "no moves"),
            (json!({ "headers": { "a b": "x" }, "moves": [] }), "header"),
            (
                json!({ "headers": { "White": "x\n[Result \"1-0\"]" }, "moves": [] }),
                "header",
            ),
            (
                json!({ "pgn": "x".repeat(MAX_PGN_BYTES + 1) }),
                "longer than",
            ),
        ] {
            let error = read(&entry, NOW).unwrap_err();
            assert!(error.contains(reason), "{entry}: {error}");
        }
    }
}
