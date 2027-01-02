//! Opt-in Lichess and chessdb.cn cloud evaluations, wired into the analysis queue.
//!
//! The queue's worker asks this module for seed evals before it runs a game's passes
//! ([`crate::queue`]). Everything that talks to the providers lives in `openply-cloud`; this module
//! is the app's half: where the answers are cached (the archive's position-level cache), which
//! positions are worth asking about, and the process-wide seeder that keeps one request in flight.
//!
//! Nothing happens unless `cloud.lichess_evals` or `cloud.cdb_evals` is on. When either is on, the
//! only thing that leaves the machine is the FEN of a position the local engine was about to search.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use openply_cloud::{
    CachedEntry, CdbClient, CloudClient, CloudSeeder, EvalCache, SeedPolicy, SeedStats,
};
use openply_core::archive::Archive;
use openply_core::{Game, PositionEval};
use openply_engine::analyze::game_positions;
use openply_engine::timed::{merge_eval_preserving_depth, satisfies_limit_eval};

use crate::settings::Settings;

/// The archive-backed cache of cloud answers.
pub struct ArchiveCache {
    archive: Arc<Mutex<Archive>>,
    namespace: &'static str,
}

impl ArchiveCache {
    pub fn new(archive: Arc<Mutex<Archive>>) -> ArchiveCache {
        ArchiveCache {
            archive,
            namespace: "",
        }
    }

    pub fn cdb(archive: Arc<Mutex<Archive>>) -> ArchiveCache {
        ArchiveCache {
            archive,
            namespace: "chessdb.cn:",
        }
    }

    fn key(&self, fen: &str) -> String {
        format!("{}{fen}", self.namespace)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Archive> {
        self.archive
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl EvalCache for ArchiveCache {
    fn get(&self, fen: &str) -> Option<CachedEntry> {
        match self.lock().get_cached_position(&self.key(fen)) {
            Ok(Some(value)) => serde_json::from_value(value).ok(),
            Ok(None) => None,
            Err(error) => {
                tracing::debug!(%error, "could not read a cached cloud eval");
                None
            }
        }
    }

    fn put(&self, fen: &str, entry: &CachedEntry) {
        let Ok(value) = serde_json::to_value(entry) else {
            return;
        };
        if let Err(error) = self.lock().put_cached_position(&self.key(fen), &value) {
            tracing::debug!(%error, "could not cache a cloud eval");
        }
    }
}

fn seeder() -> &'static CloudSeeder {
    static SEEDER: OnceLock<CloudSeeder> = OnceLock::new();
    SEEDER.get_or_init(|| CloudSeeder::new(CloudClient::new()))
}

/// Return the visible review position independently of the local analysis queue.
pub async fn review_position(archive: &Arc<Mutex<Archive>>, fen: &str) -> Option<PositionEval> {
    let cache = ArchiveCache::new(archive.clone());
    let now = crate::now_ms();
    let width = seeder().policy().multipv;
    if let Some(entry) = cache.get(fen).filter(|entry| entry.answers(now)) {
        return entry.seed(fen, width, 0);
    }
    seeder().seed(&[fen.to_owned()], &cache, now).await;
    cache.get(fen)?.seed(fen, width, 0)
}

#[cfg(test)]
pub(crate) async fn hold_cdb_seeder() -> tokio::sync::MutexGuard<'static, CloudSeeder> {
    cdb_seeder().lock().await
}

fn cdb_seeder() -> &'static tokio::sync::Mutex<CloudSeeder> {
    static SEEDER: OnceLock<tokio::sync::Mutex<CloudSeeder>> = OnceLock::new();
    SEEDER.get_or_init(|| {
        tokio::sync::Mutex::new(
            CloudSeeder::new(CdbClient::new()).with_policy(SeedPolicy::default()),
        )
    })
}

/// Read already-cached cloud evaluations for `game` from SQLite `position_cache` without making
/// any HTTP calls or touching [`CloudSeeder::lookup_gate`].
///
/// Queries both `""` (Lichess) and `"chessdb.cn:"` namespaces according to
/// `settings.cloud_evals_enabled()` and `settings.cdb_evals_enabled()`, honoring
/// `entry.answers(now)` and non-empty `lines`, and returning nothing for screenshot/local-only
/// games (or unreadable provenance).
pub fn cached_for_game(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    settings: &Settings,
) -> Vec<PositionEval> {
    if !settings.cloud_evals_enabled() && !settings.cdb_evals_enabled() {
        return Vec::new();
    }
    let Ok(positions) = game_positions(game) else {
        return Vec::new();
    };
    cached_for_positions_at(archive, game, &positions, settings, crate::now_ms())
        .into_iter()
        .map(|(eval, _)| eval)
        .collect()
}

/// [`cached_for_game`] reusing already-computed `positions`, returning each position eval with
/// the [`openply_core::Backend`] matching whichever `position_cache` prefix (`""` vs
/// `"chessdb.cn:"`) answered it.
pub(crate) fn cached_for_positions_with_sources(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    positions: &[String],
    settings: &Settings,
) -> Vec<(PositionEval, openply_core::Backend)> {
    cached_for_positions_at(archive, game, positions, settings, crate::now_ms())
}

fn cached_for_positions_at(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    positions: &[String],
    settings: &Settings,
    now_ms: i64,
) -> Vec<(PositionEval, openply_core::Backend)> {
    if positions.is_empty() || (!settings.cloud_evals_enabled() && !settings.cdb_evals_enabled()) {
        return Vec::new();
    }
    let (local_only, loaded) = {
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        if !matches!(archive.is_local_only(game), Ok(false)) {
            (true, HashMap::new())
        } else {
            let mut keys = Vec::new();
            if settings.cloud_evals_enabled() {
                keys.extend(positions.iter().cloned());
            }
            if settings.cdb_evals_enabled() {
                keys.extend(positions.iter().map(|fen| format!("chessdb.cn:{fen}")));
            }
            keys.sort();
            keys.dedup();
            let loaded = archive.get_cached_positions(&keys).unwrap_or_default();
            (false, loaded)
        }
    };
    if local_only || loaded.is_empty() {
        return Vec::new();
    }

    let width = SeedPolicy::default().multipv;
    let mut out = Vec::new();
    for fen in positions {
        let mut found: Option<(PositionEval, openply_core::Backend)> = None;
        if settings.cloud_evals_enabled()
            && let Some(raw) = loaded.get(fen)
            && let Ok(entry) = serde_json::from_value::<CachedEntry>(raw.clone())
            && entry.answers(now_ms)
            && let Some(mut eval) = entry.seed(fen, width, 0)
            && !eval.lines.is_empty()
        {
            eval.source = Some(openply_core::Backend::Lichess);
            found = Some((eval, openply_core::Backend::Lichess));
        }
        if found.is_none()
            && settings.cdb_evals_enabled()
            && let Some(raw) = loaded.get(&format!("chessdb.cn:{fen}"))
            && let Ok(entry) = serde_json::from_value::<CachedEntry>(raw.clone())
            && entry.answers(now_ms)
            && let Some(mut eval) = entry.seed(fen, width, 0)
            && !eval.lines.is_empty()
        {
            eval.source = Some(openply_core::Backend::Cdb);
            found = Some((eval, openply_core::Backend::Cdb));
        }
        if let Some(pair) = found {
            out.push(pair);
        }
    }
    out
}

/// Seed evals for one game from Lichess first, then chessdb.cn for positions Lichess did not fill.
///
/// Returns an empty vector when both settings are off, when every position is already analysed to
/// the deepest pass, or when lookups were skipped (a 429 pause, a network error, an engine-less
/// setup). Never fails: a game without cloud evals is analysed locally, exactly as before.
pub async fn seed_for_game(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    settings: &Settings,
) -> Vec<PositionEval> {
    if !settings.cloud_evals_enabled() && !settings.cdb_evals_enabled() {
        return Vec::new();
    }
    let Ok(positions) = game_positions(game) else {
        // An unplayable game: the runner reports it, there is nothing to seed.
        return Vec::new();
    };
    let stored = {
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        archive
            .get_evals(&game.id, None)
            .ok()
            .flatten()
            .map(|evals| evals.positions)
            .unwrap_or_default()
    };
    seed_for_game_with_positions(archive, game, &positions, &stored, settings).await
}

/// [`seed_for_game`] reusing already-computed `positions` and already-loaded `stored` evals.
pub async fn seed_for_game_with_positions(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    positions: &[String],
    stored: &[PositionEval],
    settings: &Settings,
) -> Vec<PositionEval> {
    if !settings.cloud_evals_enabled() && !settings.cdb_evals_enabled() {
        return Vec::new();
    }
    // Screenshot games are analysed here only. So is a game whose provenance cannot be read.
    let local_only = archive
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_local_only(game);
    if !matches!(local_only, Ok(false)) {
        return Vec::new();
    }
    let last_limit = settings.passes().pop().map(|pass| pass.limit);
    // Positions the local engine still has to search. `game_positions` and the stored evals both
    // come from the same FEN writer, so the strings compare directly.
    let covered: HashSet<&str> = stored
        .iter()
        .filter(|eval| last_limit.is_some_and(|limit| satisfies_limit_eval(limit, eval)))
        .map(|eval| eval.fen.as_str())
        .collect();
    let missing: Vec<String> = positions
        .iter()
        .filter(|fen| !covered.contains(fen.as_str()))
        .cloned()
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }

    let mut seeded = Vec::new();
    if settings.cloud_evals_enabled() {
        let cache = ArchiveCache::new(archive.clone());
        let (evals, stats) = seeder().seed(&missing, &cache, crate::now_ms()).await;
        log_stats(game, "lichess", &stats, evals.len(), missing.len());
        seeded.extend(evals);
    }
    if settings.cdb_evals_enabled() {
        let found: HashSet<String> = seeded
            .iter()
            .map(|eval: &PositionEval| eval.fen.clone())
            .collect();
        let remaining: Vec<String> = missing
            .iter()
            .filter(|fen| !found.contains(*fen))
            .cloned()
            .collect();
        if !remaining.is_empty() {
            let cache = ArchiveCache::cdb(archive.clone());
            let seeder = cdb_seeder().lock().await;
            let (evals, stats) = seeder.seed(&remaining, &cache, crate::now_ms()).await;
            log_stats(game, "chessdb.cn", &stats, evals.len(), remaining.len());
            seeded.extend(evals);
        }
    }
    seeded
}

fn log_stats(game: &Game, provider: &str, stats: &SeedStats, seeded: usize, missing: usize) {
    if stats.asked == 0 && stats.cached == 0 {
        return;
    }
    tracing::info!(
        game = %game.id,
        provider,
        missing,
        asked = stats.asked,
        hits = stats.hits,
        misses = stats.misses,
        cached = stats.cached,
        seeded,
        stopped_early = stats.stopped_early,
        "cloud evals seeded"
    );
}

/// Merge additional seed evals into a game's seed, keeping the strongest eval for each FEN.
///
/// A score-only imported server annotation (`uci == ""`) never displaces a real engine or cloud
/// evaluation with moves: it would hide work the local engine already did, and every request would
/// do it again. Otherwise the deeper one wins, as in [`merge_eval_preserving_depth`].
pub fn merge_seed(seed: Vec<PositionEval>, cloud: Vec<PositionEval>) -> Vec<PositionEval> {
    if cloud.is_empty() {
        return seed;
    }
    let mut by_fen: HashMap<String, PositionEval> = HashMap::new();
    for eval in seed.into_iter().chain(cloud) {
        match by_fen.get_mut(&eval.fen) {
            Some(existing) => merge_seed_position(existing, eval),
            None => {
                by_fen.insert(eval.fen.clone(), eval);
            }
        }
    }
    let mut merged: Vec<PositionEval> = by_fen.into_values().collect();
    merged.sort_by_key(|eval| (eval.depth, eval.search_ms.unwrap_or(0)));
    merged
}

fn has_real_pv(eval: &PositionEval) -> bool {
    eval.lines.iter().any(|line| !line.uci.is_empty())
}

fn merge_seed_position(existing: &mut PositionEval, candidate: PositionEval) {
    *existing = match (has_real_pv(existing), has_real_pv(&candidate)) {
        (true, false) => return,
        (false, true) => candidate,
        _ => merge_eval_preserving_depth(Some(existing), candidate, 1),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{Line, Score};

    fn eval(fen: &str, depth: u16) -> PositionEval {
        PositionEval {
            fen: fen.to_string(),
            depth,
            lines: vec![Line {
                uci: "e2e4".to_string(),
                score: Score::Cp(10),
                pv: vec!["e2e4".to_string()],
                depth,
                nodes: None,
            }],
            source: None,
            search_ms: None,
        }
    }

    fn settings(cloud: bool, deepest: u16) -> Settings {
        Settings {
            cloud_evals: Some(cloud),
            engine_depths: Some(crate::settings::EngineDepths {
                fast: 12,
                deep: 18,
                maximum: deepest,
            }),
            ..Settings::default()
        }
    }

    #[test]
    fn the_deepest_pass_is_the_last_configured_depth() {
        use openply_engine::process::SearchLimit;
        assert_eq!(
            Settings::default().passes().last().map(|p| p.limit),
            Some(SearchLimit::Depth(24))
        );
        assert_eq!(
            settings(true, 20).passes().last().map(|p| p.limit),
            Some(SearchLimit::Depth(20))
        );
    }

    #[test]
    fn merging_lets_the_deeper_eval_of_a_position_win() {
        let stored = vec![eval("a", 18), eval("b", 12)];
        let cloud = vec![eval("a", 60), eval("c", 45)];
        let merged = merge_seed(stored, cloud);
        let last_a = merged.iter().rev().find(|eval| eval.fen == "a").unwrap();
        assert_eq!(
            last_a.depth, 60,
            "the cloud eval is deeper than the stored one"
        );
        assert_eq!(merged.len(), 3);
        assert_eq!(merged.first().unwrap().depth, 12, "shallowest first");
        assert_eq!(merged.last().unwrap().depth, 60);
    }

    #[test]
    fn score_only_server_eval_never_displaces_stored_timed_eval() {
        let timed = PositionEval {
            fen: "pos".to_string(),
            depth: 15,
            lines: vec![
                Line {
                    uci: "e2e4".to_string(),
                    score: Score::Cp(15),
                    pv: vec!["e2e4".to_string()],
                    depth: 15,
                    nodes: None,
                },
                Line {
                    uci: "d2d4".to_string(),
                    score: Score::Cp(10),
                    pv: vec!["d2d4".to_string()],
                    depth: 15,
                    nodes: None,
                },
                Line {
                    uci: "c2c4".to_string(),
                    score: Score::Cp(5),
                    pv: vec!["c2c4".to_string()],
                    depth: 15,
                    nodes: None,
                },
            ],
            source: Some(openply_core::Backend::Desktop),
            search_ms: Some(8_000),
        };
        let server = PositionEval {
            fen: "pos".to_string(),
            depth: 18,
            lines: vec![Line {
                uci: String::new(),
                score: Score::Cp(12),
                pv: Vec::new(),
                depth: 18,
                nodes: None,
            }],
            source: Some(openply_core::Backend::Cloud),
            search_ms: None,
        };
        let merged = merge_seed(vec![timed.clone()], vec![server]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].depth, 15);
        assert_eq!(merged[0].lines.len(), 3);
        assert_eq!(merged[0].search_ms, Some(8_000));
    }

    #[test]
    fn a_deeper_untimed_seed_replaces_a_timed_one_and_keeps_its_time() {
        let mut timed = eval("pos", 12);
        timed.search_ms = Some(500);
        let merged = merge_seed(vec![timed], vec![eval("pos", 24)]);
        assert_eq!(merged.len(), 1);
        assert_eq!((merged[0].depth, merged[0].search_ms), (24, Some(500)));
    }

    #[test]
    fn merging_keeps_a_deeper_stored_eval() {
        let stored = vec![eval("a", 24)];
        let cloud = vec![eval("a", 18)];
        let merged = merge_seed(stored, cloud);
        assert_eq!(merged.last().unwrap().depth, 24);
    }

    #[test]
    fn merging_without_cloud_evals_changes_nothing() {
        let stored = vec![eval("a", 18)];
        assert_eq!(merge_seed(stored.clone(), Vec::new()), stored);
    }

    #[test]
    fn the_archive_cache_round_trips_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("openply.sqlite")).unwrap(),
        ));
        let cache = ArchiveCache::new(archive.clone());
        assert!(cache.get("fen-a").is_none());

        let entry = CachedEntry::miss(1_000);
        cache.put("fen-a", &entry);
        assert_eq!(cache.get("fen-a"), Some(entry));

        // The entry is in the archive's position cache, so it survives a reopen.
        let path = dir.path().join("openply.sqlite");
        drop(cache);
        drop(archive);
        let reopened = Archive::open(&path).unwrap();
        let stored = reopened.get_cached_position("fen-a").unwrap();
        assert!(stored.is_some());
        assert!(
            reopened
                .get_setting("cloud.eval.v1.fen-a")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn cdb_and_lichess_cache_entries_never_overwrite_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("openply.sqlite")).unwrap(),
        ));
        let lichess = ArchiveCache::new(archive.clone());
        let cdb = ArchiveCache::cdb(archive);
        let entry = CachedEntry::miss(1_000);

        cdb.put("fen-a", &entry);

        assert_eq!(cdb.get("fen-a"), Some(entry));
        assert!(lichess.get("fen-a").is_none());
    }

    #[tokio::test]
    async fn seeding_is_off_unless_the_setting_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("openply.sqlite")).unwrap(),
        ));
        let game = crate::testing::analysed_fixture().0;
        let seeded = seed_for_game(&archive, &game, &settings(false, 24)).await;
        assert!(seeded.is_empty(), "no lookups without the opt-in");
    }

    fn hit_entry(fen: &str, uci: &str, depth: u32, fetched_at_ms: i64) -> CachedEntry {
        use openply_cloud::{CloudEval, CloudPv};
        CachedEntry::hit(
            CloudEval {
                fen: fen.to_string(),
                knodes: 100,
                depth,
                pvs: vec![CloudPv {
                    moves: uci.to_string(),
                    cp: Some(15),
                    mate: None,
                }],
                source: None,
            },
            fetched_at_ms,
        )
    }

    #[test]
    fn cached_for_game_reads_lichess_and_cdb_without_http_and_honors_opt_in_and_local_only() {
        use openply_cloud::{CloudEval, CloudPv};
        use openply_core::archive::mark_pgn_local_only;
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("openply.sqlite")).unwrap(),
        ));
        let game = crate::testing::analysed_fixture().0;
        let fens = game_positions(&game).unwrap();

        let lichess_cache = ArchiveCache::new(archive.clone());
        let cdb_cache = ArchiveCache::cdb(archive.clone());

        // Position 0: Lichess hit. Position 1: Lichess miss + CDB hit.
        // Position 2: Lichess hit with empty pvs (must be skipped).
        // Position 3: CDB hit only.
        lichess_cache.put(&fens[0], &hit_entry(&fens[0], "f2f3", 60, 1_000));
        lichess_cache.put(&fens[1], &CachedEntry::miss(1_000));
        cdb_cache.put(&fens[1], &hit_entry(&fens[1], "e7e5", 30, 1_000));
        lichess_cache.put(
            &fens[2],
            &CachedEntry::hit(
                CloudEval {
                    fen: fens[2].clone(),
                    knodes: 1,
                    depth: 40,
                    pvs: vec![CloudPv {
                        moves: String::new(),
                        cp: Some(0),
                        mate: None,
                    }],
                    source: None,
                },
                1_000,
            ),
        );
        cdb_cache.put(&fens[3], &hit_entry(&fens[3], "d8h4", 28, 1_000));

        // Opt-out: both off -> empty.
        assert!(cached_for_game(&archive, &game, &Settings::default()).is_empty());

        // Only Lichess enabled -> only position 0 (position 2 has empty lines).
        let lichess_only = cached_for_game(&archive, &game, &settings(true, 24));
        assert_eq!(lichess_only.len(), 1);
        assert_eq!(lichess_only[0].fen, fens[0]);

        // Only CDB enabled -> positions 1 and 3.
        let cdb_only_settings = Settings {
            cloud_cdb_evals: Some(true),
            ..Settings::default()
        };
        let cdb_only = cached_for_game(&archive, &game, &cdb_only_settings);
        assert_eq!(cdb_only.len(), 2);
        assert_eq!(cdb_only[0].fen, fens[1]);
        assert_eq!(cdb_only[1].fen, fens[3]);

        // Both enabled -> positions 0 (Lichess), 1 (CDB fallback after Lichess miss), 3 (CDB).
        let both_settings = Settings {
            cloud_evals: Some(true),
            cloud_cdb_evals: Some(true),
            ..Settings::default()
        };
        let both = cached_for_game(&archive, &game, &both_settings);
        assert_eq!(
            both.iter().map(|e| e.fen.as_str()).collect::<Vec<_>>(),
            vec![fens[0].as_str(), fens[1].as_str(), fens[3].as_str()]
        );

        // Local-only game -> returns nothing even when both cloud settings are enabled.
        let mut local_game = game.clone();
        local_game.pgn = mark_pgn_local_only(&local_game.pgn);
        assert!(cached_for_game(&archive, &local_game, &both_settings).is_empty());
    }
}
