//! `openskak.game.v1` / `openskak.games.v1` interchange envelopes (OpenSkak `src/core/export.ts`).
//! Used by `archive.push` over Ply Link and by file import/export.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::content_ids_for_game;
use crate::timecontrol::think_times;
use crate::{
    Color, CoreError, Game, GameId, GameResult, MoveRecord, Opening, Platform, Player, Result,
    Source, Speed, SpeedOrigin, TimeControl,
};

pub const GAME_FORMAT: &str = "openskak.game.v1";
pub const COLLECTION_FORMAT: &str = "openskak.games.v1";

/// Parse a single-game or collection envelope into games normalized for the archive
/// (`source = OpenSkak` when `pushed` is true, else the platform implied by the game).
/// Unknown extra fields are ignored; missing required fields are an error per game.
pub fn parse_envelope(json: &str, pushed: bool) -> Result<Vec<Result<Game>>> {
    let payload: Value = serde_json::from_str(json)?;
    let Value::Object(mut object) = payload else {
        return Err(CoreError::Invalid(
            "game export is not a JSON object".into(),
        ));
    };

    if let Some(format) = object.get("format") {
        match format.as_str() {
            Some(known) if known == GAME_FORMAT || known == COLLECTION_FORMAT => {}
            Some(other) => {
                return Err(CoreError::Invalid(format!(
                    "unsupported game export format \"{other}\""
                )));
            }
            // OpenSkak treats an absent or non-string `format` as its own output.
            None if format.is_null() => {}
            None => {
                return Err(CoreError::Invalid(format!(
                    "unsupported game export format {format}"
                )));
            }
        }
    }

    if let Some(games) = object.remove("games") {
        let Value::Array(games) = games else {
            return Err(CoreError::Invalid(
                "game collection is missing the games array".into(),
            ));
        };
        return Ok(games
            .into_iter()
            .map(|value| read_game(value, pushed))
            .collect());
    }

    match object.remove("game") {
        Some(value) => Ok(vec![read_game(value, pushed)]),
        None => Err(CoreError::Invalid(
            "game export is missing the game payload".into(),
        )),
    }
}

/// Export games as an `openskak.games.v1` collection that OpenSkak can import.
pub fn export_collection(games: &[Game], now_ms: i64) -> Result<String> {
    let games: Vec<SkGameOut<'_>> = games.iter().map(write_game).collect();
    let collection = CollectionOut {
        format: COLLECTION_FORMAT,
        exported_at: now_ms,
        games,
    };
    let mut json = serde_json::to_string_pretty(&collection)?;
    json.push('\n');
    Ok(json)
}

/// One game as OpenSkak serialises it. Field order matches `src/shared/types.ts` so the output
/// is byte-identical to `export.ts` for games that carry no analysis reference.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkGameOut<'a> {
    id: &'a str,
    source: &'static str,
    pgn: &'a str,
    white: &'a str,
    black: &'a str,
    user_color: Option<&'static str>,
    time_control: SkTimeOut,
    rated: bool,
    result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    termination: Option<&'a str>,
    rated_at: i64,
    initial_fen: &'a str,
    moves: Vec<SkMoveOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opening: Option<SkOpeningOut<'a>>,
    imported_at: i64,
    updated_at: i64,
}

#[derive(Debug, Serialize)]
struct SkTimeOut {
    initial: u64,
    increment: u64,
    family: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkMoveOut<'a> {
    san: &'a str,
    uci: &'a str,
    fen: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    clk_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
struct SkOpeningOut<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    eco: Option<&'a str>,
    name: &'a str,
    ply: u16,
}

#[derive(Debug, Serialize)]
struct CollectionOut<'a> {
    format: &'static str,
    #[serde(rename = "exportedAt")]
    exported_at: i64,
    games: Vec<SkGameOut<'a>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkGameIn {
    id: String,
    source: String,
    #[serde(default)]
    pgn: Option<String>,
    white: String,
    black: String,
    #[serde(default)]
    user_color: Option<String>,
    time_control: SkTimeIn,
    rated: bool,
    result: String,
    #[serde(default)]
    termination: Option<String>,
    rated_at: f64,
    initial_fen: String,
    moves: Vec<SkMoveIn>,
    #[serde(default)]
    opening: Option<SkOpeningIn>,
    imported_at: f64,
    updated_at: f64,
}

#[derive(Debug, Deserialize)]
struct SkTimeIn {
    initial: f64,
    increment: f64,
    family: SkFamily,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SkFamily {
    Bullet,
    Blitz,
    Rapid,
    Classical,
    Daily,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkMoveIn {
    san: String,
    uci: String,
    fen: String,
    #[serde(default)]
    clk_ms: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct SkOpeningIn {
    #[serde(default)]
    eco: Option<String>,
    name: String,
    #[serde(default)]
    ply: Option<f64>,
}

fn read_game(value: Value, pushed: bool) -> Result<Game> {
    let raw: SkGameIn = serde_json::from_value(value)?;

    require_non_empty(&raw.id, "id")?;
    require_non_empty(&raw.white, "white")?;
    require_non_empty(&raw.black, "black")?;
    require_non_empty(&raw.result, "result")?;
    require_non_empty(&raw.initial_fen, "initialFen")?;
    // OpenSkak requires the field to be present but allows it to be empty (a pruned game).
    let pgn = raw.pgn.ok_or_else(|| {
        CoreError::Invalid("game export field \"pgn\" is missing or invalid".into())
    })?;

    let platform = match raw.source.as_str() {
        "chesscom" => Platform::ChessCom,
        "lichess" => Platform::Lichess,
        "pgn" => Platform::Unknown,
        other => {
            return Err(CoreError::Invalid(format!(
                "game export field \"source\" is missing or invalid (\"{other}\")"
            )));
        }
    };
    let source = if pushed {
        Source::OpenSkak
    } else {
        match platform {
            Platform::ChessCom => Source::ChessCom,
            Platform::Lichess => Source::Lichess,
            Platform::Otb | Platform::Unknown | Platform::Practice => Source::Pgn,
        }
    };
    let user_color = match raw.user_color.as_deref() {
        None | Some("") => None,
        Some("w") => Some(Color::White),
        Some("b") => Some(Color::Black),
        Some(other) => {
            return Err(CoreError::Invalid(format!(
                "game \"{}\" has an invalid userColor (\"{other}\")",
                raw.id
            )));
        }
    };

    let initial_ms = seconds_to_ms(raw.time_control.initial, "timeControl.initial")?;
    let increment_ms = seconds_to_ms(raw.time_control.increment, "timeControl.increment")?;
    let speed = Some(match raw.time_control.family {
        SkFamily::Bullet => Speed::Bullet,
        SkFamily::Blitz => Speed::Blitz,
        SkFamily::Rapid => Speed::Rapid,
        SkFamily::Classical => Speed::Classical,
        SkFamily::Daily => Speed::Daily,
    });
    let daily_seconds_per_move = match raw.time_control.family {
        SkFamily::Daily if initial_ms > 0 => Some(initial_ms / 1000),
        _ => None,
    };
    let time_control = TimeControl {
        raw: raw_time_control(initial_ms, increment_ms),
        initial_ms,
        increment_ms,
        delay_ms: 0,
        delay_kind: crate::DelayKind::None,
        periods: Vec::new(),
        daily_seconds_per_move,
        speed,
        speed_origin: SpeedOrigin::Platform,
    };

    let mut moves = Vec::with_capacity(raw.moves.len());
    for (index, mov) in raw.moves.into_iter().enumerate() {
        require_non_empty(&mov.san, "moves[].san")?;
        require_non_empty(&mov.uci, "moves[].uci")?;
        require_non_empty(&mov.fen, "moves[].fen")?;
        let ply = u16::try_from(index + 1)
            .map_err(|_| CoreError::Invalid("game export has too many moves".into()))?;
        moves.push(MoveRecord {
            ply,
            san: mov.san,
            uci: mov.uci,
            fen_after: mov.fen,
            clock_ms: match mov.clk_ms {
                Some(ms) => Some(non_negative_ms(ms, "moves[].clkMs")? as u64),
                None => None,
            },
            think_ms: None,
        });
    }

    let first = if raw.initial_fen.split_whitespace().nth(1) == Some("b") {
        Color::Black
    } else {
        Color::White
    };
    let clocks: Vec<Option<u64>> = moves.iter().map(|record| record.clock_ms).collect();
    for (record, think) in moves
        .iter_mut()
        .zip(think_times(&clocks, first, &time_control))
    {
        record.think_ms = think;
    }

    let external_id = raw
        .id
        .strip_prefix("chesscom:")
        .map(|id| {
            id.strip_prefix("daily-")
                .or_else(|| id.strip_prefix("live-"))
                .unwrap_or(id)
        })
        .or_else(|| raw.id.strip_prefix("lichess:"))
        .map(|id| id.to_string());
    let url = external_id.as_deref().and_then(|external| match platform {
        Platform::ChessCom => Some(match raw.time_control.family {
            SkFamily::Daily => format!("https://www.chess.com/game/daily/{external}"),
            _ => format!("https://www.chess.com/game/live/{external}"),
        }),
        Platform::Lichess => Some(format!("https://lichess.org/{external}")),
        _ => None,
    });

    let mut game = Game {
        id: GameId(raw.id),
        alternate_ids: Vec::new(),
        source,
        platform,
        external_id,
        url,
        white: Player {
            name: raw.white,
            rating: None,
            title: None,
        },
        black: Player {
            name: raw.black,
            rating: None,
            title: None,
        },
        user_color,
        result: GameResult::from_pgn(&raw.result),
        termination: raw.termination,
        time_control,
        rated: Some(raw.rated),
        started_at: if raw.rated_at > 0.0 {
            Some(non_negative_ms(raw.rated_at, "ratedAt")?)
        } else {
            None
        },
        initial_fen: raw.initial_fen,
        moves,
        opening: raw.opening.map(|opening| {
            Opening::new(
                opening.eco,
                opening.name,
                opening
                    .ply
                    .map(|ply| ply.clamp(0.0, f64::from(u16::MAX)) as u16),
            )
        }),
        origin: None,
        pgn,
        tags: Vec::new(),
        favourite: false,
        imported_at: non_negative_ms(raw.imported_at, "importedAt")?,
        updated_at: non_negative_ms(raw.updated_at, "updatedAt")?,
    };
    game.alternate_ids = content_ids_for_game(&game)
        .into_iter()
        .filter(|id| id != game.id.as_str())
        .collect();
    Ok(game)
}

fn write_game(game: &Game) -> SkGameOut<'_> {
    SkGameOut {
        id: game.id.0.as_str(),
        source: match game.platform {
            Platform::ChessCom => "chesscom",
            Platform::Lichess => "lichess",
            Platform::Otb | Platform::Unknown | Platform::Practice => "pgn",
        },
        pgn: game.pgn.as_str(),
        white: game.white.name.as_str(),
        black: game.black.name.as_str(),
        user_color: game.user_color.map(|color| match color {
            Color::White => "w",
            Color::Black => "b",
        }),
        time_control: SkTimeOut {
            initial: ms_to_seconds(game.time_control.initial_ms),
            increment: ms_to_seconds(game.time_control.increment_ms),
            family: family_of(game),
        },
        rated: game.rated.unwrap_or(false),
        result: game.result.as_pgn(),
        termination: game.termination.as_deref(),
        rated_at: game.started_at.unwrap_or(0),
        initial_fen: game.initial_fen.as_str(),
        moves: game
            .moves
            .iter()
            .map(|mov| SkMoveOut {
                san: mov.san.as_str(),
                uci: mov.uci.as_str(),
                fen: mov.fen_after.as_str(),
                clk_ms: mov.clock_ms,
            })
            .collect(),
        opening: game.opening.as_ref().map(|opening| SkOpeningOut {
            eco: opening.eco.as_deref(),
            name: opening.name.as_str(),
            ply: opening.book_plies.unwrap_or(0),
        }),
        imported_at: game.imported_at,
        updated_at: game.updated_at,
    }
}

/// Family OpenSkak will read back. The stored speed wins; a control without a speed is
/// classified with Lichess's thresholds so the envelope stays valid.
fn family_of(game: &Game) -> &'static str {
    match game.time_control.speed {
        Some(Speed::UltraBullet | Speed::Bullet) => "bullet",
        Some(Speed::Blitz) => "blitz",
        Some(Speed::Rapid) => "rapid",
        Some(Speed::Classical) => "classical",
        Some(Speed::Daily | Speed::Correspondence) => "daily",
        None => {
            if game.time_control.daily_seconds_per_move.is_some() {
                return "daily";
            }
            let estimate = game
                .time_control
                .initial_ms
                .saturating_add(game.time_control.increment_ms.saturating_mul(40));
            if estimate < 180_000 {
                "bullet"
            } else if estimate < 480_000 {
                "blitz"
            } else if estimate < 1_500_000 {
                "rapid"
            } else {
                "classical"
            }
        }
    }
}

fn raw_time_control(initial_ms: u64, increment_ms: u64) -> String {
    if initial_ms == 0 && increment_ms == 0 {
        "-".to_string()
    } else {
        format!("{}+{}", initial_ms / 1000, increment_ms / 1000)
    }
}

fn ms_to_seconds(ms: u64) -> u64 {
    // Saturating: a PGN control such as `18446744073709552+0` parses to `u64::MAX` ms.
    ms.saturating_add(500) / 1000
}

fn seconds_to_ms(seconds: f64, field: &str) -> Result<u64> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(CoreError::Invalid(format!(
            "game export field \"{field}\" is missing or invalid"
        )));
    }
    Ok((seconds * 1000.0).round() as u64)
}

fn non_negative_ms(value: f64, field: &str) -> Result<i64> {
    if !value.is_finite() || value < 0.0 || value > 9.007_199_254_740_992e15 {
        return Err(CoreError::Invalid(format!(
            "game export field \"{field}\" is missing or invalid"
        )));
    }
    Ok(value as i64)
}

fn require_non_empty(value: &str, field: &str) -> Result<()> {
    if value.is_empty() {
        return Err(CoreError::Invalid(format!(
            "game export field \"{field}\" is missing or invalid"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("fixture {}: {error}", path.display()))
    }

    #[test]
    fn rejects_foreign_or_malformed_payloads() {
        let error = parse_envelope("{}", false).expect_err("empty object");
        assert!(error.to_string().contains("missing the game payload"));

        let error = parse_envelope("[]", false).expect_err("array payload");
        assert!(error.to_string().contains("not a JSON object"));

        let error = parse_envelope(r#"{"format":"openskak.game.v2","game":{}}"#, false)
            .expect_err("unknown format");
        assert!(error.to_string().contains("unsupported game export format"));

        let error = parse_envelope("{not json", false).expect_err("broken json");
        assert!(matches!(error, CoreError::Json(_)));
    }

    #[test]
    fn reports_errors_per_game_in_a_collection() {
        let json = r#"{
          "format": "openskak.games.v1",
          "exportedAt": 1,
          "games": [
            {
              "id": "chesscom:1", "source": "chesscom", "pgn": "", "white": "Alice",
              "black": "Bob", "userColor": "w",
              "timeControl": {"initial": 180, "increment": 2, "family": "blitz"},
              "rated": true, "result": "1-0", "ratedAt": 0,
              "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
              "moves": [], "importedAt": 1, "updatedAt": 1
            },
            {
              "id": "chesscom:2", "source": "chesscom", "white": "Alice",
              "black": "Bob", "userColor": "w",
              "timeControl": {"initial": 180, "increment": 2, "family": "blitz"},
              "rated": true, "result": "1-0", "ratedAt": 0,
              "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
              "moves": [], "importedAt": 1, "updatedAt": 1
            },
            {
              "id": "chesscom:3", "source": "chesscom", "white": "Alice",
              "black": "Bob", "userColor": "x",
              "timeControl": {"initial": 180, "increment": 2, "family": "blitz"},
              "rated": true, "result": "1-0", "ratedAt": 0,
              "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
              "moves": [], "importedAt": 1, "updatedAt": 1
            }
          ]
        }"#;
        let parsed = parse_envelope(json, true).expect("envelope parses");
        assert_eq!(parsed.len(), 3);
        assert!(parsed[0].is_ok());
        assert!(
            parsed[1].is_err(),
            "pgn is required even when it may be empty"
        );
        assert!(parsed[2].is_err(), "invalid userColor is rejected");
        assert_eq!(parsed[0].as_ref().unwrap().source, Source::OpenSkak);
    }

    #[test]
    fn parses_the_openskak_single_game_fixture() {
        let games = parse_envelope(&fixture("openskak.game.v1.json"), false).expect("envelope");
        assert_eq!(games.len(), 1);
        let game = games[0].as_ref().expect("valid game");
        assert_eq!(game.id.as_str(), "chesscom:123456789");
        assert_eq!(game.source, Source::ChessCom);
        assert_eq!(game.platform, Platform::ChessCom);
        assert_eq!(game.external_id.as_deref(), Some("123456789"));
        assert_eq!(
            game.url.as_deref(),
            Some("https://www.chess.com/game/live/123456789")
        );
        assert_eq!(game.white.name, "Alice");
        assert_eq!(game.black.name, "Bob");
        assert_eq!(game.user_color, Some(Color::White));
        assert_eq!(game.result, GameResult::WhiteWins);
        assert_eq!(game.termination.as_deref(), Some("Alice won by checkmate"));
        assert_eq!(game.time_control.initial_ms, 180_000);
        assert_eq!(game.time_control.increment_ms, 2_000);
        assert_eq!(game.time_control.speed, Some(Speed::Blitz));
        assert_eq!(game.time_control.raw, "180+2");
        assert_eq!(game.started_at, Some(1_714_521_600_000));
        assert_eq!(game.rated, Some(true));
        assert_eq!(game.moves.len(), 4);
        assert_eq!(game.moves[0].ply, 1);
        assert_eq!(game.moves[0].clock_ms, Some(179_600));
        assert_eq!(game.moves[2].clock_ms, None);
        // 180 s + 2 s increment, 179.6 s left.
        assert_eq!(game.moves[0].think_ms, Some(2_400));
        assert_eq!(game.moves[2].think_ms, None);
        let opening = game.opening.as_ref().expect("opening");
        assert_eq!(opening.eco.as_deref(), Some("C20"));
        assert_eq!(opening.book_plies, Some(4));
        assert!(game.alternate_ids.iter().all(|id| id.starts_with("pgn:")));
        assert!(!game.alternate_ids.is_empty());
    }

    #[test]
    fn re_exports_the_fixture_byte_for_byte() {
        let source = fixture("openskak.game.v1.json");
        let games = parse_envelope(&source, false).expect("envelope");
        let game = games[0].as_ref().expect("valid game").clone();
        let exported = export_collection(&[game], 1_714_521_900_000).expect("export");

        let single: Value = serde_json::from_str(&exported).expect("json");
        let original: Value = serde_json::from_str(&source).expect("json");
        assert_eq!(single["format"], COLLECTION_FORMAT);
        assert_eq!(single["exportedAt"], 1_714_521_900_000i64);
        assert_eq!(single["games"][0], original["game"]);
    }

    #[test]
    fn exporting_an_absurd_time_control_does_not_overflow() {
        let source = fixture("openskak.game.v1.json");
        let mut game = parse_envelope(&source, false).expect("envelope")[0]
            .as_ref()
            .expect("valid game")
            .clone();
        game.time_control.initial_ms = u64::MAX;
        game.time_control.increment_ms = u64::MAX;
        let exported = export_collection(std::slice::from_ref(&game), 0).expect("export");
        let value: Value = serde_json::from_str(&exported).expect("json");
        assert_eq!(value["games"][0]["timeControl"]["initial"], u64::MAX / 1000);

        game.time_control.speed = None;
        let exported = export_collection(&[game], 0).expect("export without a speed");
        let value: Value = serde_json::from_str(&exported).expect("json");
        assert_eq!(value["games"][0]["timeControl"]["family"], "classical");
    }

    #[test]
    fn collection_fixture_round_trips_for_both_games() {
        let source = fixture("openskak.games.v1.json");
        let games = parse_envelope(&source, false).expect("envelope");
        assert_eq!(games.len(), 2);
        let games: Vec<Game> = games
            .into_iter()
            .collect::<Result<_>>()
            .expect("valid games");

        let unicode = games
            .iter()
            .find(|game| game.id.as_str() == "lichess:abcd1234")
            .expect("unicode game");
        assert_eq!(unicode.platform, Platform::Lichess);
        assert_eq!(unicode.white.name, "Ünïcode Nàme");
        assert_eq!(unicode.black.name, "日本語プレイヤー");
        assert_eq!(unicode.user_color, None);
        assert_eq!(unicode.time_control.speed, Some(Speed::Daily));
        assert_eq!(unicode.time_control.daily_seconds_per_move, Some(86_400));
        assert_eq!(unicode.started_at, None);
        assert_eq!(unicode.result, GameResult::Draw);

        let reexported = export_collection(&games, 1_714_521_900_000).expect("export");
        let value: Value = serde_json::from_str(&reexported).expect("json");
        let original: Value = serde_json::from_str(&source).expect("json");
        assert_eq!(value["games"], original["games"]);
    }
}
