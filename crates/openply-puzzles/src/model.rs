use openply_core::{Color, MoveClass};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PuzzleSource {
    LichessStarter,
    Lichess,
    Game,
}

impl PuzzleSource {
    pub fn is_lichess(self) -> bool {
        matches!(self, Self::LichessStarter | Self::Lichess)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PuzzleConvention {
    /// The FEN precedes the opponent's setup move (`moves[0]`). Lichess's CSV convention.
    OpponentFirst,
    /// The FEN is already the solver's position (`moves[0]` belongs to the solver).
    SolverFirst,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleOrigin {
    pub game_id: String,
    /// The analysed game ply on which the original mistake was played.
    pub ply: u16,
    pub opponent: String,
    pub player_color: Color,
    pub mistake_class: MoveClass,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: Vec<String>,
    pub convention: PuzzleConvention,
    pub rating: i32,
    pub rating_deviation: i32,
    pub popularity: i32,
    pub plays: u64,
    pub themes: Vec<String>,
    pub game_url: Option<String>,
    pub opening_tags: Vec<String>,
    pub source: PuzzleSource,
    pub origin: Option<PuzzleOrigin>,
    /// Additional first moves proved winning by the stored Multi-PV evaluation.
    pub accepted_moves: Vec<String>,
    pub daily_date: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleQuery {
    pub source: Option<PuzzleSource>,
    pub theme: Option<String>,
    pub min_rating: Option<i32>,
    pub max_rating: Option<i32>,
    /// For game-derived puzzles, only rows whose review is due by this Unix-ms timestamp.
    pub due_before: Option<i64>,
    pub limit: usize,
}

impl Default for PuzzleQuery {
    fn default() -> Self {
        Self {
            source: None,
            theme: None,
            min_rating: None,
            max_rating: None,
            due_before: None,
            limit: 50,
        }
    }
}
