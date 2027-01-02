//! Sealed during-game analysis (docs/review-spec.md section 8). Opt-in, off by default.
//!
//! FAIR-PLAY INVARIANT, as far as this store enforces it:
//! * The only way to read stored analysis of a live game is [`SealedStore::end`], which takes the
//!   live id and the final game's id and returns the evals, removing the live entry.
//! * `begin`/`ply` return only an acknowledgement ([`Ack`]) that carries no position-dependent
//!   data (no score, move, depth or timing).
//! * There is no Debug/Serialize impl that exposes stored evals and no public field.
//! * Live entries are dropped (not revealed) after `abandon` or `max_age`.
//!
//! The store queues positions ([`SealedStore::next_job`]) for the background worker of the link
//! host (`openply-link`, `backend.rs`), which analyses them while the game is played and hands the
//! results to [`SealedStore::store`]. The worker sees each position and its result, so it must pass
//! them nowhere else. `end` returns what was finished in time as the seed of the post-game review.
//!
//! ```
//! use std::time::Duration;
//!
//! use openply_core::{GameId, Line, PositionEval, Score};
//! use openply_engine::sealed::SealedStore;
//!
//! let mut store = SealedStore::new(true, 4, Duration::from_secs(3600));
//! let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
//! store.begin("live-1", start).unwrap();
//!
//! // While the game is live the relay gets one bit back and nothing else: `Ack` has no score,
//! // move, depth or timing field, and the store has no getter for stored evals.
//! let ack = store.ply("live-1", 1, "e2e4", Some(298_000)).unwrap();
//! assert!(ack.accepted);
//!
//! // Analysis results can be handed back for the positions the store queues ...
//! let job = store.next_job().expect("the start position is queued");
//! let fen = job.fen().to_string();
//! store.store(
//!     job,
//!     PositionEval {
//!         fen: fen.clone(),
//!         depth: 20,
//!         lines: vec![Line {
//!             uci: "e2e4".into(),
//!             score: Score::Cp(30),
//!             pv: vec!["e2e4".into()],
//!             depth: 20,
//!             nodes: None,
//!         }],
//!         source: None,
//!         search_ms: None,
//!     },
//! );
//!
//! // ... and `end` is the only way out.
//! let evals = store.end("live-1", &GameId("chesscom:1".into())).unwrap();
//! assert_eq!(evals.len(), 1);
//! assert_eq!(evals[0].fen, fen);
//! // After `end` the entry is gone: it cannot be read twice.
//! assert!(store.end("live-1", &GameId("chesscom:1".into())).is_err());
//! ```

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use openply_core::{GameId, PositionEval};
use shakmaty::Chess;

use crate::board;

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

/// `accepted` is the whole acknowledgement: deriving anything else from it (a score, a move, a
/// depth, a timing) is impossible by construction.
const ACCEPTED: Ack = Ack { accepted: true };
const REJECTED: Ack = Ack { accepted: false };

struct LiveGame {
    live_id: String,
    /// Current position of the live game, advanced one ply at a time.
    position: Chess,
    /// Next expected ply (1-based): plies must arrive in order.
    next_ply: u16,
    /// Analysis gathered so far, keyed by FEN. Sealed: no accessor exposes it before `end`.
    evals: HashMap<String, PositionEval>,
    /// Positions waiting for background analysis, oldest first, deduped by FEN.
    queue: VecDeque<String>,
    queued: HashSet<String>,
    created: Instant,
}

impl LiveGame {
    fn enqueue(&mut self, fen: String) {
        if self.queued.insert(fen.clone()) {
            self.queue.push_back(fen);
        }
    }
}

pub struct SealedStore {
    enabled: bool,
    max_live_games: usize,
    max_age: Duration,
    /// Live games in creation order (the background queue is served oldest game first).
    games: Vec<LiveGame>,
}

impl SealedStore {
    pub fn new(enabled: bool, max_live_games: usize, max_age: Duration) -> SealedStore {
        SealedStore {
            enabled,
            max_live_games,
            max_age,
            games: Vec::new(),
        }
    }

    /// Whether the store accepts live data.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Whether any live game is being tracked.
    pub fn is_tracking(&self) -> bool {
        !self.games.is_empty()
    }

    /// Whether [`SealedStore::next_job`] has a position to hand out.
    pub fn has_pending_jobs(&self) -> bool {
        self.enabled && self.games.iter().any(|game| !game.queue.is_empty())
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled && !enabled {
            // Switching the feature off abandons every live game: whatever was analysed so far is
            // dropped, never revealed (fair play, and the warning says analysis stops).
            self.games.clear();
        }
        self.enabled = enabled;
        self.prune();
    }

    /// Start tracking a live game. Returns only an ack.
    pub fn begin(&mut self, live_id: &str, initial_fen: &str) -> Result<Ack, SealError> {
        self.prune();
        if !self.enabled {
            return Err(SealError::Disabled);
        }
        // An unusable FEN is refused without telling the caller anything about the position.
        let Ok(position) = board::parse(initial_fen) else {
            return Ok(REJECTED);
        };

        if let Some(index) = self.games.iter().position(|game| game.live_id == live_id) {
            // Re-begin replaces the entry (the relay reconnected, or the game restarted).
            self.games.remove(index);
        } else if self.games.len() >= self.max_live_games {
            return Err(SealError::TooManyLiveGames);
        }

        let mut game = LiveGame {
            live_id: live_id.to_string(),
            position,
            next_ply: 1,
            evals: HashMap::new(),
            queue: VecDeque::new(),
            queued: HashSet::new(),
            created: Instant::now(),
        };
        // The start position is the first thing to analyse, exactly like a finished game's.
        game.enqueue(board::to_fen(&game.position));
        self.games.push(game);
        Ok(ACCEPTED)
    }

    /// Record a ply (and queue its position for background analysis). Returns only an ack.
    ///
    /// `clock_ms` is accepted for protocol completeness and deliberately not retained: the clock of
    /// a live game is also game information.
    pub fn ply(
        &mut self,
        live_id: &str,
        ply: u16,
        uci: &str,
        _clock_ms: Option<u64>,
    ) -> Result<Ack, SealError> {
        self.prune();
        if !self.enabled {
            return Err(SealError::Disabled);
        }
        let game = self
            .games
            .iter_mut()
            .find(|game| game.live_id == live_id)
            .ok_or(SealError::UnknownLiveId)?;
        if ply == 0 || ply != game.next_ply {
            return Err(SealError::OutOfOrder);
        }
        let Ok(position) = board::apply_uci(&game.position, uci) else {
            // Illegal or malformed input: refused, and the ply counter does not advance. The ack
            // still says nothing about how good any legal move would have been.
            return Ok(REJECTED);
        };
        game.position = position;
        game.next_ply = ply + 1;
        let fen = board::to_fen(&game.position);
        game.enqueue(fen);
        Ok(ACCEPTED)
    }

    /// Positions waiting for background analysis, oldest first (consumed by the worker). Returns
    /// opaque jobs; the worker writes results back with [`SealedStore::store`].
    pub fn next_job(&mut self) -> Option<SealedJob> {
        self.prune();
        if !self.enabled {
            return None;
        }
        for game in &mut self.games {
            if let Some(fen) = game.queue.pop_front() {
                return Some(SealedJob {
                    live_id: game.live_id.clone(),
                    fen,
                });
            }
        }
        None
    }

    pub fn store(&mut self, job: SealedJob, eval: PositionEval) {
        self.prune();
        // A job for a game that ended, was abandoned or expired is silently dropped: the result
        // must not resurrect a sealed entry.
        if let Some(game) = self
            .games
            .iter_mut()
            .find(|game| game.live_id == job.live_id)
        {
            game.queued.remove(&job.fen);
            game.evals.insert(job.fen, eval);
        }
    }

    /// The game has ended: unseal. Returns the evals gathered so far (any order, keyed by FEN) for
    /// use as `seed` in `analyse_game`, and forgets the live entry.
    ///
    /// `game_id` identifies the archived game for the caller's bookkeeping; unsealing itself needs
    /// only the live id, so the store does not otherwise use it.
    pub fn end(
        &mut self,
        live_id: &str,
        _game_id: &GameId,
    ) -> Result<Vec<PositionEval>, SealError> {
        self.prune();
        let index = self
            .games
            .iter()
            .position(|game| game.live_id == live_id)
            .ok_or(SealError::UnknownLiveId)?;
        let game = self.games.remove(index);
        Ok(game.evals.into_values().collect())
    }

    /// The game was abandoned or the tab closed without a result: discard without revealing.
    pub fn abandon(&mut self, live_id: &str) {
        self.games.retain(|game| game.live_id != live_id);
        self.prune();
    }

    /// Entries older than `max_age` are dropped (evals and all) on any call.
    fn prune(&mut self) {
        let max_age = self.max_age;
        self.games.retain(|game| game.created.elapsed() < max_age);
    }
}

/// An opaque background job. Only the worker holds it; it exposes the FEN to analyse and nothing
/// that can be sent to a UI. There is deliberately no `Debug` impl and no public field.
pub struct SealedJob {
    live_id: String,
    fen: String,
}

impl SealedJob {
    pub fn fen(&self) -> &str {
        &self.fen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{Line, Score};

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    fn store() -> SealedStore {
        SealedStore::new(true, 4, Duration::from_secs(3600))
    }

    fn game_id() -> GameId {
        GameId("chesscom:123".into())
    }

    fn eval(fen: &str, depth: u16) -> PositionEval {
        PositionEval {
            fen: fen.to_string(),
            depth,
            lines: vec![Line {
                uci: "e2e4".into(),
                score: Score::Cp(15),
                pv: vec!["e2e4".into(), "e7e5".into()],
                depth,
                nodes: Some(1),
            }],
            source: None,
            search_ms: None,
        }
    }

    #[test]
    fn disabled_store_refuses_live_data() {
        let mut store = SealedStore::new(false, 4, Duration::from_secs(3600));
        assert_eq!(store.begin("live-1", START), Err(SealError::Disabled));
        assert_eq!(
            store.ply("live-1", 1, "e2e4", None),
            Err(SealError::Disabled)
        );
        assert!(store.next_job().is_none());
    }

    #[test]
    fn enabling_and_disabling_takes_effect_immediately() {
        let mut store = SealedStore::new(false, 4, Duration::from_secs(3600));
        store.set_enabled(true);
        assert_eq!(store.begin("live-1", START), Ok(ACCEPTED));
        store.set_enabled(false);
        // Disabling drops the live game; nothing about it can be read afterwards.
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
        assert!(store.next_job().is_none());
    }

    #[test]
    fn begin_queues_the_start_position() {
        let mut store = store();
        assert_eq!(store.begin("live-1", START), Ok(ACCEPTED));
        let job = store.next_job().unwrap();
        assert_eq!(job.fen(), START);
        assert!(store.next_job().is_none());
    }

    #[test]
    fn ply_for_an_unknown_live_id_is_an_error() {
        let mut store = store();
        assert_eq!(
            store.ply("nope", 1, "e2e4", None),
            Err(SealError::UnknownLiveId)
        );
    }

    #[test]
    fn begin_with_an_unparsable_fen_is_refused_without_detail() {
        let mut store = store();
        assert_eq!(store.begin("live-1", "not a fen"), Ok(REJECTED));
        // Nothing was created, so nothing can be unsealed.
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
    }

    #[test]
    fn plies_must_arrive_in_order() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        assert_eq!(
            store.ply("live-1", 2, "e7e5", None),
            Err(SealError::OutOfOrder)
        );
        assert_eq!(
            store.ply("live-1", 0, "e2e4", None),
            Err(SealError::OutOfOrder)
        );
        assert_eq!(store.ply("live-1", 1, "e2e4", None), Ok(ACCEPTED));
        // The same ply twice is out of order, not a silent overwrite.
        assert_eq!(
            store.ply("live-1", 1, "d2d4", None),
            Err(SealError::OutOfOrder)
        );
        assert_eq!(store.ply("live-1", 2, "e7e5", None), Ok(ACCEPTED));
        assert_eq!(
            store.ply("live-1", 4, "g1f3", None),
            Err(SealError::OutOfOrder)
        );
    }

    #[test]
    fn an_illegal_move_is_refused_and_the_counter_holds() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        assert_eq!(
            store.ply("live-1", 1, "e2e5", None),
            Ok(Ack { accepted: false })
        );
        // The next legal move still has to be ply 1.
        assert_eq!(store.ply("live-1", 1, "e2e4", None), Ok(ACCEPTED));
    }

    /// The core fair-play property: the acknowledgement is the same for a blunder and for a good
    /// move, and it carries a single bit.
    #[test]
    fn ack_is_identical_for_a_blunder_and_a_best_move() {
        let mut rough = store();
        let mut strong = store();
        rough.begin("rough", START).unwrap();
        strong.begin("strong", START).unwrap();

        // 1. f3?? (a losing first move) and 1. e4 (a strong one) are accepted identically.
        let blunder = rough.ply("rough", 1, "f2f3", Some(300_000)).unwrap();
        let best = strong.ply("strong", 1, "e2e4", Some(300_000)).unwrap();
        assert_eq!(blunder, best);
        assert_eq!(blunder, ACCEPTED);
        // ... and the acknowledgements of later plies stay identical too.
        rough.ply("rough", 2, "e7e5", None).unwrap();
        strong.ply("strong", 2, "e7e5", None).unwrap();
        assert_eq!(
            rough.ply("rough", 3, "g2g4", None),
            strong.ply("strong", 3, "g1f3", None)
        );
    }

    /// The ack is exactly one bool: it cannot smuggle a score, a move, a depth or a timing.
    #[test]
    fn ack_carries_only_the_bool() {
        assert_eq!(std::mem::size_of::<Ack>(), 1);
        assert_eq!(std::mem::size_of::<SealError>(), 1);
        assert!(Ack { accepted: true }.accepted);
    }

    #[test]
    fn jobs_are_served_in_fifo_order() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        store.ply("live-1", 1, "g1f3", None).unwrap();
        store.ply("live-1", 2, "g8f6", None).unwrap();
        store.ply("live-1", 3, "f3g1", None).unwrap();
        store.ply("live-1", 4, "f6g8", None).unwrap();

        let mut seen = Vec::new();
        while let Some(job) = store.next_job() {
            seen.push(job.fen().to_string());
        }
        assert_eq!(seen.len(), 5, "{seen:?}");
        assert_eq!(seen[0], START);
        assert!(seen[1].starts_with("rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b"));
        assert!(seen[2].starts_with("rnbqkb1r/pppppppp/5n2/8/8/5N2/PPPPPPPP/RNBQKB1R w"));
        // ... and the queue is drained, not repeated.
        assert!(store.next_job().is_none());
    }

    #[test]
    fn enqueue_dedupes_by_fen() {
        let mut game = LiveGame {
            live_id: "live-1".into(),
            position: board::parse(START).unwrap(),
            next_ply: 1,
            evals: HashMap::new(),
            queue: VecDeque::new(),
            queued: HashSet::new(),
            created: Instant::now(),
        };
        game.enqueue(START.to_string());
        game.enqueue(START.to_string());
        game.enqueue("8/8/8/8/8/8/8/8 w - - 0 1".to_string());
        assert_eq!(game.queue.len(), 2);
        assert_eq!(game.queued.len(), 2);
        assert_eq!(game.queue[0], START);
    }

    #[test]
    fn stored_evals_come_out_only_at_end() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        store.ply("live-1", 1, "e2e4", None).unwrap();

        let job = store.next_job().unwrap();
        let fen = job.fen().to_string();
        store.store(job, eval(&fen, 18));
        let _second = store.next_job().unwrap();

        // While live there is no way to observe the stored eval: only `end` returns data.
        let evals = store.end("live-1", &game_id()).unwrap();
        assert_eq!(evals.len(), 1);
        assert_eq!(evals[0].fen, fen);
        assert_eq!(evals[0].depth, 18);
        // The entry is consumed: a second end is an unknown id.
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
    }

    #[test]
    fn store_for_an_unknown_game_is_dropped() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        let job = store.next_job().unwrap();
        let fen = job.fen().to_string();
        // A stale job is accepted as a value and then discarded.
        store.store(
            SealedJob {
                live_id: "gone".into(),
                fen: fen.clone(),
            },
            eval(&fen, 20),
        );
        let evals = store.end("live-1", &game_id()).unwrap();
        assert!(evals.is_empty());
    }

    #[test]
    fn abandon_discards_without_revealing() {
        let mut store = store();
        store.begin("live-1", START).unwrap();
        let job = store.next_job().unwrap();
        let fen = job.fen().to_string();
        store.store(job, eval(&fen, 20));
        store.abandon("live-1");
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
        assert!(store.next_job().is_none());
    }

    #[test]
    fn max_live_games_is_enforced() {
        let mut store = SealedStore::new(true, 2, Duration::from_secs(3600));
        assert_eq!(store.begin("live-1", START), Ok(ACCEPTED));
        assert_eq!(store.begin("live-2", START), Ok(ACCEPTED));
        assert_eq!(
            store.begin("live-3", START),
            Err(SealError::TooManyLiveGames)
        );
        // Re-beginning an existing game is a replacement, not a third game.
        assert_eq!(store.begin("live-2", START), Ok(ACCEPTED));
        store.abandon("live-1");
        assert_eq!(store.begin("live-3", START), Ok(ACCEPTED));
    }

    #[test]
    fn entries_older_than_max_age_are_dropped_on_any_call() {
        let mut store = SealedStore::new(true, 4, Duration::from_millis(40));
        store.begin("live-1", START).unwrap();
        let job = store.next_job().unwrap();
        let fen = job.fen().to_string();
        store.store(job, eval(&fen, 20));
        std::thread::sleep(Duration::from_millis(80));
        // Any call prunes first, so the evals are gone rather than revealed.
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
        assert!(store.next_job().is_none());
    }

    #[test]
    fn a_late_store_does_not_resurrect_an_expired_game() {
        let mut store = SealedStore::new(true, 4, Duration::from_millis(40));
        store.begin("live-1", START).unwrap();
        let job = store.next_job().unwrap();
        let fen = job.fen().to_string();
        std::thread::sleep(Duration::from_millis(80));
        store.store(job, eval(&fen, 20));
        assert_eq!(
            store.end("live-1", &game_id()),
            Err(SealError::UnknownLiveId)
        );
    }

    #[test]
    fn two_live_games_keep_separate_data() {
        let mut store = store();
        let other = "k7/8/8/8/8/8/8/4K2R w K - 0 1";
        store.begin("live-1", START).unwrap();
        store.begin("live-2", other).unwrap();

        // Both start positions are queued, oldest game first.
        let first = store.next_job().unwrap();
        assert_eq!(first.fen(), START);
        let second = store.next_job().unwrap();
        assert_eq!(second.fen(), other);

        let fen = first.fen().to_string();
        store.store(first, eval(&fen, 12));
        let evals = store.end("live-1", &game_id()).unwrap();
        assert_eq!(evals.len(), 1);
        // The other game is untouched.
        assert_eq!(store.ply("live-2", 1, "e1g1", None), Ok(ACCEPTED));
        assert_eq!(
            store.next_job().unwrap().fen(),
            "k7/8/8/8/8/8/8/5RK1 b - - 1 1"
        );
    }
}
