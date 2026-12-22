//! Analysis data types: raw engine output ([`PositionEval`]) and graded results
//! ([`GameAnalysis`]). Computation lives in `openply-analysis`; storage in [`crate::archive`].

use serde::{Deserialize, Serialize};

use crate::{Backend, Color, EngineProfile, GameId, MoveClass};

/// Engine score from the point of view of the SIDE TO MOVE in the analysed position (UCI native).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum Score {
    /// Centipawns.
    Cp(i32),
    /// Moves to mate; positive = side to move mates, negative = side to move is mated.
    Mate(i32),
}

impl Score {
    /// The same score from the other side's point of view. Saturates, so `i32::MIN` (which only
    /// untrusted input such as an imported `[%eval #-2147483648]` can produce) cannot overflow.
    pub fn negate(self) -> Score {
        match self {
            Score::Cp(cp) => Score::Cp(cp.saturating_neg()),
            Score::Mate(m) => Score::Mate(m.saturating_neg()),
        }
    }
}

/// One principal variation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// First move of the line in UCI.
    pub uci: String,
    pub score: Score,
    /// The full PV in UCI, starting with `uci`.
    pub pv: Vec<String>,
    pub depth: u16,
    pub nodes: Option<u64>,
}

/// Engine evaluation of one position (multi-PV, best line first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionEval {
    pub fen: String,
    pub depth: u16,
    pub lines: Vec<Line>,
    /// Evaluation producer. `None` is a legacy or ordinary local-engine result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Backend>,
}

impl PositionEval {
    pub fn best(&self) -> Option<&Line> {
        self.lines.first()
    }
}

/// Raw engine output for a whole game: `positions[0]` is the start position, `positions[i]` the
/// position after ply `i`. Length = moves + 1. Terminal positions may have empty `lines`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameEvals {
    pub game_id: GameId,
    pub profile: EngineProfile,
    pub positions: Vec<PositionEval>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pressure {
    Comfortable,
    Moderate,
    Low,
    Scramble,
    Forced,
}

/// Why a blunder happened (spec section 4, R2 rec 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlunderCause {
    /// A piece could be taken for nothing.
    HungPiece,
    /// Kept for stored analyses; the grader names the tactic instead.
    OneMoveTactic,
    /// The best reply forces mate.
    Mate,
    /// An endgame slip that costs a pawn rather than a piece.
    EndgameTechnique,
    /// A defended piece was lost, or a capture made, in an exchange that does not add up.
    MiscountedExchange,
    /// One enemy piece attacks two targets at once.
    AllowedFork,
    /// A piece is lost because it is pinned, or because it stood behind a more valuable one.
    PinOrSkewer,
    /// A piece moves away and uncovers the attack of the piece behind it.
    DiscoveredAttack,
    /// An attacked piece has no safe square.
    TrappedPiece,
    /// The piece guarding another one is taken first.
    RemovedDefender,
    /// Material goes within a few moves, by a sequence with no simpler name.
    Combination,
    /// A pawn is lost before the endgame.
    LostPawn,
    /// An enemy pawn promotes.
    AllowedPromotion,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Opening,
    Middlegame,
    Endgame,
}

/// Graded result for one ply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlyAnalysis {
    /// 1-based ply.
    pub ply: u16,
    pub color: Color,
    pub san: String,
    pub uci: String,
    pub phase: Phase,
    /// Score of the position before the move, mover's point of view.
    pub score_before: Score,
    /// Score after the move, mover's point of view.
    pub score_after: Score,
    /// Expected points (0..1) for the mover before / after, and the loss (>= 0).
    pub ep_before: f64,
    pub ep_after: f64,
    pub ep_loss: f64,
    pub class: MoveClass,
    /// The loss-band class a special rule (Brilliant, Great, Miss, Book, Forced) replaced.
    pub overridden_band: Option<MoveClass>,
    /// Optional layer: the move where the game turned (spec 3.2).
    pub turning_point: bool,
    /// Best move in the position before, UCI, and its PV.
    pub best_uci: Option<String>,
    pub best_pv: Vec<String>,
    /// EP the mover would have had after the best move ("your score would have been ...").
    pub ep_if_best: Option<f64>,
    pub think_ms: Option<u64>,
    pub pressure: Option<Pressure>,
    /// Motif tags detected around the move (fork, pin, hanging piece, back-rank ...).
    pub motifs: Vec<String>,
    pub blunder_cause: Option<BlunderCause>,
    /// Net material offered in pawn units if the opponent accepts. The offer
    /// alone does not determine the grade.
    #[serde(default)]
    pub sacrificed_material: u32,
    /// A Brilliant first choice the mover did not play. Older reviews may
    /// also carry a Great alternative.
    #[serde(default)]
    pub best_class: Option<MoveClass>,
    /// Lichess per-move accuracy (0..100) for this move.
    pub move_accuracy: f64,
    /// Set when the move's loss sits within the boundary margin of a loss-band cutoff, so a small
    /// change in depth could flip its grade. The analysis queue re-checks such moves deeper with a
    /// cleared hash; the review marks them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<GradeBoundary>,
}

/// A loss-band cutoff a move's expected-points loss lies close to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GradeBoundary {
    /// The loss the band was read from (expected points, 0..1).
    pub loss: f64,
    /// The cutoff (expected points, 0..1) between `below` and `above`.
    pub cutoff: f64,
    /// The class a loss at or under the cutoff gets.
    pub below: MoveClass,
    /// The class a loss over the cutoff gets.
    pub above: MoveClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccuracyMethod {
    /// Lichess's published formula (default).
    Lichess,
    /// Expected-points approximation of chess.com's CAPS (unpublished; documented approximation).
    ChessComStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SideAccuracy {
    pub overall: Option<f64>,
    pub opening: Option<f64>,
    pub middlegame: Option<f64>,
    pub endgame: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AccuracyReport {
    pub method: AccuracyMethod,
    pub white: SideAccuracy,
    pub black: SideAccuracy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameRatings {
    /// Estimated performance rating per side for this game, clearly labelled as an estimate.
    pub white: Option<u16>,
    pub black: Option<u16>,
    /// Identifier of the documented estimation method, e.g. "acpl-exp-anchored-v1".
    pub method: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisStatus {
    /// A fast pass is stored; deeper passes may follow.
    Partial,
    Complete,
}

/// Grading context, stored with the analysis so a review is reproducible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradingContext {
    pub white_rating: Option<u16>,
    pub black_rating: Option<u16>,
    /// Version of the grading rules (bumped whenever thresholds or rules change).
    pub rules_version: String,
}

/// Complete graded analysis of a game, as stored and as sent to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameAnalysis {
    pub game_id: GameId,
    pub profile: EngineProfile,
    pub grading: GradingContext,
    pub status: AnalysisStatus,
    /// Lowest search depth across positions (the guaranteed depth).
    pub depth: u16,
    pub plies: Vec<PlyAnalysis>,
    pub accuracy: AccuracyReport,
    /// The other accuracy method, so the UI can switch without recomputing.
    pub alt_accuracy: AccuracyReport,
    pub ratings: GameRatings,
    /// Plies (1-based) where each phase starts: [middlegame_start, endgame_start].
    pub phase_starts: [Option<u16>; 2],
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::Score;

    #[test]
    fn negating_the_extreme_scores_saturates_instead_of_overflowing() {
        assert_eq!(Score::Mate(i32::MIN).negate(), Score::Mate(i32::MAX));
        assert_eq!(Score::Cp(i32::MIN).negate(), Score::Cp(i32::MAX));
        assert_eq!(Score::Mate(-3).negate(), Score::Mate(3));
        assert_eq!(Score::Cp(25).negate(), Score::Cp(-25));
    }
}
