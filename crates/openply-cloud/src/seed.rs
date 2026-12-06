//! Seeding local analysis with cloud evaluations.
//!
//! The walk is deliberately cheap and deliberately boring: positions are asked about in game order,
//! starting at the first position the local engine would otherwise search, and the walk stops at the
//! first position Lichess has not seen. That is what the data looks like — the database is dense in
//! openings and empty a few moves later — so stopping early costs one request instead of forty
//! useless ones.
//!
//! Nothing here blocks local analysis. A lookup that would have to wait longer than
//! [`SeedPolicy::max_wait_ms`] (which is what a 429 pause looks like: a minute of backoff) is not
//! attempted at all, and a network error ends the walk for this game; the engine simply gets fewer
//! seeds.

use openply_core::PositionEval;

use crate::cache::{CachedEntry, EvalCache};
use crate::client::{CloudError, EvalSource, Lookup};

/// How many positions to ask about, and how deep an answer has to be to be worth using.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedPolicy {
    /// `multiPv` of every request: the width of the deepest local pass.
    pub multipv: u16,
    /// Answers shallower than this are dropped (the first pass would overwrite them anyway).
    pub min_depth: u16,
    /// Most lookups per game, cache hits excluded. Bounds the wall-clock cost of one new game.
    pub max_lookups: usize,
    /// Longest wait a lookup may impose on the queue before the rest of the game is skipped.
    pub max_wait_ms: i64,
    /// Stop at the first position that is not in the database (the usual shape: a dense opening).
    pub stop_at_first_miss: bool,
}

impl Default for SeedPolicy {
    fn default() -> SeedPolicy {
        SeedPolicy {
            multipv: 3,
            min_depth: 8,
            max_lookups: 16,
            max_wait_ms: 2_500,
            stop_at_first_miss: true,
        }
    }
}

/// What one game's seeding did, for the log and for the measurement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeedStats {
    /// Requests actually sent.
    pub asked: usize,
    /// Positions the database had.
    pub hits: usize,
    /// Positions it did not have.
    pub misses: usize,
    /// Positions answered from the archive cache, without a request.
    pub cached: usize,
    /// Seed evals produced (hits at or above `min_depth`).
    pub evals: usize,
    /// True when a pause, an error, a budget or the edge of the database ended the walk before the
    /// last position was considered.
    pub stopped_early: bool,
}

/// Ask the cloud about a game's positions and return the evals that can seed the local passes.
pub struct CloudSeeder {
    lookup_gate: tokio::sync::Mutex<()>,
    source: Box<dyn EvalSource>,
    policy: SeedPolicy,
}

impl CloudSeeder {
    pub fn new(source: impl EvalSource + 'static) -> CloudSeeder {
        CloudSeeder {
            lookup_gate: tokio::sync::Mutex::new(()),
            source: Box::new(source),
            policy: SeedPolicy::default(),
        }
    }

    pub fn with_policy(mut self, policy: SeedPolicy) -> CloudSeeder {
        self.policy = policy;
        self
    }

    pub fn policy(&self) -> SeedPolicy {
        self.policy
    }

    /// Seed the positions in `fens` (game order, only the ones the local engine still has to
    /// search). Both cache hits and misses are written back through `cache`.
    pub async fn seed(
        &self,
        fens: &[String],
        cache: &dyn EvalCache,
        now_ms: i64,
    ) -> (Vec<PositionEval>, SeedStats) {
        let mut evals = Vec::new();
        let mut stats = SeedStats::default();
        let mut budget = self.policy.max_lookups;

        for fen in fens {
            // A visible-board lookup can join between queue positions. Recheck the cache under
            // the same lock as the fetch so concurrent callers share a hit or miss.
            let _lookup = self.lookup_gate.lock().await;
            if let Some(entry) = cache.get(fen).filter(|entry| entry.answers(now_ms)) {
                stats.cached += 1;
                if let Some(eval) = entry.seed(fen, self.policy.multipv, self.policy.min_depth) {
                    stats.evals += 1;
                    evals.push(eval);
                }
                // A cached miss is the same evidence a fresh one is: the game has left the
                // openings, so there is nothing further down the line to find.
                if matches!(entry.lookup, crate::cache::CachedLookup::Miss)
                    && self.policy.stop_at_first_miss
                {
                    stats.stopped_early = true;
                    break;
                }
                continue;
            }

            if budget == 0 {
                stats.stopped_early = true;
                break;
            }
            if self.source.wait_ms() > self.policy.max_wait_ms {
                // A 429 pause, or a clock that says the next request is far away: leave the queue
                // alone and analyse locally instead of sleeping.
                stats.stopped_early = true;
                break;
            }
            budget -= 1;
            stats.asked += 1;

            match self.source.lookup(fen, self.policy.multipv).await {
                Ok(Lookup::Hit(eval)) => {
                    cache.put(fen, &CachedEntry::hit(eval.clone(), now_ms));
                    stats.hits += 1;
                    let seed = eval.to_position_eval(fen, self.policy.multipv);
                    if seed.depth >= self.policy.min_depth && !seed.lines.is_empty() {
                        stats.evals += 1;
                        evals.push(seed);
                    }
                }
                Ok(Lookup::Miss) => {
                    cache.put(fen, &CachedEntry::miss(now_ms));
                    stats.misses += 1;
                    if self.policy.stop_at_first_miss {
                        stats.stopped_early = true;
                        break;
                    }
                }
                Err(CloudError::RateLimited | CloudError::CdbRateLimited) => {
                    tracing::info!("cloud provider rate limited evals; lookups are paused");
                    stats.stopped_early = true;
                    break;
                }
                Err(error) => {
                    tracing::debug!(%error, "cloud eval lookup failed; continuing without it");
                    stats.stopped_early = true;
                    break;
                }
            }
        }
        (evals, stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::MemoryCache;
    use crate::client::Result as CloudResult;
    use crate::eval::{CloudEval, CloudPv};
    use std::collections::VecDeque;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    /// Answers from a script and records what was asked, in order.
    #[derive(Clone)]
    struct ScriptedSource {
        answers: Arc<Mutex<VecDeque<CloudResult<Lookup>>>>,
        asked: Arc<Mutex<Vec<String>>>,
        wait_ms: i64,
    }

    impl ScriptedSource {
        fn new(answers: Vec<CloudResult<Lookup>>) -> ScriptedSource {
            ScriptedSource {
                answers: Arc::new(Mutex::new(answers.into())),
                asked: Arc::new(Mutex::new(Vec::new())),
                wait_ms: 0,
            }
        }

        fn paused(wait_ms: i64) -> ScriptedSource {
            ScriptedSource {
                answers: Arc::new(Mutex::new(VecDeque::new())),
                asked: Arc::new(Mutex::new(Vec::new())),
                wait_ms,
            }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl EvalSource for ScriptedSource {
        fn lookup(
            &self,
            fen: &str,
            _multipv: u16,
        ) -> Pin<Box<dyn Future<Output = CloudResult<Lookup>> + Send + '_>> {
            self.asked.lock().unwrap().push(fen.to_string());
            let answer = self
                .answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(Lookup::Miss));
            Box::pin(async move { answer })
        }

        fn wait_ms(&self) -> i64 {
            self.wait_ms
        }
    }

    /// Distinct FEN strings of real positions (the start position at successive move numbers),
    /// so the scripted `e2e4 e7e5` answers stay legal for every one of them.
    fn fens(count: usize) -> Vec<String> {
        (0..count)
            .map(|index| {
                format!(
                    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 {}",
                    index + 1
                )
            })
            .collect()
    }

    fn hit(depth: u32) -> CloudResult<Lookup> {
        Ok(Lookup::Hit(CloudEval {
            fen: String::new(),
            knodes: 12,
            depth,
            pvs: vec![CloudPv {
                moves: "e2e4 e7e5".into(),
                cp: Some(20),
                mate: None,
            }],
            source: None,
        }))
    }

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn the_default_policy_is_polite_and_bounded() {
        let policy = SeedPolicy::default();
        assert_eq!(policy.multipv, 3);
        assert_eq!(policy.max_lookups, 16);
        assert!(policy.stop_at_first_miss);
        assert!(policy.max_wait_ms <= 5_000, "never block analysis for long");
    }

    #[tokio::test]
    async fn a_dense_opening_seeds_every_position_it_asked_about() {
        let source = ScriptedSource::new(vec![hit(60), hit(58), hit(55)]);
        let seeder = CloudSeeder::new(source).with_policy(SeedPolicy::default());
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(3), &cache, NOW).await;

        assert_eq!(stats.asked, 3);
        assert_eq!(stats.hits, 3);
        assert_eq!(stats.evals, 3);
        assert!(!stats.stopped_early);
        assert_eq!(evals.len(), 3);
        assert_eq!(evals[0].fen, fens(1)[0]);
        assert_eq!(evals[0].depth, 60);
        assert_eq!(cache.len(), 3, "hits are cached");
    }

    #[tokio::test]
    async fn the_walk_stops_at_the_first_position_outside_the_database() {
        let source = ScriptedSource::new(vec![hit(60), Ok(Lookup::Miss), hit(50)]);
        let probe = source.clone();
        let seeder = CloudSeeder::new(source);
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(3), &cache, NOW).await;

        assert_eq!(stats.asked, 2, "the third position is never asked about");
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(evals.len(), 1);
        assert!(stats.stopped_early);
        assert_eq!(cache.len(), 2, "the miss is cached too");
        assert_eq!(
            probe.asked(),
            fens(2),
            "positions are asked about in game order"
        );
    }

    #[tokio::test]
    async fn the_miss_is_not_asked_about_again_while_it_is_fresh() {
        let source = ScriptedSource::new(vec![Ok(Lookup::Miss)]);
        let seeder = CloudSeeder::new(source);
        let cache = MemoryCache::new();
        let positions = fens(1);

        let first = seeder.seed(&positions, &cache, NOW).await.1;
        assert_eq!(first.asked, 1);
        let source_again = ScriptedSource::new(vec![hit(60)]);
        let second_seeder = CloudSeeder::new(source_again);
        let second = second_seeder.seed(&positions, &cache, NOW + 1_000).await.1;
        assert_eq!(second.asked, 0, "no request for a cached miss");
        assert_eq!(second.cached, 1);
    }

    #[tokio::test]
    async fn cached_hits_cost_nothing_and_still_seed() {
        let cache = MemoryCache::new();
        cache.put(
            &fens(1)[0],
            &CachedEntry::hit(
                CloudEval {
                    fen: String::new(),
                    knodes: 1,
                    depth: 61,
                    pvs: vec![CloudPv {
                        moves: "e2e4".into(),
                        cp: Some(11),
                        mate: None,
                    }],
                    source: None,
                },
                NOW - 5_000,
            ),
        );
        let source = ScriptedSource::new(vec![]);
        let seeder = CloudSeeder::new(source);
        let (evals, stats) = seeder.seed(&fens(2), &cache, NOW).await;

        // The cached hit seeds; the second position is asked and answers a miss by default.
        assert_eq!(stats.cached, 1);
        assert_eq!(stats.asked, 1);
        assert_eq!(evals.len(), 1);
        assert_eq!(evals[0].depth, 61);
    }

    #[tokio::test]
    async fn the_lookup_budget_bounds_the_walk() {
        let mut answers = Vec::new();
        for _ in 0..10 {
            answers.push(hit(60));
        }
        let source = ScriptedSource::new(answers);
        let seeder = CloudSeeder::new(source).with_policy(SeedPolicy {
            max_lookups: 2,
            ..SeedPolicy::default()
        });
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(10), &cache, NOW).await;
        assert_eq!(stats.asked, 2);
        assert_eq!(evals.len(), 2);
        assert!(stats.stopped_early);
    }

    #[tokio::test]
    async fn a_pause_skips_the_lookups_instead_of_sleeping() {
        let seeder = CloudSeeder::new(ScriptedSource::paused(60_000));
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(5), &cache, NOW).await;
        assert_eq!(stats.asked, 0, "a minute of backoff is not slept through");
        assert!(stats.stopped_early);
        assert!(evals.is_empty());
    }

    #[tokio::test]
    async fn a_rate_limited_answer_ends_the_walk_without_caching_anything() {
        let source = ScriptedSource::new(vec![hit(60), Err(CloudError::RateLimited)]);
        let seeder = CloudSeeder::new(source);
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(4), &cache, NOW).await;
        assert_eq!(stats.asked, 2);
        assert_eq!(evals.len(), 1);
        assert!(stats.stopped_early);
        assert_eq!(cache.len(), 1, "a 429 is not a miss");
    }

    #[tokio::test]
    async fn a_network_error_ends_the_walk_and_keeps_what_arrived() {
        let source = ScriptedSource::new(vec![
            hit(60),
            Err(CloudError::Network("connection reset".into())),
        ]);
        let seeder = CloudSeeder::new(source);
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(4), &cache, NOW).await;
        assert_eq!(stats.asked, 2);
        assert_eq!(evals.len(), 1);
        assert!(stats.stopped_early);
    }

    #[tokio::test]
    async fn shallow_answers_are_dropped() {
        let source = ScriptedSource::new(vec![hit(4), hit(12), hit(30)]);
        let seeder = CloudSeeder::new(source).with_policy(SeedPolicy {
            min_depth: 12,
            ..SeedPolicy::default()
        });
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&fens(3), &cache, NOW).await;
        assert_eq!(stats.hits, 3);
        assert_eq!(stats.evals, 2, "the depth-4 answer seeds nothing");
        assert_eq!(evals[0].depth, 12);
    }

    #[tokio::test]
    async fn an_empty_position_list_asks_nothing() {
        let source = ScriptedSource::new(vec![]);
        let seeder = CloudSeeder::new(source);
        let cache = MemoryCache::new();
        let (evals, stats) = seeder.seed(&[], &cache, NOW).await;
        assert_eq!(stats, SeedStats::default());
        assert!(evals.is_empty());
    }
}
