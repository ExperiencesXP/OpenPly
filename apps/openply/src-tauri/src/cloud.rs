//! Opt-in Lichess cloud evaluations, wired into the analysis queue.
//!
//! The queue's worker asks this module for seed evals before it runs a game's passes
//! ([`crate::queue`]). Everything that talks to lichess.org lives in `openply-cloud`; this module
//! is the app's half: where the answers are cached (the archive's key/value store), which positions
//! are worth asking about, and the process-wide seeder that keeps one request in flight.
//!
//! Nothing happens unless `cloud.lichess_evals` is on. When it is on, the only thing that leaves the
//! machine is the FEN of a position the local engine was about to search anyway.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use openply_cloud::{CachedEntry, CloudClient, CloudSeeder, EvalCache, SeedPolicy, SeedStats};
use openply_core::archive::Archive;
use openply_core::{Game, PositionEval};
use openply_engine::analyze::game_positions;
use openply_engine::process::SearchLimit;

use crate::settings::Settings;

/// Key prefix for one cached position in the archive's settings table.
///
/// The archive has no position-level eval table (its `evals` table is keyed by game), and
/// `crates/openply-core` is not this lane's to change, so the cache lives in the existing
/// key/value store: one row per position, keyed by its FEN. See the lane report for the table this
/// should become.
pub const CACHE_KEY_PREFIX: &str = "cloud.eval.v1.";

/// The archive-backed cache of cloud answers.
pub struct ArchiveCache {
    archive: Arc<Mutex<Archive>>,
}

impl ArchiveCache {
    pub fn new(archive: Arc<Mutex<Archive>>) -> ArchiveCache {
        ArchiveCache { archive }
    }

    fn key(fen: &str) -> String {
        format!("{CACHE_KEY_PREFIX}{fen}")
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Archive> {
        self.archive
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl EvalCache for ArchiveCache {
    fn get(&self, fen: &str) -> Option<CachedEntry> {
        match self.lock().get_setting(&Self::key(fen)) {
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
        if let Err(error) = self.lock().set_setting(&Self::key(fen), &value) {
            tracing::debug!(%error, "could not cache a cloud eval");
        }
    }
}

fn seeder() -> &'static tokio::sync::Mutex<CloudSeeder> {
    static SEEDER: OnceLock<tokio::sync::Mutex<CloudSeeder>> = OnceLock::new();
    SEEDER.get_or_init(|| {
        tokio::sync::Mutex::new(
            CloudSeeder::new(CloudClient::new()).with_policy(SeedPolicy::default()),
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

/// Seed evals for one game from Lichess's cloud database.
///
/// Returns an empty vector when the setting is off, when every position is already analysed to the
/// deepest pass, or when the lookups were skipped (a 429 pause, a network error, an engine-less
/// setup). Never fails: a game without cloud evals is analysed locally, exactly as before.
pub async fn seed_for_game(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    settings: &Settings,
) -> Vec<PositionEval> {
    if !settings.cloud_evals_enabled() {
        return Vec::new();
    }
    let Ok(positions) = game_positions(game) else {
        // An unplayable game: the runner reports it, there is nothing to seed.
        return Vec::new();
    };
    let deepest = deepest_pass(settings);
    let stored = {
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        archive
            .get_evals(&game.id, None)
            .ok()
            .flatten()
            .map(|evals| evals.positions)
            .unwrap_or_default()
    };
    // Positions the local engine still has to search. `game_positions` and the stored evals both
    // come from the same FEN writer, so the strings compare directly.
    let covered: HashSet<String> = stored
        .iter()
        .filter(|eval| eval.depth >= deepest)
        .map(|eval| eval.fen.clone())
        .collect();
    let missing: Vec<String> = positions
        .into_iter()
        .filter(|fen| !covered.contains(fen))
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }

    let cache = ArchiveCache::new(archive.clone());
    let seeder = seeder().lock().await;
    let (evals, stats) = seeder.seed(&missing, &cache, crate::now_ms()).await;
    log_stats(game, &stats, evals.len(), missing.len());
    evals
}

fn log_stats(game: &Game, stats: &SeedStats, seeded: usize, missing: usize) {
    if stats.asked == 0 && stats.cached == 0 {
        return;
    }
    tracing::info!(
        game = %game.id,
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
    fn the_cache_keys_are_prefixed_and_unique_per_position() {
        assert_eq!(
            ArchiveCache::key("8/8/8/8/8/8/8/K6k w - - 0 1"),
            "cloud.eval.v1.8/8/8/8/8/8/8/K6k w - - 0 1"
        );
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

        // The entry is one row in the archive's settings table, so it survives a reopen.
        let path = dir.path().join("openply.sqlite");
        drop(cache);
        drop(archive);
        let reopened = Archive::open(&path).unwrap();
        let stored = reopened.get_setting(&ArchiveCache::key("fen-a")).unwrap();
        assert!(stored.is_some());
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
