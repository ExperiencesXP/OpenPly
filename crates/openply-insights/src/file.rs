//! Desktop reader. The archive is already open and migrated by the app. Each worker uses
//! its own read-only connection so even the revision scan never holds the app archive mutex.

use crate::cache::{FactsKey, Listed, MAX_REPORTS};
use crate::{CacheStats, GameFacts, InsightsFilter, InsightsReport, Meta, compute, load};
use openply_core::archive::Archive;
use openply_core::{AccuracyMethod, GameId, Result};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Session {
    reader: Option<Connection>,
    version: Option<i64>,
    reports: VecDeque<(AccuracyMethod, InsightsReport)>,
    stats: CacheStats,
}

/// One per open archive. Serialise concurrent requests so the worker and memory limits
/// apply to the whole app, including background coach and training requests.
pub struct FileInsights {
    path: PathBuf,
    session: Mutex<Session>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl FileInsights {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            session: Mutex::default(),
        }
    }

    fn sidecar(&self) -> PathBuf {
        let mut path = self.path.as_os_str().to_owned();
        path.push(".insights-cache");
        path.into()
    }

    pub fn stats(&self) -> CacheStats {
        lock(&self.session).stats
    }

    /// Call after committing a deletion and releasing the archive mutex. Waiting for
    /// any running report here prevents an in-flight worker reinserting deleted facts.
    pub fn forget(&self, ids: &[GameId]) {
        let mut session = lock(&self.session);
        session.reports.clear();
        let path = self.sidecar();
        if path.exists()
            && let Some(db) = Store::open(&path)
        {
            db.remove(ids.iter().map(GameId::as_str));
            db.commit();
        }
    }

    pub fn report(
        &self,
        filter: &InsightsFilter,
        method: AccuracyMethod,
        generated_at: i64,
        progress: impl FnMut(usize, usize) + Send,
    ) -> Result<InsightsReport> {
        let mut session = lock(&self.session);
        let Session {
            reader,
            version,
            reports,
            stats,
        } = &mut *session;
        if reader.is_none() {
            *reader = Some(Connection::open_with_flags(
                &self.path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?);
        }
        let reader = reader.as_ref().expect("reader just opened");
        let current = reader.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))?;
        // This connection never writes. Even owner changes, deletes and commits by
        // another process invalidate this shortcut. Never compare across restarts.
        if *version != Some(current) {
            reports.clear();
            *version = Some(current);
        }
        if let Some(i) = reports
            .iter()
            .position(|(m, r)| *m == method && r.filter == *filter)
            && let Some(entry) = reports.remove(i)
        {
            stats.report_hits += 1;
            let mut report = entry.1.clone();
            reports.push_back(entry);
            report.generated_at = generated_at;
            return Ok(report);
        }
        stats.report_misses += 1;
        // Revisions follow the JSON in each SQLite row. Map overflow pages only
        // during the scan, then release them before allocating per-game facts.
        let scan = Archive::open_read_only(&self.path, 512 * 1024 * 1024)?;
        let listed = load::list(&scan, filter, method)?;
        drop(scan);
        let db = Store::open(&self.sidecar());
        if listed.unfiltered
            && let Some(db) = &db
        {
            db.retain(&listed);
        }
        let games = self.materialise(&listed, method, db.as_ref(), stats, progress)?;
        if let Some(db) = db {
            db.commit();
        }
        let report = compute(
            games,
            filter,
            Meta {
                generated_at,
                archive_total: listed.archive_total,
                unattributed: listed.unattributed,
            },
        );
        if reports.len() == MAX_REPORTS {
            reports.pop_front();
        }
        reports.push_back((method, report.clone()));
        Ok(report)
    }

    fn materialise(
        &self,
        listed: &Listed,
        method: AccuracyMethod,
        db: Option<&Store>,
        stats: &mut CacheStats,
        progress: impl FnMut(usize, usize) + Send,
    ) -> Result<Vec<GameFacts>> {
        let total = listed.games.len();
        if total == 0 {
            return Ok(Vec::new());
        }
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .saturating_sub(1)
            .clamp(1, 4);
        let mut progress = progress;
        progress(0, total);
        // Avoid contending with the writer for guaranteed misses on the first run.
        let existing = db.filter(|db| db.has_facts());
        let counter = Mutex::new((0, Instant::now(), progress));
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            for chunk in listed.games.chunks(total.div_ceil(workers)) {
                let counter = &counter;
                jobs.push(scope.spawn(move || -> Result<_> {
                    let archive = Archive::open_read_only(&self.path, 0)?;
                    let mut games = Vec::with_capacity(chunk.len());
                    let mut hits = 0;
                    for (s, color, key) in chunk {
                        let id = s.id.as_str();
                        let cached = existing.zip(*key).and_then(|(db, key)| db.get(id, key));
                        let facts = if let Some(facts) = cached {
                            hits += 1;
                            facts
                        } else {
                            let facts = load::game_facts(&archive, s, *color, method)?;
                            if let Some((db, key)) = db.zip(*key) {
                                db.put(key, &facts);
                            }
                            facts
                        };
                        games.push(facts);
                        let mut guard = lock(counter);
                        let (done, last, notify) = &mut *guard;
                        *done += 1;
                        if *done == total || last.elapsed() >= Duration::from_millis(150) {
                            notify(*done, total);
                            *last = Instant::now();
                        }
                    }
                    Ok((games, hits))
                }));
            }
            let mut games = Vec::with_capacity(total);
            for job in jobs {
                let (chunk, hits) = job.join().expect("insights worker panicked")?;
                stats.facts_hits += hits;
                stats.facts_misses += chunk.len() as u64 - hits;
                games.extend(chunk);
            }
            Ok(games)
        })
    }
}

/// One row per game. JSON decoding and derivation run outside the database mutex.
/// Checksum the whole payload, including the key, so even valid-looking damaged
/// JSON is a miss. No cache I/O error can fail the underlying report.
struct Store(Mutex<Connection>);

impl Store {
    fn open(path: &Path) -> Option<Self> {
        match Self::connect(path) {
            Ok(store) => Some(store),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(
                    e.code,
                    rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
                ) =>
            {
                // Only discard the dedicated sidecar on definite corruption. A busy
                // database, failed permission check or disk error is just a miss.
                std::fs::remove_file(path).ok()?;
                Self::connect(path).ok()
            }
            Err(_) => None,
        }
    }

    fn connect(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::ZERO)?;
        // Never keep a rollback journal the size of the archive in memory.
        // The sidecar is disposable, so no sync is needed for durability.
        db.execute_batch(
            "PRAGMA trusted_schema=OFF;
             PRAGMA synchronous=OFF;
             PRAGMA secure_delete=ON;
             PRAGMA mmap_size=167772160;
             CREATE TABLE IF NOT EXISTS facts(
                 id TEXT PRIMARY KEY, payload BLOB NOT NULL, digest BLOB NOT NULL
             );
             BEGIN;",
        )?;
        Ok(Self(Mutex::new(db)))
    }

    fn has_facts(&self) -> bool {
        lock(&self.0)
            .query_row("SELECT EXISTS(SELECT 1 FROM facts)", [], |r| r.get(0))
            .unwrap_or(false)
    }

    fn get(&self, id: &str, key: FactsKey) -> Option<GameFacts> {
        let (payload, digest): (Vec<u8>, Vec<u8>) = lock(&self.0)
            .prepare_cached(
                "SELECT payload,digest FROM facts
                 WHERE id=?1 AND length(payload)<=4194304 AND length(digest)=32",
            )
            .ok()?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .ok()?;
        if Sha256::digest(&payload)[..] != digest {
            return None;
        }
        let (stored, facts): (FactsKey, GameFacts) = serde_json::from_slice(&payload).ok()?;
        (key == stored && facts.id == id).then_some(facts)
    }

    fn put(&self, key: FactsKey, facts: &GameFacts) {
        let Ok(payload) = serde_json::to_vec(&(key, facts)) else {
            return;
        };
        let digest = Sha256::digest(&payload);
        if let Ok(mut stmt) =
            lock(&self.0).prepare_cached("INSERT OR REPLACE INTO facts VALUES (?1,?2,?3)")
        {
            let _ = stmt.execute(params![facts.id, payload, &digest[..]]);
        }
    }

    fn retain(&self, listed: &Listed) {
        let keep: HashSet<_> = listed.games.iter().map(|(s, _, _)| s.id.as_str()).collect();
        let stale: Vec<String> = {
            let db = lock(&self.0);
            let Ok(mut stmt) = db.prepare("SELECT id FROM facts") else {
                return;
            };
            let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
                return;
            };
            rows.flatten()
                .filter(|id| !keep.contains(id.as_str()))
                .collect()
        };
        self.remove(stale.iter().map(String::as_str));
    }

    fn remove<'a>(&self, ids: impl Iterator<Item = &'a str>) {
        if let Ok(mut stmt) = lock(&self.0).prepare_cached("DELETE FROM facts WHERE id=?1") {
            for id in ids {
                let _ = stmt.execute([id]);
            }
        }
    }

    fn commit(self) {
        let _ = lock(&self.0).execute_batch("COMMIT");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{benchmark::generate, insights};
    use openply_core::{Color, Platform};

    const METHOD: AccuracyMethod = AccuracyMethod::Lichess;

    fn fixture() -> (tempfile::TempDir, Archive, FileInsights) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let archive = Archive::open(&path).unwrap();
        generate(&archive, 24);
        (dir, archive, FileInsights::new(&path))
    }

    fn check(
        cache: &FileInsights,
        archive: &Archive,
        filter: &InsightsFilter,
        method: AccuracyMethod,
    ) {
        let expected = insights(archive, filter, method, 42).unwrap();
        let actual = cache.report(filter, method, 42, |_, _| {}).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn cold_restart_filter_and_live_writes_match_fresh_reports() {
        let (_dir, archive, cache) = fixture();
        let all = InsightsFilter::default();
        let mut counts = vec![];
        let first = cache
            .report(&all, METHOD, 1, |n, total| counts.push((n, total)))
            .unwrap();
        assert_eq!(first, insights(&archive, &all, METHOD, 1).unwrap());
        assert_eq!(counts.last(), Some(&(24, 24)));
        assert!(counts.windows(2).all(|p| p[0].0 < p[1].0));
        assert_eq!(cache.stats().facts_misses, 24);
        check(&cache, &archive, &all, METHOD);
        assert_eq!(cache.stats().report_hits, 1);
        let path = cache.path.clone();
        drop(cache);
        let cache = FileInsights::new(&path);
        check(&cache, &archive, &all, METHOD);
        assert_eq!(cache.stats().facts_hits, 24);
        check(
            &cache,
            &archive,
            &InsightsFilter {
                color: Some(Color::White),
                ..Default::default()
            },
            METHOD,
        );
        assert_eq!(cache.stats().facts_hits, 36);
        let id = GameId("chesscom:0".into());
        let mut analysis = archive.get_analysis(&id, None).unwrap().unwrap();
        archive.put_analysis(&analysis).unwrap();
        check(&cache, &archive, &all, METHOD);
        assert_eq!(cache.stats().facts_misses, 0);
        analysis.accuracy.white.overall = Some(9.5);
        archive.put_analysis(&analysis).unwrap();
        check(&cache, &archive, &all, METHOD);
        assert_eq!(cache.stats().facts_misses, 1);
        check(&cache, &archive, &all, AccuracyMethod::ChessComStyle);
        assert_eq!(cache.stats().facts_misses, 25);
        archive
            .set_account_owner(Platform::ChessCom, "me", false)
            .unwrap();
        check(&cache, &archive, &all, METHOD);
    }

    #[test]
    fn deleted_games_are_removed_and_stale_or_damaged_records_are_misses() {
        let (_dir, archive, cache) = fixture();
        let all = InsightsFilter::default();
        check(&cache, &archive, &all, METHOD);
        let ids = [GameId("chesscom:1".into())];
        archive.delete_games(&ids).unwrap();
        cache.forget(&ids);
        let sidecar = cache.sidecar();
        let db = Connection::open(&sidecar).unwrap();
        let n: i64 = db
            .query_row("SELECT count(*) FROM facts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 23);
        db.execute(
            "UPDATE facts SET payload=zeroblob(20) WHERE id='chesscom:0'",
            [],
        )
        .unwrap();
        let payload: Vec<u8> = db
            .query_row("SELECT payload FROM facts WHERE id='chesscom:2'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let mut old: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        // A valid checksum and matching game revisions must not revive facts
        // from the previous coach motif detector.
        old[0]["rules_version"] = 3.into();
        let bytes = serde_json::to_vec(&old).unwrap();
        let digest = Sha256::digest(&bytes);
        db.execute(
            "UPDATE facts SET payload=?1,digest=?2 WHERE id='chesscom:2'",
            params![bytes, &digest[..]],
        )
        .unwrap();
        drop(db);
        check(&cache, &archive, &all, METHOD);
        assert_eq!(cache.stats().facts_hits, 21);
        archive
            .delete_games(&[GameId("chesscom:2".into())])
            .unwrap();
        check(&cache, &archive, &all, METHOD);
        let n: i64 = Connection::open(&sidecar)
            .unwrap()
            .query_row("SELECT count(*) FROM facts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 22);
        std::fs::write(&sidecar, b"not a database").unwrap();
        check(&FileInsights::new(&cache.path), &archive, &all, METHOD);
        let rebuilt = FileInsights::new(&cache.path);
        check(&rebuilt, &archive, &all, METHOD);
        assert_eq!(rebuilt.stats().facts_hits, 22);
        std::fs::remove_file(&sidecar).unwrap();
        std::fs::create_dir(&sidecar).unwrap();
        check(&FileInsights::new(&cache.path), &archive, &all, METHOD);
    }
}
