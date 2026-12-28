//! Cache of cloud-eval answers, so a position is asked for once.
//!
//! Misses are cached too: a position that is not in Lichess's database today is very likely not
//! there tomorrow either, and every lookup costs this app a rate-limited second. Misses expire
//! after [`MISS_TTL_MS`] so a position that Lichess fills in later is asked about again.
//!
//! The store is a trait because the desktop app keeps the cache in its archive while the crate's
//! tests use a map.

use openply_core::PositionEval;
use serde::{Deserialize, Serialize};

use crate::eval::CloudEval;

/// How long a "not in the database" answer is trusted.
pub const MISS_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// What the API said about one position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedLookup {
    /// The position is in Lichess's cloud database.
    Hit(CloudEval),
    /// HTTP 404: Lichess has never analysed this position.
    Miss,
}

/// A cached answer plus when it was fetched, so a miss can expire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedEntry {
    pub fetched_at_ms: i64,
    pub lookup: CachedLookup,
}

impl CachedEntry {
    pub fn hit(eval: CloudEval, fetched_at_ms: i64) -> CachedEntry {
        CachedEntry {
            fetched_at_ms,
            lookup: CachedLookup::Hit(eval),
        }
    }

    pub fn miss(fetched_at_ms: i64) -> CachedEntry {
        CachedEntry {
            fetched_at_ms,
            lookup: CachedLookup::Miss,
        }
    }

    /// The eval this entry seeds with, or `None` for a miss or a hit too shallow to be worth using.
    /// `now_ms` is not needed here: a miss never seeds, and [`CachedEntry::answers`] decides whether
    /// an old miss is asked about again.
    pub fn seed(&self, fen: &str, multipv: u16, min_depth: u16) -> Option<PositionEval> {
        match &self.lookup {
            CachedLookup::Miss => None,
            CachedLookup::Hit(eval) if eval.depth_u16() >= min_depth => {
                Some(eval.to_position_eval(fen, multipv))
            }
            CachedLookup::Hit(_) => None,
        }
    }

    /// True when the entry can be used without asking lichess.org: a hit, or a miss that has not
    /// expired yet. A miss timestamped in the future (system clock moved back) is treated as
    /// expired so it is not kept indefinitely.
    pub fn answers(&self, now_ms: i64) -> bool {
        match self.lookup {
            CachedLookup::Hit(_) => true,
            CachedLookup::Miss => {
                now_ms >= self.fetched_at_ms
                    && now_ms.saturating_sub(self.fetched_at_ms) < MISS_TTL_MS
            }
        }
    }
}

/// Where cached answers live. Keys are FENs; the implementation is free to keep them wherever the
/// app already stores state.
pub trait EvalCache: Send + Sync {
    fn get(&self, fen: &str) -> Option<CachedEntry>;
    fn put(&self, fen: &str, entry: &CachedEntry);
}

/// A cache that remembers nothing: for a caller that wants no archive writes.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCache;

impl EvalCache for NoCache {
    fn get(&self, _fen: &str) -> Option<CachedEntry> {
        None
    }

    fn put(&self, _fen: &str, _entry: &CachedEntry) {}
}

/// A map-backed cache for tests and for callers that keep nothing between runs.
#[derive(Debug, Default)]
pub struct MemoryCache {
    entries: std::sync::Mutex<std::collections::BTreeMap<String, CachedEntry>>,
}

impl MemoryCache {
    pub fn new() -> MemoryCache {
        MemoryCache::default()
    }

    pub fn len(&self) -> usize {
        self.entries.lock().expect("cache").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entry(&self, fen: &str) -> Option<CachedEntry> {
        self.entries.lock().expect("cache").get(fen).cloned()
    }
}

impl EvalCache for MemoryCache {
    fn get(&self, fen: &str) -> Option<CachedEntry> {
        self.entries.lock().expect("cache").get(fen).cloned()
    }

    fn put(&self, fen: &str, entry: &CachedEntry) {
        self.entries
            .lock()
            .expect("cache")
            .insert(fen.to_string(), entry.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::CloudPv;

    const FEN: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

    fn eval(depth: u32) -> CloudEval {
        CloudEval {
            fen: FEN.to_string(),
            knodes: 1_000,
            depth,
            pvs: vec![CloudPv {
                moves: "e7e5 g1f3".into(),
                cp: Some(22),
                mate: None,
            }],
            source: None,
        }
    }

    #[test]
    fn a_hit_seeds_at_or_above_the_minimum_depth() {
        let entry = CachedEntry::hit(eval(60), 1_000);
        assert!(entry.answers(1_000));
        let seeded = entry.seed(FEN, 2, 12).expect("deep enough");
        assert_eq!(seeded.depth, 60);
        assert_eq!(seeded.fen, FEN);
        assert!(
            CachedEntry::hit(eval(8), 1_000).seed(FEN, 2, 12).is_none(),
            "a shallower hit than the first pass saves nothing"
        );
    }

    #[test]
    fn a_fresh_miss_is_not_asked_again_and_an_old_one_is() {
        let entry = CachedEntry::miss(5_000);
        assert!(entry.answers(5_000));
        assert!(entry.seed(FEN, 2, 12).is_none(), "a miss seeds nothing");
        assert!(
            entry.answers(5_000 + MISS_TTL_MS - 1),
            "a month later it still counts"
        );
        assert!(!entry.answers(5_000 + MISS_TTL_MS), "then it expires");
        assert!(
            !entry.answers(4_999),
            "a clock moved backwards must not keep a miss past its TTL"
        );
    }

    #[test]
    fn the_memory_cache_round_trips_entries() {
        let cache = MemoryCache::new();
        assert!(cache.is_empty());
        cache.put(FEN, &CachedEntry::hit(eval(60), 7));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(FEN), Some(CachedEntry::hit(eval(60), 7)));
        assert_eq!(cache.get("other"), None);
        cache.put(FEN, &CachedEntry::miss(8));
        assert_eq!(cache.entry(FEN).unwrap().lookup, CachedLookup::Miss);
    }

    #[test]
    fn a_cached_entry_round_trips_through_json() {
        let entry = CachedEntry::hit(eval(60), 99);
        let json = serde_json::to_string(&entry).unwrap();
        assert_eq!(serde_json::from_str::<CachedEntry>(&json).unwrap(), entry);
        let miss = CachedEntry::miss(1);
        let json = serde_json::to_string(&miss).unwrap();
        assert_eq!(serde_json::from_str::<CachedEntry>(&json).unwrap(), miss);
    }

    #[test]
    fn the_no_cache_never_answers() {
        let cache = NoCache;
        cache.put(FEN, &CachedEntry::miss(0));
        assert!(cache.get(FEN).is_none());
    }
}
