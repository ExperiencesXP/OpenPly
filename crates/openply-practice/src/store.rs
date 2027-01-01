//! Practice-owned SQLite tables in the same local archive file.
//!
//! These additive tables deliberately do not change the core schema version. The core archive and
//! practice store use separate connections with WAL and a busy timeout, just like the link host.

use std::path::Path;
use std::time::Duration;

use openply_core::Color;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::PracticeError;
use crate::lessons::lessons;
use crate::repertoire::{Repertoire, ReviewSchedule, legacy_id, validate_repertoire_name};
use crate::tablebase::TablebaseResponse;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS practice_progress (
    lesson_id TEXT PRIMARY KEY,
    attempts INTEGER NOT NULL,
    completions INTEGER NOT NULL,
    best_plies INTEGER,
    current_streak INTEGER NOT NULL,
    best_streak INTEGER NOT NULL,
    last_played_at INTEGER NOT NULL,
    last_completed_at INTEGER
);
CREATE TABLE IF NOT EXISTS practice_repertoires (
    id TEXT PRIMARY KEY,
    color TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS practice_reviews (
    repertoire_id TEXT NOT NULL,
    fen TEXT NOT NULL,
    uci TEXT NOT NULL,
    json TEXT NOT NULL,
    PRIMARY KEY (repertoire_id, fen, uci)
);
CREATE INDEX IF NOT EXISTS idx_practice_reviews_due ON practice_reviews(
    repertoire_id,
    CASE
        WHEN json_valid(json) AND typeof(json_extract(json, '$.due_at')) = 'integer'
            THEN json_extract(json, '$.due_at')
        ELSE -9223372036854775808
    END,
    fen,
    uci
);
CREATE TABLE IF NOT EXISTS practice_tablebase (
    fen TEXT PRIMARY KEY,
    json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS practice_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonProgress {
    pub lesson_id: String,
    pub attempts: u32,
    pub completions: u32,
    pub best_result: Option<String>,
    pub current_streak: u32,
    pub best_streak: u32,
    pub last_played_at: i64,
    pub last_completed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryMastery {
    pub category: String,
    pub lessons: u32,
    pub completed: u32,
    pub attempts: u32,
    pub completions: u32,
    pub mastery: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PracticeOverview {
    pub progress: Vec<LessonProgress>,
    pub categories: Vec<CategoryMastery>,
    pub current_streak: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewItem {
    pub fen: String,
    pub uci: String,
    pub schedule: ReviewSchedule,
}

#[derive(Debug)]
pub struct PracticeStore {
    conn: Connection,
}

impl PracticeStore {
    pub fn open(path: &Path) -> Result<PracticeStore, PracticeError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| PracticeError::Invalid(error.to_string()))?;
        }
        let conn = Connection::open(path)?;
        PracticeStore::initialize(conn)
    }

    pub fn open_in_memory() -> Result<PracticeStore, PracticeError> {
        PracticeStore::initialize(Connection::open_in_memory()?)
    }

    fn initialize(conn: Connection) -> Result<PracticeStore, PracticeError> {
        conn.busy_timeout(Duration::from_secs(5))?;
        let _journal: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(PracticeStore { conn })
    }

    pub fn lesson_progress(&self, id: &str) -> Result<Option<LessonProgress>, PracticeError> {
        self.conn
            .query_row(
                "SELECT lesson_id, attempts, completions, best_plies, current_streak, best_streak,
                        last_played_at, last_completed_at
                 FROM practice_progress WHERE lesson_id = ?1",
                [id],
                |row| {
                    let best_plies: Option<u32> = row.get(3)?;
                    Ok(LessonProgress {
                        lesson_id: row.get(0)?,
                        attempts: row.get(1)?,
                        completions: row.get(2)?,
                        best_result: best_plies.map(|plies| format!("{plies} plies")),
                        current_streak: row.get(4)?,
                        best_streak: row.get(5)?,
                        last_played_at: row.get(6)?,
                        last_completed_at: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(PracticeError::from)
    }

    pub fn all_progress(&self) -> Result<Vec<LessonProgress>, PracticeError> {
        let mut statement = self.conn.prepare(
            "SELECT lesson_id, attempts, completions, best_plies, current_streak, best_streak,
                    last_played_at, last_completed_at FROM practice_progress ORDER BY lesson_id",
        )?;
        let rows = statement.query_map([], |row| {
            let best_plies: Option<u32> = row.get(3)?;
            Ok(LessonProgress {
                lesson_id: row.get(0)?,
                attempts: row.get(1)?,
                completions: row.get(2)?,
                best_result: best_plies.map(|plies| format!("{plies} plies")),
                current_streak: row.get(4)?,
                best_streak: row.get(5)?,
                last_played_at: row.get(6)?,
                last_completed_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn record_lesson(
        &self,
        id: &str,
        succeeded: bool,
        plies: u16,
        now: i64,
    ) -> Result<LessonProgress, PracticeError> {
        if crate::lessons::lesson(id).is_none() {
            return Err(PracticeError::Invalid(format!("unknown lesson {id}")));
        }
        let previous = self.lesson_progress(id)?.unwrap_or(LessonProgress {
            lesson_id: id.to_string(),
            attempts: 0,
            completions: 0,
            best_result: None,
            current_streak: 0,
            best_streak: 0,
            last_played_at: 0,
            last_completed_at: None,
        });
        let best_plies = if succeeded {
            let previous_plies = previous
                .best_result
                .as_deref()
                .and_then(|result| result.trim_end_matches(" plies").parse::<u16>().ok());
            Some(previous_plies.map_or(plies, |old| old.min(plies)))
        } else {
            previous
                .best_result
                .as_deref()
                .and_then(|result| result.trim_end_matches(" plies").parse::<u16>().ok())
        };
        let current_streak = if succeeded {
            previous.current_streak + 1
        } else {
            0
        };
        let next = LessonProgress {
            lesson_id: id.to_string(),
            attempts: previous.attempts + 1,
            completions: previous.completions + u32::from(succeeded),
            best_result: best_plies.map(|plies| format!("{plies} plies")),
            current_streak,
            best_streak: previous.best_streak.max(current_streak),
            last_played_at: now,
            last_completed_at: if succeeded {
                Some(now)
            } else {
                previous.last_completed_at
            },
        };
        self.conn.execute(
            "INSERT INTO practice_progress
                (lesson_id, attempts, completions, best_plies, current_streak, best_streak,
                 last_played_at, last_completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(lesson_id) DO UPDATE SET
                attempts=excluded.attempts, completions=excluded.completions,
                best_plies=excluded.best_plies, current_streak=excluded.current_streak,
                best_streak=excluded.best_streak, last_played_at=excluded.last_played_at,
                last_completed_at=excluded.last_completed_at",
            params![
                next.lesson_id,
                next.attempts,
                next.completions,
                best_plies,
                next.current_streak,
                next.best_streak,
                next.last_played_at,
                next.last_completed_at,
            ],
        )?;
        Ok(next)
    }

    pub fn category_mastery(&self) -> Result<Vec<CategoryMastery>, PracticeError> {
        let progress = self.all_progress()?;
        let mut categories = Vec::new();
        for category in lessons()
            .iter()
            .map(|lesson| lesson.category)
            .collect::<std::collections::BTreeSet<_>>()
        {
            let catalogue: Vec<_> = lessons()
                .iter()
                .filter(|lesson| lesson.category == category)
                .collect();
            let relevant: Vec<_> = progress
                .iter()
                .filter(|item| catalogue.iter().any(|lesson| lesson.id == item.lesson_id))
                .collect();
            let completed = relevant.iter().filter(|item| item.completions > 0).count() as u32;
            let attempts = relevant.iter().map(|item| item.attempts).sum::<u32>();
            let completions = relevant.iter().map(|item| item.completions).sum::<u32>();
            let lessons_count = catalogue.len() as u32;
            let coverage = if lessons_count == 0 {
                0.0
            } else {
                f64::from(completed) / f64::from(lessons_count)
            };
            let success = if attempts == 0 {
                0.0
            } else {
                f64::from(completions) / f64::from(attempts)
            };
            categories.push(CategoryMastery {
                category: category.to_string(),
                lessons: lessons_count,
                completed,
                attempts,
                completions,
                mastery: 100.0 * (0.6 * coverage + 0.4 * success),
            });
        }
        Ok(categories)
    }

    pub fn overview(&self) -> Result<PracticeOverview, PracticeError> {
        let progress = self.all_progress()?;
        let current_streak = progress
            .iter()
            .map(|item| item.current_streak)
            .max()
            .unwrap_or(0);
        Ok(PracticeOverview {
            progress,
            categories: self.category_mastery()?,
            current_streak,
        })
    }

    /// Save a newly built repertoire. One of the same name is refreshed under the id it has, also an
    /// id from before they named the colour, so that its reviews stay attached. Ids come from the
    /// first name, so one that has been renamed since may hold the new id: it is left alone.
    pub fn refresh_repertoire(&self, repertoire: &mut Repertoire) -> Result<(), PracticeError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let legacy = legacy_id(repertoire);
        let key = repertoire.name.trim().to_lowercase();
        let same_name: Vec<Repertoire> = self
            .repertoires_for_color(Some(repertoire.color))?
            .into_iter()
            .filter(|saved| {
                saved.source == repertoire.source && saved.name.trim().to_lowercase() == key
            })
            .collect();
        if let Some(saved) = same_name
            .iter()
            .find(|saved| saved.id == legacy)
            .or(same_name.first())
        {
            repertoire.id.clone_from(&saved.id);
        } else {
            let base = repertoire.id.clone();
            let mut number = 2;
            while self.get_repertoire(&repertoire.id)?.is_some() {
                repertoire.id = format!("{base}:{number}");
                number += 1;
            }
        }
        self.put_repertoire(repertoire)?;
        tx.commit()?;
        Ok(())
    }

    pub fn put_repertoire(&self, repertoire: &Repertoire) -> Result<(), PracticeError> {
        let json = serde_json::to_string(repertoire)?;
        let color = match repertoire.color {
            Color::White => "w",
            Color::Black => "b",
        };
        self.conn.execute(
            "INSERT INTO practice_repertoires (id, color, updated_at, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET color=excluded.color, updated_at=excluded.updated_at, json=excluded.json",
            params![repertoire.id, color, repertoire.updated_at, json],
        )?;
        Ok(())
    }

    pub fn get_repertoire(&self, id: &str) -> Result<Option<Repertoire>, PracticeError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM practice_repertoires WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(PracticeError::from))
            .transpose()
    }

    pub fn repertoires(&self) -> Result<Vec<Repertoire>, PracticeError> {
        self.repertoires_for_color(None)
    }

    pub fn repertoires_for_color(
        &self,
        color: Option<Color>,
    ) -> Result<Vec<Repertoire>, PracticeError> {
        let color = color.map(|side| match side {
            Color::White => "w",
            Color::Black => "b",
        });
        let mut statement = self.conn.prepare(
            "SELECT json FROM practice_repertoires WHERE ?1 IS NULL OR color = ?1 ORDER BY updated_at DESC, id",
        )?;
        let rows = statement.query_map([color], |row| row.get::<_, String>(0))?;
        let mut repertoires = Vec::new();
        for row in rows {
            repertoires.push(serde_json::from_str(&row?)?);
        }
        Ok(repertoires)
    }

    /// Rename a repertoire in place, keeping its id so review schedules and active drills remain
    /// attached. Names must be unique per colour (case-insensitive); White and Black may share one.
    pub fn rename_repertoire(&self, id: &str, name: &str) -> Result<Repertoire, PracticeError> {
        let trimmed = validate_repertoire_name(name)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let json: Option<String> = tx
            .query_row(
                "SELECT json FROM practice_repertoires WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(json) = json else {
            return Err(PracticeError::Invalid(format!("unknown repertoire {id}")));
        };
        let mut repertoire: Repertoire = serde_json::from_str(&json)?;
        let color = match repertoire.color {
            Color::White => "w",
            Color::Black => "b",
        };
        let key = trimmed.to_lowercase();
        {
            let mut statement =
                tx.prepare("SELECT json FROM practice_repertoires WHERE color = ?1 AND id != ?2")?;
            let rows = statement.query_map(params![color, id], |row| row.get::<_, String>(0))?;
            for row in rows {
                let other: Repertoire = serde_json::from_str(&row?)?;
                if other.name.trim().to_lowercase() == key {
                    return Err(PracticeError::Invalid(
                        "a repertoire with that name already exists for this colour".to_string(),
                    ));
                }
            }
        }
        repertoire.name = trimmed;
        let updated_json = serde_json::to_string(&repertoire)?;
        tx.execute(
            "UPDATE practice_repertoires SET json = ?2 WHERE id = ?1",
            params![repertoire.id, updated_json],
        )?;
        tx.commit()?;
        Ok(repertoire)
    }

    /// Delete a repertoire and all of its review schedules in one transaction.
    /// Never touches games or any other archive table.
    pub fn delete_repertoire(&self, id: &str) -> Result<bool, PracticeError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM practice_reviews WHERE repertoire_id = ?1",
            [id],
        )?;
        let deleted = tx.execute("DELETE FROM practice_repertoires WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn save_review(
        &self,
        repertoire_id: &str,
        fen: &str,
        uci: &str,
        schedule: &ReviewSchedule,
    ) -> Result<(), PracticeError> {
        // A review saved while its repertoire is being deleted must not leave an orphan row.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM practice_repertoires WHERE id = ?1)",
            [repertoire_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(PracticeError::Invalid(format!(
                "unknown repertoire {repertoire_id}"
            )));
        }
        let json = serde_json::to_string(schedule)?;
        tx.execute(
            "INSERT INTO practice_reviews (repertoire_id, fen, uci, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(repertoire_id, fen, uci) DO UPDATE SET json=excluded.json",
            params![repertoire_id, fen, uci, json],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn review_schedule(
        &self,
        repertoire_id: &str,
        fen: &str,
        uci: &str,
    ) -> Result<Option<ReviewSchedule>, PracticeError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM practice_reviews WHERE repertoire_id=?1 AND fen=?2 AND uci=?3",
                params![repertoire_id, fen, uci],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(PracticeError::from))
            .transpose()
    }

    pub fn due_reviews(
        &self,
        repertoire_id: &str,
        now: i64,
    ) -> Result<Vec<ReviewItem>, PracticeError> {
        let mut statement = self.conn.prepare(
            "SELECT fen, uci, json FROM practice_reviews
             WHERE repertoire_id = ?1
               AND CASE
                   WHEN json_valid(json) AND typeof(json_extract(json, '$.due_at')) = 'integer'
                       THEN json_extract(json, '$.due_at')
                   ELSE -9223372036854775808
               END <= ?2
             ORDER BY fen, uci",
        )?;
        let rows = statement.query_map(params![repertoire_id, now], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut due = Vec::new();
        for row in rows {
            let (fen, uci, json) = row?;
            let schedule: ReviewSchedule = serde_json::from_str(&json)?;
            if schedule.due_at <= now {
                due.push(ReviewItem { fen, uci, schedule });
            }
        }
        Ok(due)
    }

    pub fn cached_tablebase(&self, fen: &str) -> Result<Option<TablebaseResponse>, PracticeError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM practice_tablebase WHERE fen=?1",
                [fen],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(PracticeError::from))
            .transpose()
    }

    pub fn cache_tablebase(
        &self,
        fen: &str,
        response: &TablebaseResponse,
        now: i64,
    ) -> Result<(), PracticeError> {
        let json = serde_json::to_string(response)?;
        self.conn.execute(
            "INSERT INTO practice_tablebase (fen, json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(fen) DO UPDATE SET json=excluded.json, updated_at=excluded.updated_at",
            params![fen, json, now],
        )?;
        Ok(())
    }

    /// Whether practice games from before origins were stored have been matched once.
    pub fn origins_backfilled(&self) -> Result<bool, PracticeError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM practice_settings WHERE key='origins.backfilled')",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn set_origins_backfilled(&self) -> Result<(), PracticeError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO practice_settings (key, value) VALUES ('origins.backfilled', '1')",
            [],
        )?;
        Ok(())
    }

    pub fn tablebase_enabled(&self) -> Result<bool, PracticeError> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM practice_settings WHERE key='tablebase.enabled'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match value {
            Some(value) => Ok(serde_json::from_str(&value)?),
            None => Ok(false),
        }
    }

    pub fn set_tablebase_enabled(&self, enabled: bool) -> Result<(), PracticeError> {
        self.conn.execute(
            "INSERT INTO practice_settings (key, value) VALUES ('tablebase.enabled', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(&enabled)?],
        )?;
        Ok(())
    }
}
