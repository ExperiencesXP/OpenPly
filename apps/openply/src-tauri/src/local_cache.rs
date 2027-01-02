//! Cross-game local evaluation cache (L1 bounded in-memory + L2 SQLite `position_cache`).
//!
//! During mass analysis — and across sessions — many games share the same opening and early
//! middlegame positions (which also have the highest branching factor and are the slowest for
//! Stockfish to search). Caching local engine evaluations by `(engine profile, position key)` lets
//! subsequent games skip already-evaluated positions with zero loss of grading accuracy.
//!
//! Isolation and fidelity invariants:
//! - Entries are scoped by `(profile.id, profile.version, profile.weights_hash)` so different
//!   engines or NNUE networks never mix.
//! - Entries record both `depth` and the requested `multipv` width; a cached entry is only reused
//!   when it meets or exceeds BOTH the requested depth and MultiPV width.
//! - Only local desktop evaluations (`Backend::Desktop`) are stored here; cloud caches keep their
//!   own namespaces in `position_cache`.
//! - L1 caches all positions up to [`MAX_MEMORY_ENTRIES`] in memory; L2 persists only opening and
//!   early-middlegame positions (`ply <= L2_MAX_PLY`) in batched SQLite transactions so the archive
//!   stays compact even across tens of thousands of analysed games.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_core::archive::Archive;
use openply_core::{Backend, EngineProfile, Line, PositionEval, TIMED_SUFFICIENT_DEPTH};
use openply_engine::analyze::position_cache_key;
use openply_engine::process::SearchLimit;
use openply_engine::timed::time_ceiling;
use serde::{Deserialize, Serialize};

/// Maximum entries held in the in-memory L1 cache (~8 MB worst-case).
const MAX_MEMORY_ENTRIES: usize = 16_384;
/// Maximum ply persisted to SQLite L2 (`position_cache`). First 14 full moves cover opening
/// repertoires and common transpositions without bloating the archive with unique endgames.
const L2_MAX_PLY: usize = 28;
// Older rows may contain another engine's reused evaluations. Never trust their profile.
const L2_PREFIX: &str = "local-v2:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CachedLocalEval {
    depth: u16,
    multipv: u16,
    lines: Vec<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    search_ms: Option<u64>,
}

impl CachedLocalEval {
    fn improves(&self, existing: &CachedLocalEval) -> bool {
        if self.depth != existing.depth {
            return self.depth > existing.depth;
        }
        let self_ms = self.search_ms.unwrap_or(0);
        let exist_ms = existing.search_ms.unwrap_or(0);
        if self_ms != exist_ms {
            return self_ms > exist_ms;
        }
        self.multipv > existing.multipv
            || (self.multipv == existing.multipv && self.lines.len() > existing.lines.len())
    }

    fn satisfies_limit(&self, limit: SearchLimit, min_multipv: u16) -> bool {
        if self.multipv < min_multipv || self.lines.is_empty() {
            return false;
        }
        match limit {
            SearchLimit::Depth(min_depth) => min_depth > 0 && self.depth >= min_depth,
            SearchLimit::TimeWithMinDepth { ms, min_depth } => {
                if self.depth >= TIMED_SUFFICIENT_DEPTH.max(min_depth) {
                    return true;
                }
                let Some(spent) = self.search_ms else {
                    return false;
                };
                if spent >= ms && self.depth >= min_depth {
                    return true;
                }
                let ceiling_ms = time_ceiling(ms).as_millis().min(u128::from(u64::MAX)) as u64;
                spent >= ceiling_ms
            }
            SearchLimit::MoveTimeMs(_) | SearchLimit::Nodes(_) => false,
        }
    }
}

#[derive(Debug, Default)]
struct MemoryStore {
    entries: HashMap<String, CachedLocalEval>,
    order: VecDeque<String>,
}

impl MemoryStore {
    fn get(&self, key: &str) -> Option<&CachedLocalEval> {
        self.entries.get(key)
    }

    /// Insert or upgrade `key`. Returns `true` when the cache actually gained a better entry.
    fn upsert(&mut self, key: String, entry: CachedLocalEval) -> bool {
        if let Some(existing) = self.entries.get(&key) {
            if !entry.improves(existing) {
                return false;
            }
            self.entries.insert(key, entry);
            return true;
        }
        while self.entries.len() >= MAX_MEMORY_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, entry);
        true
    }
}

/// Stable fingerprint for an engine binary + weights, used to isolate cached evaluations.
pub fn profile_cache_key(profile: &EngineProfile) -> String {
    format!(
        "{}:{}:{}",
        profile.id, profile.version, profile.weights_hash
    )
}

/// Shared two-tier local evaluation cache for the analysis queue.
#[derive(Debug, Default)]
pub struct LocalEvalCache {
    memory: Mutex<MemoryStore>,
    profile_keys: Mutex<HashMap<Option<PathBuf>, String>>,
}

impl LocalEvalCache {
    pub fn new() -> LocalEvalCache {
        LocalEvalCache::default()
    }

    /// Record the last-known `(id:version:weights_hash)` profile key for `engine_path`.
    /// Returns `true` when the recorded key changed.
    pub fn set_profile_key(&self, engine_path: Option<&Path>, key: String) -> bool {
        if key.is_empty() {
            return false;
        }
        let mut keys = self.profile_keys.lock().unwrap_or_else(|e| e.into_inner());
        let path_key = engine_path.map(Path::to_path_buf);
        if keys.get(&path_key).is_some_and(|existing| existing == &key) {
            return false;
        }
        keys.insert(path_key, key);
        true
    }

    /// Return the last-known profile key for `engine_path` without probing an engine.
    pub fn cached_profile_key(&self, engine_path: Option<&Path>) -> Option<String> {
        let keys = self.profile_keys.lock().unwrap_or_else(|e| e.into_inner());
        let path_key = engine_path.map(Path::to_path_buf);
        keys.get(&path_key).cloned()
    }

    /// Forget cached profile keys after engine options change, so preview/seed lookups wait for the
    /// newly configured engine profile instead of reading evaluations from an older configuration.
    pub fn clear_profile_keys(&self) {
        self.profile_keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Look up cached local evaluations for `positions` that satisfy `(min_depth, min_multipv)`.
    ///
    /// Checks L1 memory first, then performs at most one batched SQLite read for opening/early
    /// middlegame misses (`ply <= L2_MAX_PLY`).
    pub fn lookup(
        &self,
        archive: &Arc<Mutex<Archive>>,
        profile_key: &str,
        positions: &[String],
        min_depth: u16,
        min_multipv: u16,
    ) -> Vec<PositionEval> {
        if min_depth == 0 {
            return Vec::new();
        }
        self.lookup_for_limit(
            archive,
            profile_key,
            positions,
            SearchLimit::Depth(min_depth),
            min_multipv,
        )
    }

    /// Look up cached local evaluations for `positions` that satisfy `(limit, min_multipv)`.
    ///
    /// Checks L1 memory first, then performs at most one batched SQLite read for opening/early
    /// middlegame misses (`ply <= L2_MAX_PLY`).
    pub fn lookup_for_limit(
        &self,
        archive: &Arc<Mutex<Archive>>,
        profile_key: &str,
        positions: &[String],
        limit: SearchLimit,
        min_multipv: u16,
    ) -> Vec<PositionEval> {
        if profile_key.is_empty()
            || positions.is_empty()
            || matches!(
                limit,
                SearchLimit::Depth(0) | SearchLimit::MoveTimeMs(_) | SearchLimit::Nodes(_)
            )
        {
            return Vec::new();
        }
        let min_multipv = min_multipv.max(1);

        let keys: Vec<String> = positions
            .iter()
            .map(|fen| format!("{profile_key}:{}", position_cache_key(fen)))
            .collect();

        let mut hits: Vec<Option<CachedLocalEval>> = vec![None; positions.len()];
        let mut l2_misses: Vec<(usize, String)> = Vec::new();
        {
            let store = self.memory.lock().unwrap_or_else(|e| e.into_inner());
            for (ply, key) in keys.iter().enumerate() {
                if let Some(entry) = store.get(key) {
                    hits[ply] = Some(entry.clone());
                } else if ply <= L2_MAX_PLY {
                    l2_misses.push((ply, format!("{L2_PREFIX}{key}")));
                }
            }
        }

        if !l2_misses.is_empty() {
            let mut db_keys: Vec<String> = l2_misses.iter().map(|(_, k)| k.clone()).collect();
            db_keys.sort();
            db_keys.dedup();
            let loaded = {
                let archive = archive.lock().unwrap_or_else(|e| e.into_inner());
                archive.get_cached_positions(&db_keys).unwrap_or_default()
            };
            if !loaded.is_empty() {
                let mut store = self.memory.lock().unwrap_or_else(|e| e.into_inner());
                for (ply, db_key) in l2_misses {
                    if let Some(raw) = loaded.get(&db_key)
                        && let Ok(entry) = serde_json::from_value::<CachedLocalEval>(raw.clone())
                    {
                        store.upsert(keys[ply].clone(), entry.clone());
                        hits[ply] = Some(entry);
                    }
                }
            }
        }

        let mut out = Vec::new();
        for (ply, entry) in hits.into_iter().enumerate() {
            if let Some(entry) = entry
                && entry.satisfies_limit(limit, min_multipv)
            {
                out.push(PositionEval {
                    fen: positions[ply].clone(),
                    depth: entry.depth,
                    lines: entry.lines,
                    source: Some(Backend::Desktop),
                    search_ms: entry.search_ms,
                });
            }
        }
        out
    }

    /// Record local desktop evaluations from a finished pass into L1 and (for opening/early
    /// middlegame plies) batched L2 SQLite storage.
    pub fn record(
        &self,
        archive: &Arc<Mutex<Archive>>,
        profile_key: &str,
        positions: &[PositionEval],
        searched: impl IntoIterator<Item = usize>,
        multipv: u16,
    ) {
        if profile_key.is_empty() || positions.is_empty() {
            return;
        }
        let multipv = multipv.max(1);
        let mut l2_writes: Vec<(String, serde_json::Value)> = Vec::new();
        {
            let mut store = self.memory.lock().unwrap_or_else(|e| e.into_inner());
            for ply in searched {
                let Some(eval) = positions.get(ply) else {
                    continue;
                };
                if eval.lines.is_empty() || eval.depth == 0 {
                    continue;
                }
                if eval.source.is_some_and(|src| src != Backend::Desktop) {
                    continue;
                }
                let mem_key = format!("{profile_key}:{}", position_cache_key(&eval.fen));
                let entry = CachedLocalEval {
                    depth: eval.depth,
                    multipv,
                    lines: eval.lines.clone(),
                    search_ms: eval.search_ms,
                };
                if store.upsert(mem_key.clone(), entry.clone())
                    && ply <= L2_MAX_PLY
                    && let Ok(val) = serde_json::to_value(&entry)
                {
                    l2_writes.push((format!("{L2_PREFIX}{mem_key}"), val));
                }
            }
        }
        if !l2_writes.is_empty() {
            let archive = archive.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(error) = archive.put_cached_positions(&l2_writes) {
                tracing::debug!(%error, "could not persist local position cache batch");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{START_FEN, Score};

    fn eval(fen: &str, depth: u16, lines_count: usize, source: Option<Backend>) -> PositionEval {
        let lines = (0..lines_count)
            .map(|i| Line {
                uci: format!("e2e{}", 4 - (i % 2)),
                score: Score::Cp(25 - i as i32 * 5),
                pv: vec!["e2e4".to_string()],
                depth,
                nodes: None,
            })
            .collect();
        PositionEval {
            fen: fen.to_string(),
            depth,
            lines,
            source,
            search_ms: None,
        }
    }

    fn temp_archive() -> (tempfile::TempDir, Arc<Mutex<Archive>>) {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        (dir, Arc::new(Mutex::new(archive)))
    }

    #[test]
    fn caches_and_reuses_positions_across_memory_and_reopened_archive() {
        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let positions = vec![
            START_FEN.to_string(),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".to_string(),
        ];
        let computed = vec![
            eval(&positions[0], 18, 3, Some(Backend::Desktop)),
            eval(&positions[1], 18, 3, Some(Backend::Desktop)),
        ];

        cache.record(&archive, "sf:18:hash1", &computed, 0..computed.len(), 3);

        // L1 hit with same profile and sufficient depth/multipv.
        let hits = cache.lookup(&archive, "sf:18:hash1", &positions, 18, 3);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].depth, 18);
        assert_eq!(hits[0].lines.len(), 3);

        // Deeper or wider requirement misses cleanly.
        assert!(
            cache
                .lookup(&archive, "sf:18:hash1", &positions, 24, 3)
                .is_empty()
        );
        assert!(
            cache
                .lookup(&archive, "sf:18:hash1", &positions, 18, 4)
                .is_empty()
        );

        // Different engine profile is completely isolated.
        assert!(
            cache
                .lookup(&archive, "sf:18:hash2", &positions, 12, 1)
                .is_empty()
        );

        // A fresh in-memory cache still gets L2 hits from SQLite.
        let fresh_cache = LocalEvalCache::new();
        let l2_hits = fresh_cache.lookup(&archive, "sf:18:hash1", &positions, 18, 3);
        assert_eq!(l2_hits.len(), 2);
    }

    #[test]
    fn only_the_current_engines_searches_reach_either_cache() {
        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let other = eval(START_FEN, 30, 3, Some(Backend::Desktop));
        let fresh = eval(
            "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",
            18,
            3,
            Some(Backend::Desktop),
        );
        let fens = [other.fen.clone(), fresh.fen.clone()];
        cache.record(&archive, "A", std::slice::from_ref(&other), [0], 3);
        cache.record(&archive, "B", &[other.clone(), fresh.clone()], [1], 3);
        for reader in [cache, LocalEvalCache::new()] {
            assert_eq!(
                reader.lookup(&archive, "A", &fens, 12, 3),
                std::slice::from_ref(&other)
            );
            assert_eq!(
                reader.lookup(&archive, "B", &fens, 12, 3),
                std::slice::from_ref(&fresh)
            );
        }
    }

    #[test]
    fn cloud_evals_are_not_stored_in_the_local_cache() {
        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let positions = vec![START_FEN.to_string()];
        let cloud = vec![eval(START_FEN, 40, 3, Some(Backend::Lichess))];

        cache.record(&archive, "sf:18:hash1", &cloud, [0], 3);
        assert!(
            cache
                .lookup(&archive, "sf:18:hash1", &positions, 12, 1)
                .is_empty()
        );
    }

    #[test]
    fn late_plies_stay_in_memory_without_persisting_to_sqlite() {
        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let fen = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 40";
        let mut evals: Vec<PositionEval> = (0..=L2_MAX_PLY)
            .map(|_| PositionEval {
                fen: START_FEN.to_string(),
                depth: 0,
                lines: Vec::new(),
                source: Some(Backend::Desktop),
                search_ms: None,
            })
            .collect();
        evals.push(eval(fen, 18, 2, Some(Backend::Desktop)));

        cache.record(&archive, "sf:18:hash1", &evals, 0..evals.len(), 2);

        // Present in L1 memory.
        let positions = vec![fen.to_string()];
        assert_eq!(
            cache
                .lookup(&archive, "sf:18:hash1", &positions, 18, 2)
                .len(),
            1
        );
        // Not written to L2 SQLite.
        let fresh = LocalEvalCache::new();
        assert!(
            fresh
                .lookup(&archive, "sf:18:hash1", &positions, 18, 2)
                .is_empty()
        );
    }

    #[test]
    fn matches_transposed_move_counters_to_the_requested_fen() {
        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let recorded_fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        let queried_fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 2 3";
        cache.record(
            &archive,
            "sf:18:hash1",
            &[eval(recorded_fen, 18, 3, Some(Backend::Desktop))],
            [0],
            3,
        );
        let hits = cache.lookup(&archive, "sf:18:hash1", &[queried_fen.to_string()], 18, 3);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].fen, queried_fen);
    }

    #[test]
    fn timed_cache_lookup_checks_search_ms_and_loads_legacy_entries() {
        let legacy: CachedLocalEval = serde_json::from_str(
            r#"{"depth":18,"multipv":3,"lines":[{"uci":"e2e4","score":{"kind":"cp","value":20},"pv":["e2e4"],"depth":18}]}"#,
        )
        .unwrap();
        assert_eq!(legacy.search_ms, None);

        let (_dir, archive) = temp_archive();
        let cache = LocalEvalCache::new();
        let mut timed_eval = eval(START_FEN, 14, 3, Some(Backend::Desktop));
        timed_eval.search_ms = Some(2_000);
        cache.record(&archive, "sf:18:hash1", &[timed_eval], [0], 3);

        let short = SearchLimit::TimeWithMinDepth {
            ms: 500,
            min_depth: 12,
        };
        let same = SearchLimit::TimeWithMinDepth {
            ms: 2_000,
            min_depth: 12,
        };
        let longer = SearchLimit::TimeWithMinDepth {
            ms: 8_000,
            min_depth: 12,
        };
        assert_eq!(
            cache
                .lookup_for_limit(&archive, "sf:18:hash1", &[START_FEN.to_string()], short, 3)
                .len(),
            1
        );
        assert_eq!(
            cache
                .lookup_for_limit(&archive, "sf:18:hash1", &[START_FEN.to_string()], same, 3)
                .len(),
            1
        );
        assert!(
            cache
                .lookup_for_limit(&archive, "sf:18:hash1", &[START_FEN.to_string()], longer, 3)
                .is_empty()
        );
    }
}
