//! The coach (docs/review-spec.md section 4): deterministic, templated, specific. No LLM.
//!
//! FROZEN CONTRACT: public signatures are the integration surface.

pub mod motifs;

use openply_core::{Game, GameAnalysis, MoveClass};
use serde::{Deserialize, Serialize};

/// A span of coach text. Spans that name a square or piece carry the arrow/highlight the UI draws
/// on hover.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Span {
    Text {
        text: String,
    },
    /// A move in SAN; `uci` lets the UI draw it.
    Move {
        san: String,
        uci: String,
    },
    /// A square or piece reference, e.g. "the knight on f3".
    Square {
        text: String,
        square: String,
    },
    /// An evaluation such as "+1.4" or "M3".
    Eval {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowColor {
    /// Better / good option.
    Green,
    /// Threat or loss.
    Red,
    /// Main idea / forced line.
    Orange,
    /// Opponent's plan.
    Blue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrow {
    pub from: String,
    pub to: String,
    pub color: ArrowColor,
}

/// Named visual action buttons shown in the coach card (spec 2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualAction {
    ShowFork,
    ShowLostPiece,
    ShowMate,
    ShowThreat,
    ShowIdea,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualButton {
    pub action: VisualAction,
    pub label: String,
    /// Moves (UCI) to play on the board when pressed, from the position before or after the move
    /// as `from_before` says.
    pub line: Vec<String>,
    pub from_before: bool,
    pub arrows: Vec<Arrow>,
}

/// Everything the coach card shows for one ply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachNote {
    pub ply: u16,
    pub class: MoveClass,
    /// "Nf3 is a mistake" (label substituted by the UI from the user's class labels).
    pub headline: Vec<Span>,
    /// Why: 1 sentence.
    pub why: Vec<Span>,
    /// Better: what the better move was and what it achieved (empty for best/positive moves).
    pub better: Vec<Span>,
    /// Time clause when relevant.
    pub time: Vec<Span>,
    /// Collapsed "deeper" rows: threats, plan, piece activity, concepts.
    pub deeper: Vec<Vec<Span>>,
    pub arrows: Vec<Arrow>,
    pub buttons: Vec<VisualButton>,
    pub retry_available: bool,
}

/// One-sentence summary of the game for the top of the summary screen.
pub fn game_summary_line(game: &Game, analysis: &GameAnalysis) -> Vec<Span> {
    let _ = (game, analysis);
    unimplemented!("lane C")
}

/// Coach notes for every ply. Deterministic: the same inputs always give the same text; template
/// choice varies by a hash of (game id, ply) so consecutive moves do not repeat sentences.
pub fn coach_notes(game: &Game, analysis: &GameAnalysis) -> Vec<CoachNote> {
    let _ = (game, analysis);
    unimplemented!("lane C")
}
