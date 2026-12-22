//! Opt-in Lichess and chessdb.cn cloud evaluations, wired into the analysis queue.
//!
//! The queue's worker asks this module for seed evals before it runs a game's passes
//! ([`crate::queue`]). Everything that talks to the providers lives in `openply-cloud`; this module
//! is the app's half: where the answers are cached (the archive's position-level cache), which
//! positions are worth asking about, and the process-wide seeder that keeps one request in flight.
//!
//! Nothing happens unless `cloud.lichess_evals` or `cloud.cdb_evals` is on. When either is on, the
//! only thing that leaves the machine is the FEN of a position the local engine was about to search.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use openply_cloud::{
    CachedEntry, CdbClient, CloudClient, CloudSeeder, EvalCache, SeedPolicy, SeedStats,
};
use openply_core::archive::Archive;
use openply_core::{Game, PositionEval};
use openply_engine::analyze::game_positions;
use openply_engine::process::SearchLimit;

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

fn cdb_seeder() -> &'static tokio::sync::Mutex<CloudSeeder> {
    static SEEDER: OnceLock<tokio::sync::Mutex<CloudSeeder>> = OnceLock::new();
    SEEDER.get_or_init(|| {
        tokio::sync::Mutex::new(
            CloudSeeder::new(CdbClient::new()).with_policy(SeedPolicy::default()),
        )
    })
}

/// The depth of the deepest pass: a position already analysed to it needs no seed at all.
fn deepest_pass(settings: &Settings) -> u16 {
    settings
        .passes()
        .iter()
        .filter_map(|pass| match pass.limit {
            SearchLimit::Depth(depth) => Some(depth),
            _ => None,
        })
        .max()
        .unwrap_or(0)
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
    let deepest = deepest_pass(settings);
    // Positions the local engine still has to search. `game_positions` and the stored evals both
    // come from the same FEN writer, so the strings compare directly.
    let covered: HashSet<&str> = stored
        .iter()
        .filter(|eval| eval.depth >= deepest)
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

/// Merge cloud evals into a game's seed, keeping the deeper eval for a position.
///
/// The runner seeds a position from the last eval in the slice that matches its FEN, so the list is
/// sorted shallowest first and the deepest eval of each position wins.
pub fn merge_seed(mut seed: Vec<PositionEval>, cloud: Vec<PositionEval>) -> Vec<PositionEval> {
    if cloud.is_empty() {
        return seed;
    }
    seed.extend(cloud);
    seed.sort_by_key(|eval| eval.depth);
    seed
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
        assert_eq!(deepest_pass(&Settings::default()), 24);
        assert_eq!(deepest_pass(&settings(true, 20)), 20);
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
        assert_eq!(merged.len(), 4);
        assert_eq!(merged.first().unwrap().depth, 12, "shallowest first");
        assert_eq!(merged.last().unwrap().depth, 60);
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
}
