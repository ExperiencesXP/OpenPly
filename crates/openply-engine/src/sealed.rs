//! Sealed during-game analysis (docs/review-spec.md section 8). Opt-in, off by default.
//!
//! FAIR-PLAY INVARIANT, enforced here and nowhere else:
//! * The only way to read analysis of a live game is [`SealedStore::end`], which takes the live id
//!   and the final game and returns the evals, removing the live entry.
//! * `begin`/`ply` return only an acknowledgement ([`Ack`]) that carries no position-dependent
//!   data (no score, move, depth or timing).
//! * There is no Debug/Serialize impl that exposes stored evals and no public field.
//! * Live entries are dropped (not revealed) after `abandon` or `max_age`.
//!
//! Background analysis runs at low priority so it never competes with the browser.

use std::time::Duration;

use openply_core::{GameId, PositionEval};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ack {
    pub accepted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealError {
    /// Feature disabled in settings: the host refuses live data entirely.
    Disabled,
    UnknownLiveId,
    /// Ply numbers must arrive in order without gaps.
    OutOfOrder,
    TooManyLiveGames,
}

pub struct SealedStore {
    _private: (),
}

impl SealedStore {
    pub fn new(enabled: bool, max_live_games: usize, max_age: Duration) -> SealedStore {
        let _ = (enabled, max_live_games, max_age);
        unimplemented!("lane E")
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let _ = enabled;
        unimplemented!("lane E")
    }

    /// Start tracking a live game. Returns only an ack.
    pub fn begin(&mut self, live_id: &str, initial_fen: &str) -> Result<Ack, SealError> {
        let _ = (live_id, initial_fen);
        unimplemented!("lane E")
    }

    /// Record a ply (and queue its position for background analysis). Returns only an ack.
    pub fn ply(
        &mut self,
        live_id: &str,
        ply: u16,
        uci: &str,
        clock_ms: Option<u64>,
    ) -> Result<Ack, SealError> {
        let _ = (live_id, ply, uci, clock_ms);
        unimplemented!("lane E")
    }

    /// Positions waiting for background analysis, oldest first (consumed by the worker). Returns
    /// opaque jobs; the worker writes results back with [`SealedStore::store`].
    pub fn next_job(&mut self) -> Option<SealedJob> {
        unimplemented!("lane E")
    }

    pub fn store(&mut self, job: SealedJob, eval: PositionEval) {
        let _ = (job, eval);
        unimplemented!("lane E")
    }

    /// The game has ended: unseal. Returns the evals gathered so far (any order, keyed by FEN) for
    /// use as `seed` in `analyse_game`, and forgets the live entry.
    pub fn end(&mut self, live_id: &str, game_id: &GameId) -> Result<Vec<PositionEval>, SealError> {
        let _ = (live_id, game_id);
        unimplemented!("lane E")
    }

    /// The game was abandoned or the tab closed without a result: discard without revealing.
    pub fn abandon(&mut self, live_id: &str) {
        let _ = live_id;
        unimplemented!("lane E")
    }
}

/// An opaque background job. Only the worker holds it; it exposes the FEN to analyse and nothing
/// that can be sent to a UI.
pub struct SealedJob {
    _private: (),
}

impl SealedJob {
    pub fn fen(&self) -> &str {
        unimplemented!("lane E")
    }
}
