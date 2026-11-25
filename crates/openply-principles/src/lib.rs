//! Eight practical chess principles, evaluated move by move from a played game and its stored
//! grading. No engine runs here: the grading already says how much each move cost, and this crate
//! adds the board facts that explain *why* in terms a player can follow.
//!
//! The rules are deliberately conservative (see `docs/principles.md`):
//!
//! * a violation always links one played ply and states position-specific evidence;
//! * outside the opening checks that look at structure, a move is only called a violation when the
//!   grading already marked it an inaccuracy or worse, so a sound defensive, tactical or forced
//!   move is never reported merely because it looks passive;
//! * no opening system (fianchetto, hypermodern, flank) is declared invalid;
//! * the score is OpenPly's own -100..100 rule score, not anyone else's number.
//!
//! [`evaluate`] is deterministic: the same game and analysis give byte-identical output.

mod board;
mod middle;
mod opening;
mod replay;
mod text;

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;

use std::fmt;

use openply_core::{Color, Game, GameAnalysis, MoveClass, Phase};
use serde::{Deserialize, Serialize};

pub use replay::OPENING_WINDOW_PLIES;

/// Bumped whenever a heuristic or the score formula changes.
pub const RULES_VERSION: &str = "openply-principles-1";

/// The eight principles, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipleId {
    Develop,
    Centre,
    Castle,
    Activity,
    KingSafety,
    Trades,
    Rooks,
    Pawns,
}

impl PrincipleId {
    pub const ALL: [PrincipleId; 8] = [
        PrincipleId::Develop,
        PrincipleId::Centre,
        PrincipleId::Castle,
        PrincipleId::Activity,
        PrincipleId::KingSafety,
        PrincipleId::Trades,
        PrincipleId::Rooks,
        PrincipleId::Pawns,
    ];

    /// The wire id (serde snake_case).
    pub fn id(self) -> &'static str {
        match self {
            PrincipleId::Develop => "develop",
            PrincipleId::Centre => "centre",
            PrincipleId::Castle => "castle",
            PrincipleId::Activity => "activity",
            PrincipleId::KingSafety => "king_safety",
            PrincipleId::Trades => "trades",
            PrincipleId::Rooks => "rooks",
            PrincipleId::Pawns => "pawns",
        }
    }

    pub fn from_id(id: &str) -> Option<PrincipleId> {
        PrincipleId::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            PrincipleId::Develop => "Develop pieces",
            PrincipleId::Centre => "Control the centre",
            PrincipleId::Castle => "Castle early",
            PrincipleId::Activity => "Active pieces",
            PrincipleId::KingSafety => "Guard your king",
            PrincipleId::Trades => "Trade wisely",
            PrincipleId::Rooks => "Rooks on open files",
            PrincipleId::Pawns => "Keep pawns together",
        }
    }

    pub fn phase(self) -> Phase {
        match self {
            PrincipleId::Develop | PrincipleId::Centre | PrincipleId::Castle => Phase::Opening,
            _ => Phase::Middlegame,
        }
    }

    /// One sentence the player can follow.
    pub fn rule(self) -> &'static str {
        match self {
            PrincipleId::Develop => {
                "Bring each knight and bishop into play before moving a piece twice or sending the queen out."
            }
            PrincipleId::Centre => {
                "Fight for d4, e4, d5 and e5 with pawns or with pieces that aim at them, not with flank moves."
            }
            PrincipleId::Castle => {
                "Castle once your minor pieces are out, and do not give up castling for nothing."
            }
            PrincipleId::Activity => {
                "Keep knights, bishops and rooks on squares where they have room to move."
            }
            PrincipleId::KingSafety => {
                "Do not strip the pawns in front of your king while enemy pieces aim at it."
            }
            PrincipleId::Trades => {
                "Only trade when the exchange is sound, and avoid trading down when you are behind."
            }
            PrincipleId::Rooks => {
                "Put rooks on files without your own pawns, and keep them off closed files."
            }
            PrincipleId::Pawns => {
                "Do not create isolated or doubled pawns, or split your pawns into more islands, for nothing."
            }
        }
    }
}

impl fmt::Display for PrincipleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipleStatus {
    /// Relevant moves, none of them a violation.
    Kept,
    /// Some violations, outweighed by moves that followed the rule.
    Mixed,
    /// Violations outweigh the moves that followed the rule.
    Broken,
    /// No relevant move in this game.
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The grading called the move an inaccuracy.
    Lesson,
    /// The grading called the move a mistake, miss or blunder.
    Serious,
}

/// One played move that broke a principle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrincipleViolation {
    pub principle: PrincipleId,
    /// 1-based ply of the move in the game.
    pub ply: u16,
    pub color: Color,
    /// The move as played (SAN).
    pub san: String,
    pub severity: Severity,
    pub title: String,
    /// What is on the board: the piece, square, line or structure that makes the rule apply.
    pub explanation: String,
    pub advice: String,
    /// Expected points the grading says the move gave up (>= 0).
    pub ep_loss: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrincipleResult {
    pub id: PrincipleId,
    pub label: String,
    pub phase: Phase,
    pub rule: String,
    pub status: PrincipleStatus,
    /// -100..100, `None` when the rule is not applicable in this game.
    pub score: Option<i32>,
    /// Moves that were checked against the rule and either followed it or broke it.
    pub observations: u32,
    /// Observations that followed the rule.
    pub kept: u32,
    pub violations: Vec<PrincipleViolation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamePrinciples {
    pub rules_version: String,
    pub white: Vec<PrincipleResult>,
    pub black: Vec<PrincipleResult>,
}

impl GamePrinciples {
    pub fn side(&self, color: Color) -> &[PrincipleResult] {
        match color {
            Color::White => &self.white,
            Color::Black => &self.black,
        }
    }

    /// Every violation of both sides, in ply order.
    pub fn all_violations(&self) -> Vec<&PrincipleViolation> {
        let mut out: Vec<&PrincipleViolation> = self
            .white
            .iter()
            .chain(self.black.iter())
            .flat_map(|r| r.violations.iter())
            .collect();
        out.sort_by_key(|v| (v.ply, v.principle));
        out
    }
}

/// Weight of a violation in the score: a serious one counts double.
pub const LESSON_WEIGHT: i32 = 1;
pub const SERIOUS_WEIGHT: i32 = 2;

/// The documented rule score: `100 * (kept - weighted violations) / observations`, rounded,
/// clamped to -100..100. `None` without observations.
pub fn rule_score(kept: u32, lessons: u32, serious: u32) -> Option<i32> {
    let observations = kept + lessons + serious;
    if observations == 0 {
        return None;
    }
    let raw = i64::from(kept)
        - i64::from(LESSON_WEIGHT) * i64::from(lessons)
        - i64::from(SERIOUS_WEIGHT) * i64::from(serious);
    let scaled = (raw * 100) as f64 / f64::from(observations);
    Some((scaled.round() as i32).clamp(-100, 100))
}

pub(crate) fn status_for(
    observations: u32,
    violations: usize,
    score: Option<i32>,
) -> PrincipleStatus {
    if observations == 0 {
        PrincipleStatus::NotApplicable
    } else if violations == 0 {
        PrincipleStatus::Kept
    } else if score.is_some_and(|s| s < 0) {
        PrincipleStatus::Broken
    } else {
        PrincipleStatus::Mixed
    }
}

/// Raw output of one rule for one side.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub kept: u32,
    pub violations: Vec<PrincipleViolation>,
}

pub(crate) fn severity_of(class: MoveClass) -> Option<Severity> {
    match class {
        MoveClass::Inaccuracy => Some(Severity::Lesson),
        MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder => Some(Severity::Serious),
        _ => None,
    }
}

fn result_for(id: PrincipleId, mut outcome: Outcome) -> PrincipleResult {
    outcome.violations.sort_by_key(|v| v.ply);
    let lessons = outcome
        .violations
        .iter()
        .filter(|v| v.severity == Severity::Lesson)
        .count() as u32;
    let serious = outcome.violations.len() as u32 - lessons;
    let observations = outcome.kept + lessons + serious;
    let score = rule_score(outcome.kept, lessons, serious);
    PrincipleResult {
        id,
        label: id.label().to_string(),
        phase: id.phase(),
        rule: id.rule().to_string(),
        status: status_for(observations, outcome.violations.len(), score),
        score,
        observations,
        kept: outcome.kept,
        violations: outcome.violations,
    }
}

/// Evaluate the eight principles for both sides of a graded game. Deterministic, no engine.
///
/// A move without a stored grading is never judged, so a game without analysis is not applicable
/// everywhere. A game whose moves stop being legal is evaluated up to the last legal move.
pub fn evaluate(game: &Game, analysis: &GameAnalysis) -> GamePrinciples {
    evaluate_with_window(game, analysis, OPENING_WINDOW_PLIES)
}

pub(crate) fn evaluate_with_window(
    game: &Game,
    analysis: &GameAnalysis,
    window: u16,
) -> GamePrinciples {
    let steps = replay::replay(game, analysis, window);
    let side = |color: shakmaty::Color| -> Vec<PrincipleResult> {
        PrincipleId::ALL
            .into_iter()
            .map(|id| {
                let outcome = match id {
                    PrincipleId::Develop => opening::develop(&steps, color),
                    PrincipleId::Centre => opening::centre(&steps, color),
                    PrincipleId::Castle => opening::castle(&steps, color),
                    PrincipleId::Activity => middle::activity(&steps, color),
                    PrincipleId::KingSafety => middle::king_safety(&steps, color),
                    PrincipleId::Trades => middle::trades(&steps, color),
                    PrincipleId::Rooks => middle::rooks(&steps, color),
                    PrincipleId::Pawns => middle::pawns(&steps, color),
                };
                result_for(id, outcome)
            })
            .collect()
    };
    GamePrinciples {
        rules_version: RULES_VERSION.to_string(),
        white: side(shakmaty::Color::White),
        black: side(shakmaty::Color::Black),
    }
}
