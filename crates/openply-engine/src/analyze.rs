//! Whole-game analysis in progressive passes. A pass analyses every position of the game
//! (start position plus the position after each ply) and yields a complete `GameEvals`, so the
//! caller can grade and show a full review after the fast pass and refine after each deeper one.

use openply_core::{EngineProfile, Game, GameEvals, PositionEval};
use tokio::sync::{mpsc, watch};

use crate::Result;
use crate::process::{Engine, SearchLimit};

#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    pub limit: SearchLimit,
    pub multipv: u16,
}

/// Default pass ladder: fast (depth 12, multipv 2), standard (depth 18, multipv 3),
/// deep (depth 24, multipv 3). Settings may change depths.
pub fn default_passes() -> Vec<Pass> {
    vec![
        Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        },
        Pass {
            limit: SearchLimit::Depth(18),
            multipv: 3,
        },
        Pass {
            limit: SearchLimit::Depth(24),
            multipv: 3,
        },
    ]
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Position `index` of `total` finished in pass `pass`.
    Position {
        pass: usize,
        index: usize,
        total: usize,
    },
    /// A pass completed; the evals are complete at this pass's depth.
    PassDone { pass: usize, evals: GameEvals },
}

/// Analyse `game` with each pass in order, reusing `seed` evals (e.g. from the sealed live store)
/// for any position already analysed at least as deep. Sends progress on `progress`; stops early
/// with `EngineError::Cancelled` when `cancel` becomes true. Returns the deepest evals.
pub async fn analyse_game(
    engine: &mut Engine,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
) -> Result<GameEvals> {
    let _ = (engine, profile, game, passes, seed, progress, cancel);
    unimplemented!("lane E")
}

/// FENs of every position of a game: index 0 = start, index i = after ply i.
pub fn game_positions(game: &Game) -> Result<Vec<String>> {
    let _ = game;
    unimplemented!("lane E")
}
