//! Measure the cloud seed on a real archive: how many of a game's positions Lichess already has,
//! and what the lookups cost.
//!
//! ```text
//! OPENPLY_MEASURE_DB=<copy of archive.sqlite> \
//! OPENPLY_MEASURE_GAMES=20 \
//! OPENPLY_MEASURE_OUT=measure.json \
//! cargo run -p openply-cloud --example measure_archive
//! ```
//!
//! It uses the real client (one request a second, the app's User-Agent) and the real seeding walk;
//! the answers go into the archive's own key/value store under the same keys the app uses, so a
//! second run of the same command shows the cached cost instead of the first-run cost.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use openply_cloud::{CachedEntry, CloudClient, CloudSeeder, EvalCache, SeedPolicy};
use openply_core::GameId;
use openply_core::archive::{Archive, GameQuery};
use openply_engine::analyze::game_positions;

/// Same key prefix as `apps/openply/src-tauri/src/cloud.rs`.
const CACHE_KEY_PREFIX: &str = "cloud.eval.v1.";

struct ArchiveCache {
    archive: Arc<Mutex<Archive>>,
}

impl EvalCache for ArchiveCache {
    fn get(&self, fen: &str) -> Option<CachedEntry> {
        let archive = self.archive.lock().unwrap();
        let value = archive
            .get_setting(&format!("{CACHE_KEY_PREFIX}{fen}"))
            .ok()
            .flatten()?;
        serde_json::from_value(value).ok()
    }

    fn put(&self, fen: &str, entry: &CachedEntry) {
        let value = serde_json::to_value(entry).unwrap();
        let archive = self.archive.lock().unwrap();
        archive
            .set_setting(&format!("{CACHE_KEY_PREFIX}{fen}"), &value)
            .ok();
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let db = env("OPENPLY_MEASURE_DB").expect("OPENPLY_MEASURE_DB is the archive to measure");
    let games: u32 = env("OPENPLY_MEASURE_GAMES")
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let out = env("OPENPLY_MEASURE_OUT").map(PathBuf::from);

    let archive = Arc::new(Mutex::new(
        Archive::open(&PathBuf::from(&db)).expect("open archive"),
    ));
    let summaries = {
        let archive = archive.lock().unwrap();
        archive
            .list_games(&GameQuery {
                limit: Some(games),
                ..GameQuery::default()
            })
            .expect("list games")
    };
    println!("measuring {} games from {db}", summaries.len());

    let seeder = CloudSeeder::new(CloudClient::new()).with_policy(SeedPolicy::default());
    let cache = ArchiveCache {
        archive: Arc::clone(&archive),
    };

    let mut report = Vec::new();
    let mut total_positions = 0usize;
    let mut total_hits = 0usize;
    let mut total_asked = 0usize;
    let started = Instant::now();

    for summary in &summaries {
        let game = {
            let archive = archive.lock().unwrap();
            archive
                .get_game(&GameId(summary.id.0.clone()))
                .expect("read game")
                .expect("game is there")
        };
        let positions = game_positions(&game).expect("the game is playable");
        let walk_started = Instant::now();
        let (evals, stats) = seeder.seed(&positions, &cache, 0).await;
        let elapsed_ms = walk_started.elapsed().as_millis();
        total_positions += positions.len();
        total_hits += evals.len();
        total_asked += stats.asked;
        println!(
            "{} plies={} asked={} hits={} misses={} cached={} seeded={} depth={:?} {} ms",
            game.id.0,
            positions.len(),
            stats.asked,
            stats.hits,
            stats.misses,
            stats.cached,
            stats.evals,
            evals.iter().map(|eval| eval.depth).collect::<Vec<_>>(),
            elapsed_ms
        );
        report.push(serde_json::json!({
            "game": game.id.0,
            "positions": positions.len(),
            "asked": stats.asked,
            "hits": stats.hits,
            "misses": stats.misses,
            "cached": stats.cached,
            "seeded": stats.evals,
            "depths": evals.iter().map(|eval| eval.depth).collect::<Vec<_>>(),
            "fens": evals.iter().map(|eval| eval.fen.clone()).collect::<Vec<_>>(),
            "allFens": positions,
            "elapsedMs": elapsed_ms,
        }));
    }

    let summary = serde_json::json!({
        "games": summaries.len(),
        "positions": total_positions,
        "hits": total_hits,
        "asked": total_asked,
        "hitFraction": total_hits as f64 / total_positions.max(1) as f64,
        "elapsedMs": started.elapsed().as_millis(),
        "policy": {
            "multipv": SeedPolicy::default().multipv,
            "minDepth": SeedPolicy::default().min_depth,
            "maxLookups": SeedPolicy::default().max_lookups,
        },
        "gamesDetail": report,
    });
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
    if let Some(path) = out {
        std::fs::write(path, serde_json::to_string_pretty(&summary).unwrap())
            .expect("write report");
    }
}
