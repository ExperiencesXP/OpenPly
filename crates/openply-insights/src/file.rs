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
        self.build_report(filter, method, generated_at, progress, false)
    }

    /// Check provenance before using even a cached fact. Remote reports never
    /// share whole-report cache entries with local Insights.
    pub fn remote_coach_report(
        &self,
        filter: &InsightsFilter,
        method: AccuracyMethod,
        generated_at: i64,
    ) -> Result<InsightsReport> {
        self.build_report(filter, method, generated_at, |_, _| {}, true)
    }

    fn build_report(
        &self,
        filter: &InsightsFilter,
        method: AccuracyMethod,
        generated_at: i64,
        progress: impl FnMut(usize, usize) + Send,
        remote: bool,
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
        let data_version =
            || reader.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0));
        let current = data_version()?;
        // This connection never writes. Even owner changes, deletes and commits by
        // another process invalidate this shortcut. Never compare across restarts.
        if *version != Some(current) {
            reports.clear();
            *version = Some(current);
        }
        if !remote
            && let Some(i) = reports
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
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .saturating_sub(1)
            .clamp(1, 4);
        // Compare on the same independent connection. Retry only the short window
        // in which snapshots are pinned, never the scan or the parallel work.
        let mut start = current;
        let mut attempts = 0;
        let (scan, readers) = loop {
            let scan = Archive::open_read_snapshot(&self.path, 512 * 1024 * 1024)?;
            let readers = (0..workers)
                .map(|_| Archive::open_read_snapshot(&self.path, 0))
                .collect::<Result<Vec<_>>>()?;
            let end = data_version()?;
            if start == end {
                break (scan, readers);
            }
            reports.clear();
            *version = Some(end);
            start = end;
            attempts += 1;
            if attempts == 8 {
                return Err(openply_core::CoreError::Invalid(
                    "archive kept changing while starting Insights".into(),
                ));
            }
        };
        let listed = load::list(&scan, filter, method)?;
        drop(scan);
        let db = Store::open(&self.sidecar());
        if listed.unfiltered
            && let Some(db) = &db
        {
            db.retain(&listed);
        }
        let games = Self::materialise(
            readers,
            &listed,
            method,
            db.as_ref(),
            stats,
            progress,
            remote,
        )?;
        if let Some(db) = db {
            db.commit();
        }
        let archive_total = if remote {
            games.len() as u32
        } else {
            listed.archive_total
        };
        let report = compute(
            games,
            filter,
            Meta {
                generated_at,
                archive_total,
                unattributed: if remote { 0 } else { listed.unattributed },
            },
        );
        if remote {
            return Ok(report);
        }
        if reports.len() == MAX_REPORTS {
            reports.pop_front();
        }
        reports.push_back((method, report.clone()));
        Ok(report)
    }

    fn materialise(
        readers: Vec<Archive>,
        listed: &Listed,
        method: AccuracyMethod,
        db: Option<&Store>,
        stats: &mut CacheStats,
        progress: impl FnMut(usize, usize) + Send,
        remote: bool,
    ) -> Result<Vec<GameFacts>> {
        let total = listed.games.len();
        if total == 0 {
            return Ok(Vec::new());
        }
        let workers = readers.len();
        let mut progress = progress;
        progress(0, total);
        // Avoid contending with the writer for guaranteed misses on the first run.
        let existing = db.filter(|db| db.has_facts());
        let counter = Mutex::new((0, Instant::now(), progress));
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            for (archive, chunk) in readers
                .into_iter()
                .zip(listed.games.chunks(total.div_ceil(workers)))
            {
                let counter = &counter;
                jobs.push(scope.spawn(move || -> Result<_> {
                    let mut games = Vec::with_capacity(chunk.len());
                    let mut hits = 0;
                    for (s, color, key) in chunk {
                        let id = s.id.as_str();
                        if remote {
                            let local_only = archive
                                .is_local_only_primary(&s.id)?
                                .ok_or_else(|| openply_core::CoreError::NotFound(id.into()))?;
                            if local_only {
                                continue;
                            }
                        }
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
struct Store {
    db: Mutex<Connection>,
    path: PathBuf,
    corrupt: std::sync::atomic::AtomicBool,
}

fn corruption(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
    )
}

impl Store {
    fn open(path: &Path) -> Option<Self> {
        match Self::connect(path) {
            Ok(store) => Some(store),
            Err(error) if corruption(&error) => {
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
        Ok(Self {
            db: Mutex::new(db),
            path: path.into(),
            corrupt: Default::default(),
        })
    }

    // A corrupt data page may only be touched after open. Let all workers
    // finish before closing and discarding the disposable database.
    fn run<T>(&self, op: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
        match op(&lock(&self.db)) {
            Ok(value) => Some(value),
            Err(error) => {
                if corruption(&error) {
                    self.corrupt
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                None
            }
        }
    }

    fn has_facts(&self) -> bool {
        self.run(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM facts)", [], |r| r.get(0)))
            .unwrap_or(false)
    }

    fn get(&self, id: &str, key: FactsKey) -> Option<GameFacts> {
        let (payload, digest): (Vec<u8>, Vec<u8>) = self.run(|db| {
            db.prepare_cached(
                "SELECT payload,digest FROM facts
                 WHERE id=?1 AND length(payload)<=4194304 AND length(digest)=32",
            )?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        })?;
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
        self.run(|db| {
            db.prepare_cached("INSERT OR REPLACE INTO facts VALUES (?1,?2,?3)")?
                .execute(params![facts.id, payload, &digest[..]])
        });
    }

    fn retain(&self, listed: &Listed) {
        let keep: HashSet<_> = listed.games.iter().map(|(s, _, _)| s.id.as_str()).collect();
        let stale = self.run(|db| {
            let mut stmt = db.prepare("SELECT id FROM facts")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.filter(|id| !id.as_ref().is_ok_and(|id| keep.contains(id.as_str())))
                .collect::<rusqlite::Result<Vec<_>>>()
        });
        if let Some(stale) = stale {
            self.remove(stale.iter().map(String::as_str));
        }
    }

    fn remove<'a>(&self, ids: impl Iterator<Item = &'a str>) {
        self.run(|db| {
            let mut stmt = db.prepare_cached("DELETE FROM facts WHERE id=?1")?;
            for id in ids {
                stmt.execute([id])?;
            }
            Ok(())
        });
    }

    fn commit(self) {
        self.run(|db| db.execute_batch("COMMIT"));
        if self.corrupt.into_inner() {
            drop(self.db);
            let _ = std::fs::remove_file(self.path);
        }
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
    fn deletion_during_materialisation_keeps_the_original_snapshot() {
        let (_dir, archive, cache) = fixture();
        let path = cache.path.clone();
        let all = InsightsFilter::default();
        let mut first = true;
        let before = insights(&archive, &all, METHOD, 42).unwrap();
        let actual = cache
            .report(&all, METHOD, 42, move |n, _| {
                if n == 0 && first {
                    first = false;
                    Archive::open(&path)
                        .unwrap()
                        .delete_games(&[GameId("chesscom:0".into())])
                        .unwrap();
                }
            })
            .unwrap();
        assert_eq!(actual, before);
        check(&cache, &archive, &all, METHOD);
    }

    #[test]
    fn facts_from_other_principle_rules_are_read_again() {
        let (_dir, archive, cache) = fixture();
        let all = InsightsFilter::default();
        check(&cache, &archive, &all, METHOD);
        let db = Connection::open(cache.sidecar()).unwrap();
        let (id, payload): (String, Vec<u8>) = db
            .query_row("SELECT id,payload FROM facts LIMIT 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        // As written before the key carried the principles version.
        let mut value: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        let version = value[0]
            .as_object_mut()
            .unwrap()
            .remove("principles_version");
        assert!(version.unwrap().as_u64().unwrap() >= 3);
        let old = serde_json::to_vec(&value).unwrap();
        db.execute(
            "UPDATE facts SET payload=?2,digest=?3 WHERE id=?1",
            params![id, old, &Sha256::digest(&old)[..]],
        )
        .unwrap();
        drop(db);
        let next = FileInsights::new(&cache.path);
        check(&next, &archive, &all, METHOD);
        assert_eq!(
            (next.stats().facts_hits, next.stats().facts_misses),
            (23, 1)
        );
    }

    #[test]
    fn locked_cache_is_left_intact() {
        let (_dir, archive, cache) = fixture();
        let all = InsightsFilter::default();
        check(&cache, &archive, &all, METHOD);
        let db = Connection::open(cache.sidecar()).unwrap();
        db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        check(&FileInsights::new(&cache.path), &archive, &all, METHOD);
        drop(db);
        let warm = FileInsights::new(&cache.path);
        check(&warm, &archive, &all, METHOD);
        assert_eq!(warm.stats().facts_hits, 24);
    }

    #[test]
    fn corrupt_facts_page_is_rebuilt_after_open() {
        let (_dir, archive, cache) = fixture();
        let all = InsightsFilter::default();
        check(&cache, &archive, &all, METHOD);
        let path = cache.sidecar();
        let db = Connection::open(&path).unwrap();
        let root: u32 = db
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE name='facts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let size: u32 = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
        drop(db);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[((root - 1) * size) as usize] = 0xff;
        std::fs::write(&path, bytes).unwrap();
        for _ in 0..2 {
            check(&FileInsights::new(&cache.path), &archive, &all, METHOD);
        }
        let warm = FileInsights::new(&cache.path);
        check(&warm, &archive, &all, METHOD);
        assert_eq!(warm.stats().facts_hits, 24);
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
        // of the previous rules: they are read from the archive again.
        old[0]["rules_version"] = (crate::FACTS_RULES_VERSION - 1).into();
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
