//! Results of the Clock, Calculation and Blunder Shield drills.
//!
//! Puzzle attempts and Woodpecker cycles have their own tables; these drills used to keep only
//! running totals in the webview. Those totals are carried over once per section as a baseline:
//! they have no dates and cannot be tied to a game, so they are never mixed with real results.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::Archive;
use crate::{CoreError, Result};

pub(super) const SCHEMA_V18: &str = "
    CREATE TABLE IF NOT EXISTS training_results (
        id          TEXT PRIMARY KEY NOT NULL,
        section     TEXT NOT NULL,
        drill_id    TEXT NOT NULL,
        game_id     TEXT,
        ply         INTEGER,
        solved      INTEGER,
        score       REAL,
        elapsed_ms  INTEGER,
        details     TEXT NOT NULL,
        finished_at INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_training_results_section
        ON training_results(section, finished_at);
    CREATE INDEX IF NOT EXISTS idx_training_results_game
        ON training_results(game_id) WHERE game_id IS NOT NULL;
    CREATE TABLE IF NOT EXISTS training_baselines (
        section     TEXT PRIMARY KEY NOT NULL,
        completed   INTEGER NOT NULL,
        score_sum   REAL NOT NULL,
        best_score  REAL NOT NULL,
        details     TEXT NOT NULL
    );";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingSection {
    Clock,
    Calculation,
    BlunderShield,
}

impl TrainingSection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Calculation => "calculation",
            Self::BlunderShield => "blunder_shield",
        }
    }
}

/// One finished drill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingResult {
    /// Chosen by the caller, so that sending a result again does not count it twice.
    pub id: String,
    pub section: TrainingSection,
    pub drill_id: String,
    /// The game the position came from. `None` for curated positions.
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub ply: Option<u32>,
    /// `None` for drills that are scored rather than passed or failed.
    #[serde(default)]
    pub solved: Option<bool>,
    /// 0 to 100. `None` for drills that are only passed or failed.
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub elapsed_ms: Option<i64>,
    /// Further numbers of the section, e.g. the move and time parts of a Clock score.
    #[serde(default)]
    pub details: BTreeMap<String, f64>,
    pub finished_at: i64,
}

/// Totals a section kept before results were stored one by one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingBaseline {
    pub completed: u32,
    pub score_sum: f64,
    pub best_score: f64,
    #[serde(default)]
    pub details: BTreeMap<String, f64>,
}

/// What a section adds up to, its baseline included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrainingTotals {
    pub completed: u64,
    /// How many of `completed` come from the baseline and so have no date.
    pub undated: u64,
    pub solved: u64,
    pub score_sum: f64,
    pub best_score: f64,
    /// The sum of each number in [`TrainingResult::details`].
    pub details: BTreeMap<String, f64>,
}

fn invalid(what: &str) -> CoreError {
    CoreError::Invalid(format!("invalid training result: {what}"))
}

fn check_numbers<'a>(numbers: impl IntoIterator<Item = &'a f64>) -> Result<()> {
    if numbers.into_iter().all(|n| n.is_finite() && *n >= 0.0) {
        Ok(())
    } else {
        Err(invalid("numbers must be finite and not negative"))
    }
}

/// Delete the results of a game stored as `primary`. Must run before the game row is deleted,
/// which deletes its alternate ids as well.
pub(super) fn delete_for_game(conn: &Connection, primary: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM training_results WHERE game_id = ?1
            OR game_id IN (SELECT alt_id FROM game_alt_ids WHERE game_id = ?1)",
        [primary],
    )?;
    Ok(())
}

impl Archive {
    /// Store one finished drill. An id that is already stored is left as it is. Returns `false`,
    /// storing nothing, when the drill's game has been deleted in the meantime.
    pub fn record_training_result(&self, result: &TrainingResult) -> Result<bool> {
        if result.id.trim().is_empty() || result.drill_id.trim().is_empty() {
            return Err(invalid("it needs an id and a drill"));
        }
        if result.score.is_some_and(|score| score > 100.0) {
            return Err(invalid("the score is above 100"));
        }
        if result.finished_at <= 0 || result.elapsed_ms.is_some_and(|ms| ms < 0) {
            return Err(invalid("the time is out of range"));
        }
        check_numbers(result.score.iter().chain(result.details.values()))?;

        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut game_id = result.game_id.clone();
        if let Some(id) = &result.game_id {
            match self.resolve_id(id)? {
                Some(primary) => game_id = Some(primary.0),
                None => {
                    let deleted = tx
                        .prepare_cached("SELECT 1 FROM deleted_game_ids WHERE id = ?1")?
                        .query_row([id], |_| Ok(()))
                        .optional()?
                        .is_some();
                    if deleted {
                        return Ok(false);
                    }
                }
            }
        }
        tx.execute(
            "INSERT OR IGNORE INTO training_results
                (id, section, drill_id, game_id, ply, solved, score, elapsed_ms, details, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                result.id,
                result.section.as_str(),
                result.drill_id,
                game_id,
                result.ply,
                result.solved,
                result.score,
                result.elapsed_ms,
                serde_json::to_string(&result.details)?,
                result.finished_at,
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Carry over the totals `section` kept before. Only the first call for a section counts;
    /// returns whether this was it.
    pub fn import_training_baseline(
        &self,
        section: TrainingSection,
        baseline: &TrainingBaseline,
    ) -> Result<bool> {
        check_numbers(
            [&baseline.score_sum, &baseline.best_score]
                .into_iter()
                .chain(baseline.details.values()),
        )?;
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO training_baselines
                (section, completed, score_sum, best_score, details)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                section.as_str(),
                baseline.completed,
                baseline.score_sum,
                baseline.best_score,
                serde_json::to_string(&baseline.details)?,
            ],
        )?;
        Ok(added > 0)
    }

    pub fn training_totals(&self, section: TrainingSection) -> Result<TrainingTotals> {
        // One transaction, so a result saved by another process cannot land between the reads.
        let tx = self.conn.unchecked_transaction()?;
        let section = section.as_str();
        let mut totals = tx.query_row(
            "SELECT COUNT(*), COALESCE(SUM(solved), 0), COALESCE(SUM(score), 0.0),
                    COALESCE(MAX(score), 0.0)
             FROM training_results WHERE section = ?1",
            [section],
            |row| {
                Ok(TrainingTotals {
                    completed: row.get::<_, i64>(0)?.unsigned_abs(),
                    solved: row.get::<_, i64>(1)?.unsigned_abs(),
                    score_sum: row.get(2)?,
                    best_score: row.get(3)?,
                    ..TrainingTotals::default()
                })
            },
        )?;
        {
            let mut statement = tx.prepare(
                "SELECT part.key, SUM(part.value)
                 FROM training_results r, json_each(r.details) part
                 WHERE r.section = ?1 GROUP BY part.key",
            )?;
            let rows = statement.query_map([section], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for row in rows {
                let (key, sum): (String, f64) = row?;
                totals.details.insert(key, sum);
            }
        }
        let baseline: Option<(u32, f64, f64, String)> = tx
            .query_row(
                "SELECT completed, score_sum, best_score, details
                 FROM training_baselines WHERE section = ?1",
                [section],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if let Some((completed, score_sum, best_score, details)) = baseline {
            totals.undated = u64::from(completed);
            totals.completed += totals.undated;
            totals.score_sum += score_sum;
            totals.best_score = totals.best_score.max(best_score);
            for (key, sum) in serde_json::from_str::<BTreeMap<String, f64>>(&details)? {
                *totals.details.entry(key).or_default() += sum;
            }
        }
        Ok(totals)
    }
}
