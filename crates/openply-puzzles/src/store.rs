use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params_from_iter};
use serde::Serialize;
use thiserror::Error;

use crate::glicko::GlickoRating;
use crate::model::{MissDelay, Puzzle, PuzzleQuery, PuzzleSource, PuzzleSpeedFilter};
use crate::starter::starter_puzzles;

const DAY_MS: i64 = 86_400_000;
/// A solved own-game puzzle returns after this many days (see `record_attempt` for the speed factor).
const SOLVED_INTERVAL: i64 = 21;
/// The mode that always changes the rating, whatever the caller asked for.
const RATED_MODE: &str = "rated";
/// A theme with fewer puzzles than this is looked up by theme and sorted. A more common one is met
/// often enough that walking the puzzles in order and stopping at the limit is faster.
const RARE_THEME: i64 = 20_000;
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS puzzles (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    rating INTEGER NOT NULL,
    rating_deviation INTEGER NOT NULL,
    speed_rank INTEGER NOT NULL DEFAULT 3,
    json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_puzzles_rating ON puzzles(rating);
CREATE INDEX IF NOT EXISTS idx_puzzles_source_id ON puzzles(source, id);
DROP INDEX IF EXISTS idx_puzzles_source;
CREATE TABLE IF NOT EXISTS puzzle_themes (
    puzzle_id TEXT NOT NULL REFERENCES puzzles(id) ON DELETE CASCADE,
    theme TEXT NOT NULL,
    PRIMARY KEY (puzzle_id, theme)
);
CREATE INDEX IF NOT EXISTS idx_puzzle_themes_theme ON puzzle_themes(theme);
CREATE TABLE IF NOT EXISTS puzzle_rating (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    rating REAL NOT NULL,
    deviation REAL NOT NULL,
    volatility REAL NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS puzzle_attempts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    puzzle_id TEXT NOT NULL REFERENCES puzzles(id) ON DELETE CASCADE,
    mode TEXT NOT NULL,
    solved INTEGER NOT NULL,
    played_at INTEGER NOT NULL,
    rating_before REAL NOT NULL,
    rating_after REAL NOT NULL,
    deviation_after REAL NOT NULL,
    volatility_after REAL NOT NULL,
    rated INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS idx_puzzle_attempts_played ON puzzle_attempts(played_at);
CREATE TABLE IF NOT EXISTS puzzle_review (
    puzzle_id TEXT PRIMARY KEY REFERENCES puzzles(id) ON DELETE CASCADE,
    due_at INTEGER NOT NULL,
    lapses INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_puzzle_review_due ON puzzle_review(due_at);
"#;

#[derive(Debug, Error)]
pub enum PuzzleError {
    #[error("puzzle CSV: {0}")]
    Csv(#[from] crate::csv::CsvError),
    #[error("puzzle archive: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("puzzle archive JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("puzzle archive I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("puzzle archive lock is poisoned")]
    Lock,
    #[error("{0}")]
    Woodpecker(String),
    #[error("unknown puzzle: {0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, PuzzleError>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportSummary {
    pub inserted: usize,
    pub duplicates: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DatabaseStatus {
    pub starter: usize,
    pub downloaded: usize,
    pub game: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttemptOutcome {
    pub rating: GlickoRating,
    pub due_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttemptRecord {
    pub puzzle_id: String,
    pub mode: String,
    pub solved: bool,
    pub played_at: i64,
    pub rating_before: f64,
    pub rating_after: f64,
    pub deviation_after: f64,
    pub volatility_after: f64,
    /// Whether this attempt changed the rating.
    pub rated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThemeSolveRate {
    pub theme: String,
    pub attempts: usize,
    pub solved: usize,
    pub rate: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PuzzleStats {
    pub rating: GlickoRating,
    pub attempts: usize,
    pub solved: usize,
    /// The attempts that changed the rating.
    pub rated_attempts: usize,
    pub current_streak: usize,
}

/// SQLite persistence for local puzzles. Tables are independent and additive to the core archive.
pub struct PuzzleStore {
    conn: Mutex<Connection>,
}

impl PuzzleStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        ensure_speed_rank(&conn)?;
        ensure_rated(&conn)?;
        // The order `list` serves puzzles in. Created here because older stores gain the
        // `speed_rank` column just above.
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_puzzles_order ON puzzles(speed_rank, rating, id)",
        )?;
        conn.execute_batch(openply_core::archive::WOODPECKER_SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| PuzzleError::Lock)
    }

    pub fn ensure_starter(&self) -> Result<usize> {
        Ok(self.import_puzzles(&starter_puzzles()?)?.inserted)
    }

    pub fn import_puzzles(&self, puzzles: &[Puzzle]) -> Result<ImportSummary> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut summary = ImportSummary::default();
        // Prepared once per batch: the full database is millions of rows with several themes each.
        let mut insert_puzzle = tx.prepare(
            "INSERT OR IGNORE INTO puzzles (id, source, rating, rating_deviation, speed_rank, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut insert_theme =
            tx.prepare("INSERT OR IGNORE INTO puzzle_themes (puzzle_id, theme) VALUES (?1, ?2)")?;
        for puzzle in puzzles {
            let json = serde_json::to_string(puzzle)?;
            let inserted = insert_puzzle.execute((
                &puzzle.id,
                source_name(puzzle.source),
                puzzle.rating,
                puzzle.rating_deviation,
                puzzle.speed_rank(),
                &json,
            ))?;
            if inserted == 0 {
                summary.duplicates += 1;
                if puzzle.source == PuzzleSource::Game {
                    // Regeneration enriches older rows with time-control metadata.
                    tx.execute(
                        "UPDATE puzzles SET rating = ?2, rating_deviation = ?3, speed_rank = ?4, json = ?5 WHERE id = ?1",
                        (&puzzle.id, puzzle.rating, puzzle.rating_deviation, puzzle.speed_rank(), &json),
                    )?;
                    tx.execute(
                        "DELETE FROM puzzle_themes WHERE puzzle_id = ?1",
                        [&puzzle.id],
                    )?;
                }
            } else {
                summary.inserted += 1;
            }
            if inserted == 1 || puzzle.source == PuzzleSource::Game {
                for theme in &puzzle.themes {
                    insert_theme.execute((&puzzle.id, theme))?;
                }
            }
        }
        drop((insert_puzzle, insert_theme));
        tx.commit()?;
        Ok(summary)
    }

    pub fn get(&self, id: &str) -> Result<Option<Puzzle>> {
        let conn = self.conn()?;
        puzzle_at(&conn, id)
    }

    pub fn list(&self, query: &PuzzleQuery) -> Result<Vec<Puzzle>> {
        let conn = self.conn()?;
        let mut sql = "SELECT p.json FROM puzzles p".to_string();
        if query.due_before.is_some() && !query.include_unseen {
            sql.push_str(" LEFT JOIN puzzle_review r ON r.puzzle_id = p.id");
        }
        sql.push_str(" WHERE 1 = 1");
        let mut values = Vec::new();
        let mut rare_theme = false;
        if let Some(id) = &query.id {
            sql.push_str(" AND p.id = ?");
            values.push(Value::Text(id.clone()));
        }
        if query.unscheduled {
            sql.push_str(" AND NOT EXISTS (SELECT 1 FROM puzzle_review WHERE puzzle_id = p.id)");
        }
        if let Some(source) = query.source {
            sql.push_str(" AND p.source = ?");
            values.push(Value::Text(source_name(source).to_string()));
        }
        if let Some(theme) = &query.theme {
            let matching: i64 = conn.query_row(
                "SELECT COUNT(*) FROM (SELECT 1 FROM puzzle_themes WHERE theme = ?1 LIMIT ?2)",
                (theme, RARE_THEME),
                |row| row.get(0),
            )?;
            rare_theme = matching < RARE_THEME;
            sql.push_str(if rare_theme {
                " AND p.id IN (SELECT t.puzzle_id FROM puzzle_themes t WHERE t.theme = ?)"
            } else {
                " AND EXISTS (SELECT 1 FROM puzzle_themes t WHERE t.puzzle_id = p.id AND t.theme = ?)"
            });
            values.push(Value::Text(theme.clone()));
        }
        if let Some(minimum) = query.min_rating {
            sql.push_str(" AND p.rating >= ?");
            values.push(Value::Integer(i64::from(minimum)));
        }
        if let Some(maximum) = query.max_rating {
            sql.push_str(" AND p.rating <= ?");
            values.push(Value::Integer(i64::from(maximum)));
        }
        if let Some(due) = query.due_before {
            if query.include_unseen {
                // Two indexed lookups: an `OR` over the join would read every downloaded puzzle.
                sql.push_str(
                    " AND p.id IN (SELECT puzzle_id FROM puzzle_review WHERE due_at <= ?
                       UNION ALL SELECT g.id FROM puzzles g WHERE g.source = 'game'
                       AND NOT EXISTS (SELECT 1 FROM puzzle_review WHERE puzzle_id = g.id))",
                );
            } else {
                sql.push_str(" AND r.due_at <= ?");
            }
            values.push(Value::Integer(due));
        }
        let speed_rank = match query.speed_filter {
            PuzzleSpeedFilter::Any => None,
            PuzzleSpeedFilter::RapidClassical => Some(0),
            PuzzleSpeedFilter::Blitz => Some(1),
            PuzzleSpeedFilter::Bullet => Some(2),
        };
        if let Some(rank) = speed_rank {
            sql.push_str(" AND p.speed_rank = ?");
            values.push(Value::Integer(rank));
        } else if query.source.is_none() && query.due_before.is_none() && !rare_theme {
            // Every rank there is: this filters nothing, but lets SQLite seek to the rating range
            // within each rank of `idx_puzzles_order` and stop at the limit without sorting.
            sql.push_str(" AND p.speed_rank IN (0, 1, 2, 3)");
        }
        // Due puzzles are few and scattered: collect and sort them (the `+` rules the index out)
        // rather than walk the whole database in order looking for them.
        sql.push_str(if query.due_before.is_some() {
            " ORDER BY +p.speed_rank, p.rating, p.id LIMIT ?"
        } else {
            " ORDER BY p.speed_rank, p.rating, p.id LIMIT ?"
        });
        values.push(Value::Integer(
            i64::try_from(query.limit.min(1000)).unwrap_or(1000),
        ));
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values.iter()), |row| {
            let json: String = row.get(0)?;
            Ok(json)
        })?;
        let mut puzzles = Vec::new();
        for row in rows {
            // One unreadable row must not hide every other puzzle.
            match serde_json::from_str(&row?) {
                Ok(puzzle) => puzzles.push(puzzle),
                Err(error) => {
                    tracing::warn!(%error, "skipping an unreadable puzzle row");
                }
            }
        }
        Ok(puzzles)
    }

    /// One stable local puzzle per caller-supplied local date (YYYY-MM-DD).
    ///
    /// The pick is the `hash(date) % count`-th Lichess puzzle in id order. Its id is found by
    /// merging the two sources' ranges of `idx_puzzles_source_id`, which are already in id order,
    /// so the multi-million-row database is neither read nor sorted: only the picked row is.
    pub fn daily(&self, date: &str) -> Result<Option<Puzzle>> {
        let conn = self.conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM puzzles WHERE source IN ('lichess_starter', 'lichess')",
            [],
            |row| row.get(0),
        )?;
        let Ok(count) = u64::try_from(count) else {
            return Ok(None);
        };
        if count == 0 {
            return Ok(None);
        }
        let offset = i64::try_from(stable_hash(date) % count).unwrap_or(0);
        let json: Option<String> = conn
            .query_row(
                "SELECT json FROM puzzles WHERE id = (
                     SELECT id FROM puzzles WHERE source = 'lichess_starter'
                     UNION ALL
                     SELECT id FROM puzzles WHERE source = 'lichess'
                     ORDER BY id LIMIT 1 OFFSET ?1
                 )",
                [offset],
                |row| row.get(0),
            )
            .optional()?;
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    pub fn rating(&self) -> Result<GlickoRating> {
        let conn = self.conn()?;
        rating_at(&conn)
    }

    /// Store one attempt, and schedule the puzzle's return. An unrated attempt counts for the
    /// history, solve rates, streak and schedule, but leaves the rating as it is. A miss comes
    /// back after `miss_delay`, however often the puzzle was missed before.
    pub fn record_attempt(
        &self,
        puzzle_id: &str,
        solved: bool,
        played_at: i64,
        mode: &str,
        rated: bool,
        miss_delay: MissDelay,
    ) -> Result<AttemptOutcome> {
        let rated = rated || mode == RATED_MODE;
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Reserve the writer before reading the rating. A WAL snapshot cannot be upgraded
        // after another connection commits, even with a busy timeout.
        let puzzle =
            puzzle_at(&tx, puzzle_id)?.ok_or_else(|| PuzzleError::NotFound(puzzle_id.into()))?;
        let previous = rating_at(&tx)?;
        let rating = if rated {
            let opponent = GlickoRating::new(
                f64::from(puzzle.rating),
                f64::from(puzzle.rating_deviation.max(1)),
                0.06,
            );
            let rating = previous.update(&[(opponent, if solved { 1.0 } else { 0.0 })]);
            tx.execute(
                "INSERT INTO puzzle_rating (id, rating, deviation, volatility, updated_at)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET rating = excluded.rating,
                   deviation = excluded.deviation, volatility = excluded.volatility,
                   updated_at = excluded.updated_at",
                (
                    rating.rating,
                    rating.deviation,
                    rating.volatility,
                    played_at,
                ),
            )?;
            rating
        } else {
            previous
        };
        tx.execute(
            "INSERT INTO puzzle_attempts
             (puzzle_id, mode, solved, played_at, rating_before, rating_after, deviation_after, volatility_after, rated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            (
                puzzle_id,
                mode,
                solved,
                played_at,
                previous.rating,
                rating.rating,
                rating.deviation,
                rating.volatility,
                rated,
            ),
        )?;
        let due_at = if puzzle.source == PuzzleSource::Game || !solved {
            let previous_lapses = tx
                .query_row(
                    "SELECT lapses FROM puzzle_review WHERE puzzle_id = ?1",
                    [puzzle_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?
                .unwrap_or(0);
            let lapses = if solved { 0 } else { previous_lapses + 1 };
            let interval = if solved {
                match puzzle.speed_rank() {
                    0 => SOLVED_INTERVAL / 2,
                    2 => SOLVED_INTERVAL * 2,
                    _ => SOLVED_INTERVAL,
                }
            } else {
                // The user's own days: the speed of the game does not stretch or shorten them.
                miss_delay.pick(stable_hash(&format!("{puzzle_id}:{played_at}")))
            };
            let due = played_at.saturating_add(interval.saturating_mul(DAY_MS));
            tx.execute(
                "INSERT INTO puzzle_review (puzzle_id, due_at, lapses, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(puzzle_id) DO UPDATE SET due_at = excluded.due_at,
                   lapses = excluded.lapses, updated_at = excluded.updated_at",
                (puzzle_id, due, lapses, played_at),
            )?;
            Some(due)
        } else {
            // A clean recall retires a missed public puzzle. Personal positions keep cycling.
            tx.execute(
                "DELETE FROM puzzle_review WHERE puzzle_id = ?1",
                [puzzle_id],
            )?;
            None
        };
        tx.commit()?;
        Ok(AttemptOutcome { rating, due_at })
    }

    /// The newest attempts first; with `rated_only`, only those that changed the rating.
    pub fn history(&self, limit: usize, rated_only: bool) -> Result<Vec<AttemptRecord>> {
        let conn = self.conn()?;
        let mut statement = conn.prepare(
            "SELECT puzzle_id, mode, solved, played_at, rating_before, rating_after,
                    deviation_after, volatility_after, rated
             FROM puzzle_attempts WHERE rated OR NOT ?2 ORDER BY played_at DESC, id DESC LIMIT ?1",
        )?;
        let limit = i64::try_from(limit.min(1000)).unwrap_or(1000);
        let rows = statement.query_map((limit, rated_only), |row| {
            Ok(AttemptRecord {
                puzzle_id: row.get(0)?,
                mode: row.get(1)?,
                solved: row.get(2)?,
                played_at: row.get(3)?,
                rating_before: row.get(4)?,
                rating_after: row.get(5)?,
                deviation_after: row.get(6)?,
                volatility_after: row.get(7)?,
                rated: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Data source for the Insights hook; no Insights files are involved.
    pub fn theme_rates(&self) -> Result<Vec<ThemeSolveRate>> {
        let conn = self.conn()?;
        let mut statement = conn.prepare(
            "SELECT t.theme, COUNT(*), SUM(a.solved)
             FROM puzzle_attempts a JOIN puzzle_themes t ON t.puzzle_id = a.puzzle_id
             GROUP BY t.theme ORDER BY COUNT(*) DESC, t.theme",
        )?;
        let rows = statement.query_map([], |row| {
            let attempts = row.get::<_, i64>(1)?;
            let solved = row.get::<_, Option<i64>>(2)?.unwrap_or(0);
            Ok(ThemeSolveRate {
                theme: row.get(0)?,
                attempts: usize::try_from(attempts).unwrap_or(0),
                solved: usize::try_from(solved).unwrap_or(0),
                rate: if attempts == 0 {
                    0.0
                } else {
                    solved as f64 / attempts as f64
                },
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn stats(&self) -> Result<PuzzleStats> {
        let rating = self.rating()?;
        let conn = self.conn()?;
        let (attempts, solved, rated): (i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(solved), 0), COALESCE(SUM(rated), 0)
             FROM puzzle_attempts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        // The streak walks back from the newest attempt and stops at the first miss.
        let mut statement =
            conn.prepare("SELECT solved FROM puzzle_attempts ORDER BY played_at DESC, id DESC")?;
        let mut rows = statement.query([])?;
        let mut current_streak = 0;
        while let Some(row) = rows.next()? {
            if !row.get::<_, bool>(0)? {
                break;
            }
            current_streak += 1;
        }
        Ok(PuzzleStats {
            rating,
            attempts: usize::try_from(attempts).unwrap_or(0),
            solved: usize::try_from(solved).unwrap_or(0),
            rated_attempts: usize::try_from(rated).unwrap_or(0),
            current_streak,
        })
    }

    /// Remove only the optional full import. The bundled starter set remains available offline.
    ///
    /// Solve history is kept: attempts (and the themes of attempted puzzles, which the theme
    /// statistics join on) survive, so removing the download never rewrites stats or streaks.
    /// The schema's `ON DELETE CASCADE` would otherwise erase them, so foreign keys are switched
    /// off for this one delete; a later re-import of the same ids re-attaches the history.
    /// Review dates are kept for the same reason: without its puzzle a review is never served, and
    /// after a new download it is due when it would have been.
    pub fn remove_downloaded(&self) -> Result<usize> {
        let mut conn = self.conn()?;
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        let removed = (|| -> Result<usize> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "DELETE FROM puzzle_themes
                 WHERE puzzle_id IN (SELECT id FROM puzzles WHERE source = 'lichess')
                   AND puzzle_id NOT IN (SELECT puzzle_id FROM puzzle_attempts)",
                [],
            )?;
            let removed = tx.execute("DELETE FROM puzzles WHERE source = 'lichess'", [])?;
            tx.commit()?;
            Ok(removed)
        })();
        let restored = conn.pragma_update(None, "foreign_keys", "ON");
        let removed = removed?;
        restored?;
        Ok(removed)
    }

    pub fn counts(&self) -> Result<DatabaseStatus> {
        let conn = self.conn()?;
        let count = |source: &str| -> Result<usize> {
            let value = conn.query_row(
                "SELECT COUNT(*) FROM puzzles WHERE source = ?1",
                [source],
                |row| row.get::<_, i64>(0),
            )?;
            Ok(usize::try_from(value).unwrap_or(0))
        };
        let starter = count("lichess_starter")?;
        let downloaded = count("lichess")?;
        let game = count("game")?;
        Ok(DatabaseStatus {
            starter,
            downloaded,
            game,
            total: starter + downloaded + game,
        })
    }
}

fn ensure_speed_rank(conn: &Connection) -> Result<()> {
    let mut statement = conn.prepare("PRAGMA table_info(puzzles)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if !columns.iter().any(|column| column == "speed_rank") {
        conn.execute(
            "ALTER TABLE puzzles ADD COLUMN speed_rank INTEGER NOT NULL DEFAULT 3",
            [],
        )?;
    }
    // Every open checks the ranks, but writes only the wrong ones, and those in one transaction.
    let mut statement =
        conn.prepare("SELECT id, json, speed_rank FROM puzzles WHERE source = 'game'")?;
    let mut rows = statement.query([])?;
    let mut wrong = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let json: String = row.get(1)?;
        // A corrupt row keeps its stored rank; it must not stop the whole store from opening.
        let puzzle: Puzzle = match serde_json::from_str(&json) {
            Ok(puzzle) => puzzle,
            Err(error) => {
                tracing::warn!(%id, %error, "skipping an unreadable puzzle");
                continue;
            }
        };
        if row.get::<_, i32>(2)? != puzzle.speed_rank() {
            wrong.push((id, puzzle.speed_rank()));
        }
    }
    drop(rows);
    if wrong.is_empty() {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    {
        let mut update = tx.prepare("UPDATE puzzles SET speed_rank = ?2 WHERE id = ?1")?;
        for row in &wrong {
            update.execute((&row.0, row.1))?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Archives from before unrated attempts: every attempt they hold changed the rating.
fn ensure_rated(conn: &Connection) -> Result<()> {
    let present = conn
        .prepare("SELECT 1 FROM pragma_table_info('puzzle_attempts') WHERE name = 'rated'")?
        .exists([])?;
    if !present {
        conn.execute(
            "ALTER TABLE puzzle_attempts ADD COLUMN rated INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    Ok(())
}

fn puzzle_at(conn: &Connection, id: &str) -> Result<Option<Puzzle>> {
    let json = conn
        .query_row("SELECT json FROM puzzles WHERE id = ?1", [id], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
}

fn rating_at(conn: &Connection) -> Result<GlickoRating> {
    Ok(conn
        .query_row(
            "SELECT rating, deviation, volatility FROM puzzle_rating WHERE id = 1",
            [],
            |row| Ok(GlickoRating::new(row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .unwrap_or_default())
}

fn source_name(source: PuzzleSource) -> &'static str {
    match source {
        PuzzleSource::LichessStarter => "lichess_starter",
        PuzzleSource::Lichess => "lichess",
        PuzzleSource::Game => "game",
    }
}

fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempt_waits_for_the_writer_before_looking_up_the_puzzle() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let writer = Connection::open(&path).unwrap();
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        let store = PuzzleStore::open(&path).unwrap();
        // Fail immediately on contention so the test needs no sleeps or worker threads.
        store
            .conn()
            .unwrap()
            .busy_timeout(std::time::Duration::ZERO)
            .unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let error = store
            .record_attempt("missing", true, 1, "rated", true, MissDelay::default())
            .unwrap_err();
        assert!(matches!(error, PuzzleError::Sqlite(e)
            if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)));
        writer.execute_batch("COMMIT").unwrap();
        assert!(matches!(
            store.record_attempt("missing", true, 1, "rated", true, MissDelay::default()),
            Err(PuzzleError::NotFound(_))
        ));
    }
}
