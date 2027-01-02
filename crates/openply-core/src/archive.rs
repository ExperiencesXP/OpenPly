//! The archive of record: one SQLite file (WAL mode) shared by the desktop app and the
//! `openply-link` native host, which may both have it open at once.
//!
//! Layout notes: `games` carries one indexed column per [`GameQuery`] filter plus the whole
//! [`Game`] as JSON (so a row can be read back without reassembly); `game_alt_ids` maps every
//! id the game is known under to its primary id (dedupe in both directions); `tags`, `evals`
//! and `analyses` are keyed by game and profile.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use serde::de::DeserializeOwned;

mod accounts;
mod analysis;
mod dedupe;
mod games;
mod provenance;
mod query;
mod review;
mod schema;
mod training;

pub use accounts::{AccountGames, AccountSyncCheckpoint};
pub use analysis::StaleAnalysisRow;
pub use games::{ImportMode, OwnerResult, OwnerSide, PgnEditAnalysis, UpsertOutcome, UpsertResult};
pub use provenance::{LOCAL_ONLY_PGN_MARKER, mark_pgn_local_only, pgn_is_local_only};
pub use query::{GameQuery, GameRevision, GameSort, GameSummary};
pub use review::{
    AnalysisStudy, DecisionEntry, ReviewBookmark, ReviewProgress, ReviewStatus, StudyMove,
    StudySourceGame, StudyTree,
};
pub use schema::{SCHEMA_VERSION, WOODPECKER_SCHEMA};
pub use training::{TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals};

use schema::{
    clear_invented_think_times, ensure_summary_indexes, migrate, separate_misfiled_chesscom_games,
    separate_uuid_named_chesscom_games, table_exists,
};

use crate::{CoreError, Result};

/// How long a writer waits for the other process's lock before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Archive {
    pub(super) conn: rusqlite::Connection,
}

/// Query-time owner derivation. An explicit per-game `owner_override` takes precedence when set.
/// Otherwise practice games derive from their stored colour, and chess.com/Lichess games match
/// owner-flagged accounts on the same platform case-insensitively (covering pasted PGNs whose
/// Site/Link identified the server).
pub(super) const OWNER_SIDE_SQL: &str = "CASE \
    WHEN g.owner_override IN ('white', 'black', 'both', 'neither') THEN g.owner_override \
    WHEN g.platform = 'practice' AND g.user_color = 'w' THEN 'white' \
    WHEN g.platform = 'practice' AND g.user_color = 'b' THEN 'black' \
    ELSE CASE \
        WHEN EXISTS (SELECT 1 FROM accounts aw WHERE aw.platform = g.platform AND aw.is_owner = 1 \
                        AND lower(aw.username) = g.white_l) \
        THEN CASE \
            WHEN EXISTS (SELECT 1 FROM accounts ab WHERE ab.platform = g.platform AND ab.is_owner = 1 \
                            AND lower(ab.username) = g.black_l) \
            THEN 'both' ELSE 'white' END \
        WHEN EXISTS (SELECT 1 FROM accounts ab WHERE ab.platform = g.platform AND ab.is_owner = 1 \
                        AND lower(ab.username) = g.black_l) \
        THEN 'black' \
        ELSE 'neither' END \
    END";

/// Which stored analysis is a game's best: complete before partial, then deepest, then longer
/// timed search budget, then newest, then by profile id so the game list and
/// [`Archive::get_analysis`] always agree on the row (the list's accuracy and revision describe
/// the analysis a review or report reads).
pub(super) const BEST_ANALYSIS_ORDER: &str = "(status = 'complete') DESC, depth DESC, \
    COALESCE(CASE WHEN json_valid(json) THEN json_extract(json, '$.search_ms') END, 0) DESC, \
    created_at DESC, profile_id ASC";
pub(super) const BEST_ANALYSIS_ORDER_A2: &str = "(a2.status = 'complete') DESC, a2.depth DESC, \
    COALESCE(CASE WHEN json_valid(a2.json) THEN json_extract(a2.json, '$.search_ms') END, 0) DESC, \
    a2.created_at DESC, a2.profile_id ASC";

/// The few facts whole-archive queries need from the stored JSON, answered from the indexes
/// [`ensure_summary_indexes`] builds so they never read the JSON itself (tens of kilobytes per
/// game). SQLite only uses an indexed expression when the query spells it the same way, hence the
/// shared constants, written for the aliases `an` (analyses) and `og` (games). `json_valid` keeps
/// one unreadable row from failing the index, and with it the archive.
pub(super) const ACCURACY_SQL: &str =
    "CASE WHEN json_valid(an.json) THEN json_extract(an.json, '$.accuracy') END";
pub(super) const SEARCH_MS_SQL: &str =
    "CASE WHEN json_valid(as2.json) THEN json_extract(as2.json, '$.search_ms') END";
pub(super) const RULES_VERSION_SQL: &str = "CASE WHEN json_valid(an.json) \
    THEN COALESCE(json_extract(an.json, '$.grading.rules_version'), '') END";
pub(super) const ORIGIN_SQL: &str =
    "CASE WHEN json_valid(og.game_json) THEN json_extract(og.game_json, '$.origin') END";
pub(super) const BOOK_VERSION_SQL: &str =
    "CASE WHEN json_valid(game_json) THEN json_extract(game_json, '$.opening.book_version') END";

impl Archive {
    /// Open (creating and migrating if needed) the archive at `path`. Enables WAL and a busy
    /// timeout so the app and the link host can share it.
    pub fn open(path: &Path) -> Result<Archive> {
        Archive::from_connection(Connection::open(path)?)
    }

    /// Independent reader for an already open, migrated archive. No DDL or writer lock.
    /// The optional memory map is file-backed and released when the reader drops.
    pub fn open_read_only(path: &Path, map_bytes: u32) -> Result<Archive> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        if map_bytes > 0 {
            // Mapping is an optimisation only. SQLite can decline it on some systems.
            let _ = conn.pragma_update(None, "mmap_size", map_bytes);
        }
        Ok(Archive { conn })
    }

    /// Reader for a program that only visits the archive (`openply-mcp`): never creates, migrates,
    /// checkpoints or writes it, and refuses any schema but the one this build knows.
    pub fn open_visitor(path: &Path) -> Result<Archive> {
        let archive = Self::open_read_only(path, 0)?;
        archive.conn.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )?;
        archive.conn.pragma_update(None, "query_only", "ON")?;
        let found = archive.schema_version()?;
        if found > SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        if found < SCHEMA_VERSION {
            return Err(CoreError::Invalid(format!(
                "archive schema version {found} is older than this build reads ({SCHEMA_VERSION})"
            )));
        }
        Ok(archive)
    }

    /// Pin a read transaction immediately so parallel readers can verify they all
    /// started between the same two commits. Dropping the archive releases it.
    pub fn open_read_snapshot(path: &Path, map_bytes: u32) -> Result<Archive> {
        let archive = Self::open_read_only(path, map_bytes)?;
        // BEGIN alone is deferred until the first read.
        archive
            .conn
            .execute_batch("BEGIN; SELECT 1 FROM sqlite_schema LIMIT 1;")?;
        Ok(archive)
    }

    pub fn open_in_memory() -> Result<Archive> {
        Archive::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Archive> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // The per-game statements below are cached: compiling one, with the triggers it fires,
        // costs more than running it, and imports and archive scans run them for every game.
        conn.set_prepared_statement_cache_capacity(32);
        // `journal_mode` answers with a row; in-memory databases report "memory" instead of WAL.
        // Switching a new file to WAL while another process opens it can answer SQLITE_BUSY
        // without consulting the busy handler, so that one step is retried for the same budget.
        let started = std::time::Instant::now();
        loop {
            match conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
                row.get::<_, String>(0)
            }) {
                Ok(_mode) => break,
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if error.code == rusqlite::ErrorCode::DatabaseBusy
                        && started.elapsed() < BUSY_TIMEOUT =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.into()),
            }
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&conn)?;
        ensure_summary_indexes(&conn)?;
        // Tidying up: when it cannot run now, the next start tries again.
        let _ = clear_invented_think_times(&conn);
        let _ = separate_misfiled_chesscom_games(&conn);
        let _ = separate_uuid_named_chesscom_games(&conn);
        Ok(Archive { conn })
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Settings are a flat key -> JSON value store (UI preferences, class labels, engine choice).
    pub fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        match raw {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    pub fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.set_settings(&[(key, value.clone())])
    }

    /// Commit a group of settings as one change, including when multiple clients share the archive.
    pub fn set_settings(&self, settings: &[(&str, serde_json::Value)]) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;
            for (key, value) in settings {
                upsert.execute(rusqlite::params![*key, serde_json::to_string(value)?])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in values {
        if value.is_empty() {
            continue;
        }
        if seen.insert(value.clone()) {
            out.push(value);
        }
    }
    out
}

pub(super) fn enum_text<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(text) => Ok(text),
        other => Err(CoreError::Invalid(format!(
            "expected an enum string in the archive row, got {other}"
        ))),
    }
}

pub(super) fn enum_from_text<T: DeserializeOwned>(text: &str) -> Result<T> {
    Ok(serde_json::from_value(serde_json::Value::String(
        text.to_string(),
    ))?)
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failed_batch_preserves_previous_settings_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();
        archive.set_setting("theme", &json!("dark")).unwrap();
        archive
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_voice BEFORE INSERT ON settings WHEN NEW.key = 'voice'
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        assert!(
            archive
                .set_settings(&[("theme", json!("light")), ("voice", json!(true))])
                .is_err()
        );
        drop(archive);

        let archive = Archive::open(&path).unwrap();
        assert_eq!(archive.get_setting("theme").unwrap(), Some(json!("dark")));
        assert_eq!(archive.get_setting("voice").unwrap(), None);
    }
}
