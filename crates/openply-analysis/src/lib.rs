//! Deterministic grading (docs/review-spec.md sections 3 and 5). Pure functions over
//! `openply-core` types: no I/O, no engine, no clock. Golden fixtures in `spec/grading/`.
//!
//! FROZEN CONTRACT: the signatures below are what the app, the engine pipeline and the coach
//! call. Internals are free.

pub mod accuracy;
pub mod book;
pub mod clock;
pub mod grade;
pub mod rating;
pub mod winprob;

use openply_core::{AccuracyMethod, Game, GameAnalysis, GameEvals, GradingContext};

/// Version of the grading rules. Bump on any threshold or rule change.
pub const RULES_VERSION: &str = "openply-grading-1";

#[derive(Debug, Clone, PartialEq)]
pub struct GradeOptions {
    /// Which accuracy is the headline (`GameAnalysis::accuracy`); the other goes to `alt_accuracy`.
    pub accuracy_method: AccuracyMethod,
    /// Mark turning points (spec 3.2 optional layer). Computed always; UI decides visibility.
    pub turning_points: bool,
}

impl Default for GradeOptions {
    fn default() -> Self {
        GradeOptions {
            accuracy_method: AccuracyMethod::Lichess,
            turning_points: true,
        }
    }
}

/// Grade a whole game from its raw evals. `evals.positions.len()` must equal `game.moves.len()+1`.
/// Uses the bundled opening book. Pure and deterministic.
pub fn grade_game(
    game: &Game,
    evals: &GameEvals,
    context: &GradingContext,
    options: &GradeOptions,
    now_ms: i64,
) -> Result<GameAnalysis, GradeError> {
    let _ = (game, evals, context, options, now_ms);
    unimplemented!("lane G")
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum GradeError {
    #[error("evals cover {got} positions, game needs {want}")]
    LengthMismatch { got: usize, want: usize },
    #[error("position {ply} has no engine line")]
    MissingLine { ply: usize },
    #[error("illegal move {uci} at ply {ply}")]
    IllegalMove { ply: usize, uci: String },
}
