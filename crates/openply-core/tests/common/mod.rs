//! Builders shared by the integration tests: games, analyses and evals are constructed directly
//! (PGN parsing and time-control parsing belong to other crates) so archive tests pin storage
//! behaviour without depending on other lanes.
#![allow(dead_code)]

use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend, Color, DelayKind, EngineProfile, Game,
    GameAnalysis, GameEvals, GameId, GameRatings, GameResult, GradingContext, MoveRecord, Opening,
    Platform, Player, PositionEval, START_FEN, SideAccuracy, Source, Speed, SpeedOrigin,
    TimeControl,
};

/// 2024-05-01T00:00:00Z.
pub const T0: i64 = 1_714_521_600_000;
pub const DAY: i64 = 86_400_000;

pub fn profile(id: &str) -> EngineProfile {
    EngineProfile {
        id: id.to_string(),
        version: "16.1".into(),
        weights_hash: "abc123".into(),
        backend: Backend::Wasm,
        threads: 1,
        hash_mb: 64,
        skill_limit: None,
        ep_curve_version: "1".into(),
        protocol_version: 1,
    }
}

pub fn moves() -> Vec<MoveRecord> {
    vec![
        MoveRecord {
            ply: 1,
            san: "e4".into(),
            uci: "e2e4".into(),
            fen_after: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".into(),
            clock_ms: Some(179_600),
            think_ms: Some(400),
        },
        MoveRecord {
            ply: 2,
            san: "e5".into(),
            uci: "e7e5".into(),
            fen_after: "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2".into(),
            clock_ms: Some(178_400),
            think_ms: Some(1_600),
        },
        MoveRecord {
            ply: 3,
            san: "Nf3".into(),
            uci: "g1f3".into(),
            fen_after: "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2".into(),
            clock_ms: None,
            think_ms: None,
        },
        MoveRecord {
            ply: 4,
            san: "Nc6".into(),
            uci: "b8c6".into(),
            fen_after: "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3".into(),
            clock_ms: None,
            think_ms: None,
        },
    ]
}

pub fn game(id: &str) -> Game {
    Game {
        id: GameId(id.to_string()),
        alternate_ids: Vec::new(),
        source: Source::ChessCom,
        platform: Platform::ChessCom,
        external_id: id.strip_prefix("chesscom:").map(str::to_string),
        url: Some(format!(
            "https://www.chess.com/game/live/{}",
            id.trim_start_matches("chesscom:")
        )),
        white: Player {
            name: "Alice".into(),
            rating: Some(2000),
            title: None,
        },
        black: Player {
            name: "Bob".into(),
            rating: Some(1900),
            title: None,
        },
        user_color: Some(Color::White),
        result: GameResult::WhiteWins,
        termination: Some("Alice won by checkmate".into()),
        time_control: TimeControl {
            raw: "180+2".into(),
            initial_ms: 180_000,
            increment_ms: 2_000,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: Some(Speed::Blitz),
            speed_origin: SpeedOrigin::Platform,
        },
        rated: Some(true),
        started_at: Some(T0),
        initial_fen: START_FEN.into(),
        moves: moves(),
        opening: Some(Opening::new(
            Some("C20".into()),
            "King's Pawn Game".into(),
            Some(4),
        )),
        origin: None,
        pgn: String::new(),
        tags: Vec::new(),
        favourite: false,
        imported_at: T0,
        updated_at: T0,
    }
}

pub fn analysis(
    game_id: &str,
    status: AnalysisStatus,
    depth: u16,
    white: Option<f64>,
    black: Option<f64>,
) -> GameAnalysis {
    GameAnalysis {
        game_id: GameId(game_id.to_string()),
        profile: profile("stockfish-wasm"),
        grading: GradingContext {
            white_rating: Some(2000),
            black_rating: Some(1900),
            rules_version: "1".into(),
        },
        status,
        depth,
        search_ms: None,
        plies: Vec::new(),
        accuracy: AccuracyReport {
            method: AccuracyMethod::Lichess,
            white: SideAccuracy {
                overall: white,
                opening: None,
                middlegame: None,
                endgame: None,
            },
            black: SideAccuracy {
                overall: black,
                opening: None,
                middlegame: None,
                endgame: None,
            },
        },
        alt_accuracy: AccuracyReport {
            method: AccuracyMethod::ChessComStyle,
            white: SideAccuracy {
                overall: white.map(|value| value - 1.0),
                opening: None,
                middlegame: None,
                endgame: None,
            },
            black: SideAccuracy {
                overall: black.map(|value| value - 1.0),
                opening: None,
                middlegame: None,
                endgame: None,
            },
        },
        ratings: GameRatings {
            white: None,
            black: None,
            method: "acpl-exp-anchored-v1".into(),
        },
        phase_starts: [None, None],
        created_at: T0,
    }
}

pub fn evals(game_id: &str, profile_id: &str, depth: u16) -> GameEvals {
    GameEvals {
        game_id: GameId(game_id.to_string()),
        profile: profile(profile_id),
        positions: vec![PositionEval {
            fen: START_FEN.into(),
            depth,
            lines: Vec::new(),
            source: None,
            search_ms: None,
        }],
    }
}

/// Evals for every position of `game` (start, then after each ply), each with one line, at
/// `depth`: the shape a finished analysis run stores.
pub fn game_evals(game: &Game, profile_id: &str, depth: u16) -> GameEvals {
    let start = if game.initial_fen.trim().is_empty() {
        START_FEN.to_string()
    } else {
        game.initial_fen.clone()
    };
    let fens = std::iter::once(start).chain(game.moves.iter().map(|m| m.fen_after.clone()));
    GameEvals {
        game_id: game.id.clone(),
        profile: profile(profile_id),
        positions: fens
            .map(|fen| PositionEval {
                fen,
                depth,
                lines: vec![openply_core::Line {
                    uci: "e2e4".into(),
                    score: openply_core::Score::Cp(20),
                    pv: vec!["e2e4".into()],
                    depth,
                    nodes: None,
                }],
                source: None,
                search_ms: None,
            })
            .collect(),
    }
}
