//! Turn a played practice session into an ordinary archived game and run the existing grader.

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{
    Backend, Color, DelayKind, EngineProfile, Game, GameAnalysis, GameEvals, GameId, GameOrigin,
    GameResult, GradingContext, MoveClass, MoveRecord, Platform, Player, PositionEval, Source,
    SpeedOrigin, TimeControl,
};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

use crate::PracticeError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PracticeGameInput {
    pub initial_fen: String,
    pub user_color: Color,
    pub result: GameResult,
    pub started_at: i64,
    pub moves: Vec<MoveRecord>,
    /// Set when the practice began from a position in an archived game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<GameOrigin>,
    /// Restored time control when playing a clock-restored conversion challenge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_control: Option<TimeControl>,
    /// Display name for the practice opponent (e.g. "Maia-2 1500").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opponent_name: Option<String>,
    /// Rating for the practice opponent when playing a rated or rating-matched challenge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opponent_rating: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PracticeMistake {
    pub ply: u16,
    pub san: String,
    pub class: MoveClass,
    pub best_uci: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MiniReview {
    pub game_id: String,
    pub accuracy: Option<f64>,
    pub mistakes: Vec<PracticeMistake>,
    pub analysis: GameAnalysis,
}

pub(crate) fn start_position(initial_fen: &str) -> Result<Chess, PracticeError> {
    let initial = if initial_fen.trim().is_empty() {
        openply_core::START_FEN
    } else {
        initial_fen
    };
    let fen = Fen::from_ascii(initial.as_bytes())
        .map_err(|error| PracticeError::Invalid(format!("invalid practice FEN: {error}")))?;
    Chess::from_setup(fen.into_setup(), CastlingMode::Standard)
        .map_err(|error| PracticeError::Invalid(format!("illegal practice position: {error}")))
}

fn walk(game: &Game) -> Result<(Chess, Vec<String>), PracticeError> {
    let mut position = start_position(&game.initial_fen)?;
    let mut fens = vec![Fen::from_position(&position, EnPassantMode::Legal).to_string()];
    for (index, record) in game.moves.iter().enumerate() {
        let uci = UciMove::from_ascii(record.uci.as_bytes()).map_err(|_| {
            PracticeError::Invalid(format!("invalid UCI at ply {}: {}", index + 1, record.uci))
        })?;
        let played = uci.to_move(&position).map_err(|_| {
            PracticeError::Invalid(format!("illegal move at ply {}: {}", index + 1, record.uci))
        })?;
        position = position.play(played).map_err(|error| {
            PracticeError::Invalid(format!("could not play practice move: {error}"))
        })?;
        fens.push(Fen::from_position(&position, EnPassantMode::Legal).to_string());
    }
    Ok((position, fens))
}

pub fn game_fens(game: &Game) -> Result<Vec<String>, PracticeError> {
    walk(game).map(|(_, fens)| fens)
}

fn pgn(game: &Game) -> String {
    let mut text = format!(
        "[Event \"OpenPly Practice\"]\n[Result \"{}\"]\n[White \"{}\"]\n[Black \"{}\"]\n",
        game.result.as_pgn(),
        game.white.name,
        game.black.name
    );
    if game.initial_fen != openply_core::START_FEN {
        text.push_str(&format!("[SetUp \"1\"]\n[FEN \"{}\"]\n", game.initial_fen));
    }
    text.push('\n');
    let fields: Vec<&str> = game.initial_fen.split_ascii_whitespace().collect();
    let black_first = usize::from(fields.get(1) == Some(&"b"));
    let first_move: usize = fields
        .get(5)
        .and_then(|number| number.parse().ok())
        .filter(|number| *number > 0)
        .unwrap_or(1);
    for (index, record) in game.moves.iter().enumerate() {
        let half_moves = index + black_first;
        let number = first_move + half_moves / 2;
        if half_moves % 2 == 0 {
            text.push_str(&format!("{number}. "));
        } else if index == 0 {
            text.push_str(&format!("{number}... "));
        }
        text.push_str(&record.san);
        text.push(' ');
    }
    text.push_str(game.result.as_pgn());
    text.push('\n');
    text
}

pub fn build_practice_game(input: &PracticeGameInput, now: i64) -> Result<Game, PracticeError> {
    let initial_fen = if input.initial_fen.trim().is_empty() {
        openply_core::START_FEN.to_string()
    } else {
        input.initial_fen.clone()
    };
    let hash = input.moves.iter().fold(
        initial_fen
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            }),
        |hash, record| {
            record.uci.bytes().fold(hash, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        },
    );
    let user = Player {
        name: "You".to_string(),
        rating: None,
        title: None,
    };
    let engine = Player {
        name: input
            .opponent_name
            .clone()
            .unwrap_or_else(|| "OpenPly Engine".to_string()),
        rating: input.opponent_rating,
        title: None,
    };
    let time_control = input.time_control.clone().unwrap_or(TimeControl {
        raw: "-".to_string(),
        initial_ms: 0,
        increment_ms: 0,
        delay_ms: 0,
        delay_kind: DelayKind::None,
        periods: Vec::new(),
        daily_seconds_per_move: None,
        speed: None,
        speed_origin: SpeedOrigin::Derived,
    });
    let mut game = Game {
        id: GameId(format!("practice:{}:{hash:016x}", input.started_at.max(0))),
        alternate_ids: Vec::new(),
        source: Source::Pgn,
        platform: Platform::Practice,
        external_id: None,
        url: None,
        white: if input.user_color == Color::White {
            user.clone()
        } else {
            engine.clone()
        },
        black: if input.user_color == Color::Black {
            user
        } else {
            engine
        },
        user_color: Some(input.user_color),
        result: input.result,
        termination: Some("Practice session".to_string()),
        time_control,
        rated: Some(false),
        started_at: Some(input.started_at),
        initial_fen,
        moves: input.moves.clone(),
        opening: None,
        origin: input.origin.clone(),
        pgn: String::new(),
        tags: vec!["practice".to_string()],
        favourite: false,
        imported_at: now,
        updated_at: now,
    };

    // Rebuild SAN and FENs from UCI so a caller cannot persist an impossible practice history.
    let mut position = start_position(&game.initial_fen)?;
    for (index, record) in game.moves.iter_mut().enumerate() {
        let uci = UciMove::from_ascii(record.uci.as_bytes()).map_err(|_| {
            PracticeError::Invalid(format!("invalid UCI at ply {}: {}", index + 1, record.uci))
        })?;
        let played = uci.to_move(&position).map_err(|_| {
            PracticeError::Invalid(format!("illegal move at ply {}: {}", index + 1, record.uci))
        })?;
        record.ply = u16::try_from(index + 1).unwrap_or(u16::MAX);
        record.san = SanPlus::from_move(position.clone(), played).to_string();
        position = position.play(played).map_err(|error| {
            PracticeError::Invalid(format!("could not play practice move: {error}"))
        })?;
        record.fen_after = Fen::from_position(&position, EnPassantMode::Legal).to_string();
    }
    if game.result == GameResult::Unknown {
        game.result = if position.is_checkmate() {
            match position.turn() {
                shakmaty::Color::White => GameResult::BlackWins,
                shakmaty::Color::Black => GameResult::WhiteWins,
            }
        } else if position.is_game_over() {
            GameResult::Draw
        } else {
            GameResult::Unknown
        };
    }
    game.pgn = pgn(&game);
    Ok(game)
}

pub fn practice_profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish-practice".to_string(),
        version: "shared".to_string(),
        weights_hash: "shared-engine".to_string(),
        backend: Backend::Desktop,
        threads: 2,
        hash_mb: 512,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 1,
    }
}

pub fn practice_evals(
    game: &Game,
    positions: Vec<PositionEval>,
) -> Result<GameEvals, PracticeError> {
    let expected = game_fens(game)?;
    if positions.len() != expected.len() {
        return Err(PracticeError::Grading(format!(
            "practice review needs {} evaluations, got {}",
            expected.len(),
            positions.len()
        )));
    }
    for (index, (evaluation, fen)) in positions.iter().zip(expected.iter()).enumerate() {
        let actual_key = evaluation
            .fen
            .split_whitespace()
            .take(4)
            .collect::<Vec<_>>()
            .join(" ");
        let expected_key = fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        if actual_key != expected_key {
            return Err(PracticeError::Grading(format!(
                "evaluation {} belongs to a different position",
                index + 1
            )));
        }
    }
    Ok(GameEvals {
        game_id: game.id.clone(),
        profile: practice_profile(),
        positions,
    })
}

pub fn grade_practice(
    game: &Game,
    evals: &GameEvals,
    now: i64,
) -> Result<GameAnalysis, PracticeError> {
    grade_game(
        game,
        evals,
        &GradingContext {
            white_rating: None,
            black_rating: None,
            rules_version: RULES_VERSION.to_string(),
        },
        &GradeOptions::default(),
        now,
    )
    .map_err(|error| PracticeError::Grading(error.to_string()))
}

pub fn mini_review(game: &Game, analysis: &GameAnalysis) -> MiniReview {
    let side = match game.user_color.unwrap_or(Color::White) {
        Color::White => &analysis.accuracy.white,
        Color::Black => &analysis.accuracy.black,
    };
    let mistakes = analysis
        .plies
        .iter()
        .filter(|ply| Some(ply.color) == game.user_color)
        .filter(|ply| {
            matches!(
                ply.class,
                MoveClass::Inaccuracy | MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
            )
        })
        .map(|ply| PracticeMistake {
            ply: ply.ply,
            san: ply.san.clone(),
            class: ply.class,
            best_uci: ply.best_uci.clone(),
        })
        .collect();
    MiniReview {
        game_id: game.id.as_str().to_string(),
        accuracy: side.overall,
        mistakes,
        analysis: analysis.clone(),
    }
}
