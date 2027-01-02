//! Clock-restored conversion challenges mined from the player's own thrown winning positions.
//!
//! Matches the `conversionMoments` definition (`ep_before >= 0.75` and `ep_after < 0.50`) and
//! filters to clear winning positions of at least `+3.0` pawns (`300 cp` or forced mate) thrown
//! away, restoring the exact remaining clocks and Fischer increment from the game's PGN data.

use openply_core::{Color, Game, GameAnalysis, GameOrigin, GameResult, Score};
use serde::{Deserialize, Serialize};

use crate::PracticeError;
use crate::session::game_fens;

/// Expected-points threshold for a winning position (matches `WINNING_EP` in `logic/personal.ts`).
pub const WINNING_EP: f64 = 0.75;
/// Expected-points threshold below which a winning position counts as thrown away.
pub const THROWN_EP: f64 = 0.50;
/// Minimum centipawn advantage (`+3.00`) required for a missed-win conversion challenge.
pub const MIN_CONVERSION_CP: i32 = 300;

/// One clock-restored conversion challenge extracted from an archived game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionChallenge {
    pub id: String,
    pub game_id: String,
    /// 1-based ply of the fatal move in the source game. Practice starts immediately BEFORE this
    /// ply (`ply - 1` plies played).
    pub ply: u16,
    /// FEN immediately before `ply` — the winning position to convert.
    pub fen: String,
    /// Side to play and convert the advantage.
    pub user_color: Color,
    /// The move that threw away the win in the original game.
    pub played_san: String,
    /// Engine's best move in the winning position, when known.
    pub best_uci: Option<String>,
    /// Formatted White-POV evaluation before the mistake (e.g. `"+4.2"`, `"M3"`).
    pub eval_before: String,
    /// Formatted White-POV evaluation after the mistake.
    pub eval_after: String,
    /// Mover-POV centipawns before the mistake (or `100_000` for forced mate).
    pub cp_before: i32,
    /// Exact remaining clock (ms) for White right before `ply`, if clock data exists.
    pub white_clock_ms: Option<u64>,
    /// Exact remaining clock (ms) for Black right before `ply`, if clock data exists.
    pub black_clock_ms: Option<u64>,
    /// Exact Fischer increment (ms) from the source game's time control.
    pub increment_ms: u64,
    /// Original PGN time-control header (e.g. `"180+2"`).
    pub time_control_raw: String,
    /// Rating of the opponent in the source game, for rating-matched Maia/Stockfish play.
    pub opponent_rating: Option<u16>,
    /// Source game title (`"White vs Black"`).
    pub label: String,
    /// Compact opponent name when owner side is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_label: Option<String>,
    /// Source game start timestamp (Unix ms), when known.
    pub started_at: Option<i64>,
    /// Whether the thrower still recovered to win the original game.
    pub recovered: bool,
    /// Origin link back to the source game at `ply - 1`.
    pub origin: GameOrigin,
}

fn is_plus_three_or_better(score: Score) -> Option<i32> {
    match score {
        Score::Cp(cp) if cp >= MIN_CONVERSION_CP => Some(cp),
        Score::Mate(mate) if mate > 0 => Some(100_000),
        _ => None,
    }
}

fn to_white_pov(score: Score, mover: Color) -> Score {
    match mover {
        Color::White => score,
        Color::Black => match score {
            Score::Cp(cp) => Score::Cp(-cp),
            Score::Mate(m) => Score::Mate(-m),
        },
    }
}

fn format_score(score: Score) -> String {
    match score {
        Score::Mate(m) if m > 0 => format!("M{m}"),
        Score::Mate(m) => format!("-M{}", m.unsigned_abs()),
        Score::Cp(cp) => {
            let pawns = f64::from(cp) / 100.0;
            if cp >= 0 {
                format!("+{pawns:.1}")
            } else {
                format!("{pawns:.1}")
            }
        }
    }
}

/// Exact remaining clocks (ms) for both sides after `after_ply` plies (`0` = start of game).
pub fn clocks_at_ply(game: &Game, after_ply: u16) -> (Option<u64>, Option<u64>) {
    if game.time_control.is_correspondence() {
        return (None, None);
    }
    let init = (game.time_control.initial_ms > 0).then_some(game.time_control.initial_ms);
    let mut white = init;
    let mut black = init;
    for mv in &game.moves {
        if mv.ply > after_ply {
            break;
        }
        let Some(clock_ms) = mv.clock_ms else {
            continue;
        };
        match game.mover_of(mv.ply) {
            Color::White => white = Some(clock_ms),
            Color::Black => black = Some(clock_ms),
        }
    }
    (white, black)
}

fn winner(result: GameResult) -> Option<Color> {
    match result {
        GameResult::WhiteWins => Some(Color::White),
        GameResult::BlackWins => Some(Color::Black),
        _ => None,
    }
}

/// Extract every missed win (`+3.0` or higher thrown away) from one analysed game.
///
/// When `owner_only` is `true`, only moves played by `game.user_color` are returned (and games
/// without a known owner return an empty list).
pub fn extract_conversion_challenges(
    game: &Game,
    analysis: &GameAnalysis,
    owner_only: bool,
) -> Result<Vec<ConversionChallenge>, PracticeError> {
    if owner_only && game.user_color.is_none() {
        return Ok(Vec::new());
    }
    let candidates: Vec<(&openply_core::PlyAnalysis, i32)> = analysis
        .plies
        .iter()
        .filter_map(|ply| {
            if owner_only && game.user_color != Some(ply.color) {
                return None;
            }
            if ply.ep_before < WINNING_EP || ply.ep_after >= THROWN_EP {
                return None;
            }
            Some((ply, is_plus_three_or_better(ply.score_before)?))
        })
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let fens = game_fens(game)?;
    let won = winner(game.result);
    let label = format!("{} vs {}", game.white.name, game.black.name);
    let short_label = match game.user_color {
        Some(Color::White) => Some(game.black.name.clone()),
        Some(Color::Black) => Some(game.white.name.clone()),
        None => None,
    };

    let mut out = Vec::with_capacity(candidates.len());
    for (ply, cp_before) in candidates {
        let before_index = usize::from(ply.ply.saturating_sub(1));
        let Some(fen) = fens.get(before_index) else {
            continue;
        };
        let (white_clock_ms, black_clock_ms) = clocks_at_ply(game, ply.ply.saturating_sub(1));
        let opponent_rating = match ply.color {
            Color::White => game.black.rating.or(game.white.rating),
            Color::Black => game.white.rating.or(game.black.rating),
        };
        out.push(ConversionChallenge {
            id: format!("{}:{}", game.id.as_str(), ply.ply),
            game_id: game.id.as_str().to_string(),
            ply: ply.ply,
            fen: fen.clone(),
            user_color: ply.color,
            played_san: ply.san.clone(),
            best_uci: ply.best_uci.clone(),
            eval_before: format_score(to_white_pov(ply.score_before, ply.color)),
            eval_after: format_score(to_white_pov(ply.score_after, ply.color)),
            cp_before,
            white_clock_ms,
            black_clock_ms,
            increment_ms: game.time_control.increment_ms,
            time_control_raw: game.time_control.raw.clone(),
            opponent_rating,
            label: label.clone(),
            short_label: short_label.clone(),
            started_at: game.started_at,
            recovered: won == Some(ply.color),
            origin: GameOrigin {
                game_id: game.id.clone(),
                ply: ply.ply.saturating_sub(1),
                label: label.clone(),
                short_label: short_label.clone(),
            },
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::practice_profile;
    use openply_core::{
        AccuracyMethod, AccuracyReport, AnalysisStatus, DelayKind, GameRatings, GradingContext,
        MoveClass, Phase, PlyAnalysis, SideAccuracy, Speed, SpeedOrigin, TimeControl,
    };

    fn empty_side() -> SideAccuracy {
        SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        }
    }

    fn sample_game_with_clocks() -> Game {
        let mut game = openply_import::pgn::parse_pgn(
            "[Event \"Rated Blitz\"]\n[White \"Hero\"]\n[Black \"Villain\"]\n[WhiteElo \"1650\"]\n[BlackElo \"1620\"]\n[TimeControl \"180+2\"]\n[Result \"1/2-1/2\"]\n\n1. e4 { [%clk 0:02:58] } 1... e5 { [%clk 0:02:55] } 2. Nf3 { [%clk 0:00:42] } 2... Nc6 { [%clk 0:01:15] } 3. Bc4 { [%clk 0:00:39] } 1/2-1/2",
            None,
            1_700_000_000_000,
        )
        .remove(0)
        .unwrap();
        game.user_color = Some(Color::White);
        game.time_control = TimeControl {
            raw: "180+2".into(),
            initial_ms: 180_000,
            increment_ms: 2_000,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: Some(Speed::Blitz),
            speed_origin: SpeedOrigin::Derived,
        };
        // Explicit deterministic clock values on plies 1..=5.
        let clocks = [178_000, 175_000, 42_000, 75_000, 39_000];
        for (mv, clk) in game.moves.iter_mut().zip(clocks) {
            mv.clock_ms = Some(clk);
        }
        game
    }

    fn ply_analysis(
        ply: u16,
        color: Color,
        san: &str,
        uci: &str,
        score_before: Score,
        score_after: Score,
        expected_points: [f64; 2],
    ) -> PlyAnalysis {
        let [ep_before, ep_after] = expected_points;
        PlyAnalysis {
            ply,
            color,
            san: san.into(),
            uci: uci.into(),
            phase: Phase::Middlegame,
            score_before,
            score_after,
            ep_before,
            ep_after,
            ep_loss: (ep_before - ep_after).max(0.0),
            class: MoveClass::Blunder,
            overridden_band: None,
            turning_point: true,
            best_uci: Some("f1b5".into()),
            best_pv: vec!["f1b5".into()],
            ep_if_best: Some(ep_before),
            think_ms: Some(5_000),
            pressure: None,
            motifs: Vec::new(),
            blunder_cause: None,
            error_cause: None,
            sacrificed_material: 0,
            best_class: None,
            move_accuracy: 20.0,
            boundary: None,
        }
    }

    #[test]
    fn extracts_plus_three_missed_wins_and_restores_exact_pre_ply_clocks() {
        let game = sample_game_with_clocks();
        let accuracy = AccuracyReport {
            method: AccuracyMethod::Lichess,
            white: empty_side(),
            black: empty_side(),
        };
        let analysis = GameAnalysis {
            game_id: game.id.clone(),
            profile: practice_profile(),
            grading: GradingContext {
                white_rating: Some(1650),
                black_rating: Some(1620),
                rules_version: "1".into(),
            },
            status: AnalysisStatus::Complete,
            depth: 12,
            search_ms: None,
            plies: vec![
                // Ply 3: only +2.5 thrown -> excluded (< +3.0).
                ply_analysis(
                    3,
                    Color::White,
                    "Nf3",
                    "g1f3",
                    Score::Cp(250),
                    Score::Cp(0),
                    [0.78, 0.48],
                ),
                // Ply 5: +3.8 thrown away -> included! Pre-ply clocks are after ply 4: White 42_000, Black 75_000.
                ply_analysis(
                    5,
                    Color::White,
                    "Bc4",
                    "f1c4",
                    Score::Cp(380),
                    Score::Cp(-20),
                    [0.88, 0.45],
                ),
            ],
            accuracy,
            alt_accuracy: AccuracyReport {
                method: AccuracyMethod::ChessComStyle,
                ..accuracy
            },
            ratings: GameRatings {
                white: Some(1650),
                black: Some(1620),
                method: "test".into(),
            },
            phase_starts: [None, None],
            created_at: 1_700_000_000_000,
        };

        let challenges = extract_conversion_challenges(&game, &analysis, true).unwrap();
        assert_eq!(challenges.len(), 1);
        let ch = &challenges[0];
        assert_eq!(ch.ply, 5);
        assert_eq!(ch.played_san, "Bc4");
        assert_eq!(ch.eval_before, "+3.8");
        assert_eq!(ch.eval_after, "-0.2");
        assert_eq!(ch.white_clock_ms, Some(42_000));
        assert_eq!(ch.black_clock_ms, Some(75_000));
        assert_eq!(ch.increment_ms, 2_000);
        assert_eq!(ch.opponent_rating, Some(1620));
        assert_eq!(ch.origin.ply, 4);
        assert!(ch.fen.contains(" w "));
    }
}
