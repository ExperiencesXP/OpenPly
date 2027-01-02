//! Archive SQLite schema definitions, forward-only migrations, summary indexes and
//! one-time data maintenance steps.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use super::accounts::merge_account_variants;
use super::query::folded_opening_sql;
use super::{
    ACCURACY_SQL, BOOK_VERSION_SQL, ORIGIN_SQL, RULES_VERSION_SQL, SEARCH_MS_SQL, enum_text,
    provenance, training, unique,
};
use crate::ids::{chesscom_uuid_link, content_ids_for_game};
use crate::timecontrol::clock_differences;
use crate::{CoreError, Game, GameAnalysis, Platform, Result};

/// Archive schema version written by this build. Migrations are forward-only.
pub const SCHEMA_VERSION: i64 = 18;

/// Shared with standalone puzzle stores, which can also open without the Library.
pub const WOODPECKER_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS woodpecker_sets (
    id INTEGER PRIMARY KEY,
    options TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS woodpecker_items (
    set_id INTEGER NOT NULL REFERENCES woodpecker_sets(id) ON DELETE CASCADE,
    slot INTEGER NOT NULL,
    puzzle TEXT NOT NULL,
    PRIMARY KEY (set_id, slot)
);
CREATE TABLE IF NOT EXISTS woodpecker_cycles (
    set_id INTEGER NOT NULL REFERENCES woodpecker_sets(id) ON DELETE CASCADE,
    cycle INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    pending_ms INTEGER NOT NULL DEFAULT 0,
    step INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (set_id, cycle)
);
CREATE TABLE IF NOT EXISTS woodpecker_results (
    set_id INTEGER NOT NULL,
    cycle INTEGER NOT NULL,
    slot INTEGER NOT NULL,
    solved INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    played_at INTEGER NOT NULL,
    PRIMARY KEY (set_id, cycle, slot),
    FOREIGN KEY (set_id, cycle) REFERENCES woodpecker_cycles(set_id, cycle) ON DELETE CASCADE,
    FOREIGN KEY (set_id, slot) REFERENCES woodpecker_items(set_id, slot) ON DELETE CASCADE
);
"#;

const SCHEMA_V1: &str = r#"
CREATE TABLE games (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    platform TEXT NOT NULL,
    external_id TEXT,
    url TEXT,
    white_name TEXT NOT NULL,
    white_l TEXT NOT NULL,
    white_rating INTEGER,
    white_title TEXT,
    black_name TEXT NOT NULL,
    black_l TEXT NOT NULL,
    black_rating INTEGER,
    black_title TEXT,
    user_color TEXT,
    result TEXT NOT NULL,
    termination TEXT,
    speed TEXT,
    speed_origin TEXT NOT NULL,
    time_control_raw TEXT NOT NULL,
    initial_ms INTEGER NOT NULL,
    increment_ms INTEGER NOT NULL,
    delay_ms INTEGER NOT NULL,
    delay_kind TEXT NOT NULL,
    periods TEXT NOT NULL,
    daily_seconds INTEGER,
    rated INTEGER,
    started_at INTEGER,
    initial_fen TEXT NOT NULL,
    ply_count INTEGER NOT NULL,
    opening_eco TEXT,
    opening_name TEXT,
    opening_book_plies INTEGER,
    pgn TEXT NOT NULL,
    favourite INTEGER NOT NULL DEFAULT 0,
    imported_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    game_json TEXT NOT NULL
);
CREATE INDEX idx_games_started_at ON games(started_at);
CREATE INDEX idx_games_platform ON games(platform);
CREATE INDEX idx_games_speed ON games(speed);
CREATE INDEX idx_games_result ON games(result);
CREATE INDEX idx_games_user_color ON games(user_color);
CREATE INDEX idx_games_favourite ON games(favourite);
CREATE INDEX idx_games_opening_eco ON games(opening_eco);

CREATE TABLE game_alt_ids (
    alt_id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE
);
CREATE INDEX idx_alt_ids_game ON game_alt_ids(game_id);

CREATE TABLE tags (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (game_id, tag)
);
CREATE INDEX idx_tags_tag ON tags(tag);

CREATE TABLE evals (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    depth INTEGER NOT NULL,
    json TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (game_id, profile_id)
);

CREATE TABLE analyses (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    status TEXT NOT NULL,
    depth INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    json TEXT NOT NULL,
    PRIMARY KEY (game_id, profile_id)
);

CREATE TABLE accounts (
    platform TEXT NOT NULL,
    username TEXT NOT NULL,
    synced_until INTEGER,
    last_sync_at INTEGER,
    enabled INTEGER NOT NULL,
    PRIMARY KEY (platform, username)
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// Backend-specific evaluation answers shared by every game with the same position.
const SCHEMA_V2: &str = r#"
CREATE TABLE position_cache (
    fen TEXT PRIMARY KEY,
    json TEXT NOT NULL
);
"#;

/// Owner identity lives on accounts, not on imported games. Existing linked accounts were all
/// imported as the user's own, so the migration opts them in explicitly.
const SCHEMA_V3: &str = r#"
ALTER TABLE accounts ADD COLUMN is_owner INTEGER NOT NULL DEFAULT 1;
CREATE INDEX idx_accounts_owner ON accounts(platform, is_owner, username);
"#;

/// Practice games were stored as over-the-board games before the platform existed; correct both
/// the indexed column and the JSON payload so old rows list, filter and derive their owner like
/// games created after the fix.
const SCHEMA_V4: &str = r#"
UPDATE games SET
    platform = 'practice',
    game_json = json_set(game_json, '$.platform', 'practice')
WHERE platform = 'otb'
  AND EXISTS (SELECT 1 FROM tags t WHERE t.game_id = games.id AND lower(t.tag) = 'practice');
"#;

/// Review bookmarks: saved positions with the user's note and named variation branches. They are
/// the user's own analysis, so they live in the archive of record rather than in the webview.
/// `game_id` is kept as given (no foreign key) so a bookmark survives a re-import of its game;
/// deleting the game ([`Archive::delete_games`]) removes it.
const SCHEMA_V5: &str = r#"
CREATE TABLE IF NOT EXISTS review_bookmarks (
    game_id TEXT NOT NULL,
    ply INTEGER NOT NULL,
    sort_order INTEGER NOT NULL,
    position TEXT NOT NULL,
    game TEXT NOT NULL,
    note TEXT NOT NULL,
    branches TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (game_id, ply)
);
"#;

/// Resumable review sessions: tracks which key moments, variations, and coach explanations the
/// user has actually examined, independent of engine-analysis coverage.
const SCHEMA_V9: &str = r#"
CREATE TABLE IF NOT EXISTS review_progress (
    game_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    key_moments_total INTEGER NOT NULL DEFAULT 0,
    examined_plies TEXT NOT NULL DEFAULT '[]',
    examined_variations TEXT NOT NULL DEFAULT '[]',
    examined_explanations TEXT NOT NULL DEFAULT '[]',
    last_ply INTEGER,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_review_progress_status ON review_progress(status);
"#;

/// Engine evaluations kept across a PGN edit that changed the moves: the positions the edited
/// game still reaches, keyed by FEN and seeding the next analysis run. Cleared as soon as full
/// evals for the edited game are stored. One row per (game, engine profile), shaped like `evals`.
const SCHEMA_V10: &str = r#"
CREATE TABLE IF NOT EXISTS retained_evals (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    json TEXT NOT NULL,
    PRIMARY KEY (game_id, profile_id)
);
"#;

/// Content revisions (see [`GameRevision`]). One counter shared by games and analyses; the
/// triggers stamp a row on insert and whenever an update changes its content, so a re-import that
/// stores an identical row keeps its revision and the caches keyed by it stay warm.
const SCHEMA_V12_REVISIONS: &str = r#"
CREATE TABLE IF NOT EXISTS revision_counter (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT OR IGNORE INTO revision_counter (id, value) VALUES (1, 0);

CREATE TRIGGER IF NOT EXISTS games_revision_on_insert AFTER INSERT ON games
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE games SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS games_revision_on_update AFTER UPDATE ON games
WHEN NEW.revision IS OLD.revision
 AND (NEW.game_json IS NOT OLD.game_json OR NEW.owner_override IS NOT OLD.owner_override)
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE games SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;

CREATE TRIGGER IF NOT EXISTS analyses_revision_on_insert AFTER INSERT ON analyses
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE analyses SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS analyses_revision_on_update AFTER UPDATE ON analyses
WHEN NEW.revision IS OLD.revision
 AND (NEW.json IS NOT OLD.json OR NEW.status IS NOT OLD.status OR NEW.depth IS NOT OLD.depth)
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE analyses SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
"#;

/// Persistent decision journal and calibration learning record.
const SCHEMA_V13: &str = r#"
CREATE TABLE IF NOT EXISTS decision_journal (
    id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL,
    ply INTEGER NOT NULL,
    fen TEXT NOT NULL,
    color TEXT NOT NULL,
    user_eval TEXT NOT NULL,
    candidate_uci TEXT NOT NULL,
    candidate_san TEXT NOT NULL,
    confidence INTEGER NOT NULL,
    reasoning TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT '[]',
    revealed_at INTEGER,
    engine_best_uci TEXT,
    engine_best_san TEXT,
    engine_eval_cp INTEGER,
    engine_eval_label TEXT,
    played_uci TEXT,
    played_san TEXT,
    played_class TEXT,
    coach_summary TEXT,
    matched_best INTEGER,
    eval_accurate INTEGER,
    missed_defense INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_decision_journal_game ON decision_journal(game_id, ply);
CREATE INDEX IF NOT EXISTS idx_decision_journal_created ON decision_journal(created_at DESC);
"#;

pub(super) fn migrate(conn: &Connection) -> Result<()> {
    let schema_version = |conn: &Connection| -> Result<i64> {
        let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if found > SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        Ok(found)
    };
    if schema_version(conn)? < SCHEMA_VERSION {
        // Several processes open the same archive (the app, the link host, the practice store).
        // Take the write lock first and read the version again under it: another process may have
        // migrated in the meantime, and several steps (`CREATE TABLE`, `ADD COLUMN`) cannot run
        // twice.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let found = schema_version(&tx)?;
        if found == SCHEMA_VERSION {
            return Ok(());
        }
        if found < 1 {
            tx.execute_batch(SCHEMA_V1)?;
        }
        if found < 2 {
            tx.execute_batch(SCHEMA_V2)?;
        }
        if found < 3 {
            tx.execute_batch(SCHEMA_V3)?;
        }
        if found < 4 {
            // A pre-archive database may have only accounts; there is nothing to fix without games.
            let has_games: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'games')",
                [],
                |row| row.get(0),
            )?;
            if has_games {
                tx.execute_batch(SCHEMA_V4)?;
            }
        }
        if found < 5 {
            tx.execute_batch(SCHEMA_V5)?;
        }
        if found < 6 {
            tx.execute_batch("ALTER TABLE accounts ADD COLUMN sync_checkpoint TEXT;")?;
        }
        if found < 7 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS original_game_pgns (
                    game_id TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                    pgn TEXT NOT NULL
                );",
            )?;
        }
        if found < 8 {
            let has_games: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'games')",
                [],
                |row| row.get(0),
            )?;
            let has_col: bool = if has_games {
                tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_table_info('games') WHERE name = 'owner_override')",
                    [],
                    |row| row.get(0),
                )?
            } else {
                true
            };
            if !has_col {
                tx.execute_batch("ALTER TABLE games ADD COLUMN owner_override TEXT;")?;
            }
        }
        if found < 9 {
            tx.execute_batch(SCHEMA_V9)?;
        }
        if found < 10 {
            tx.execute_batch(SCHEMA_V10)?;
        }
        if found < 11 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS analysis_studies (
                    id TEXT PRIMARY KEY NOT NULL,
                    study TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );",
            )?;
        }
        if found < 12 {
            for table in ["games", "analyses"] {
                if table_exists(&tx, table)? && !column_exists(&tx, table, "revision")? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;"
                    ))?;
                }
            }
            if table_exists(&tx, "games")? && table_exists(&tx, "analyses")? {
                tx.execute_batch(SCHEMA_V12_REVISIONS)?;
            }
        }
        if found < 13 {
            tx.execute_batch(SCHEMA_V13)?;
        }
        if found < 14 {
            tx.execute_batch(WOODPECKER_SCHEMA)?;
        }
        if found < 15 && table_exists(&tx, "accounts")? {
            merge_account_variants(&tx)?;
        }
        if found < 16 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS deleted_game_ids (
                    id TEXT PRIMARY KEY NOT NULL, game_id TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS deleted_game_lookup ON deleted_game_ids(game_id);",
            )?;
        }
        if found < 17 {
            tx.execute_batch(provenance::SCHEMA_V17)?;
            provenance::backfill(&tx)?;
        }
        if found < 18 {
            tx.execute_batch(training::SCHEMA_V18)?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(())
}

/// Indexes that answer the library list, the accuracy sort and the stale-grade check without
/// reading the JSON of any game or analysis. They hold derived data only, so they are not a schema
/// version: an older build opens the archive as before and keeps them up to date.
pub(super) fn ensure_summary_indexes(conn: &Connection) -> Result<()> {
    let accuracy = ACCURACY_SQL.replace("an.", "");
    let rules_version = RULES_VERSION_SQL.replace("an.", "");
    let search_ms = SEARCH_MS_SQL.replace("as2.", "");
    let origin = ORIGIN_SQL.replace("og.", "");
    if table_exists(conn, "analyses")? {
        let summary_sql = format!(
            "CREATE INDEX idx_analyses_summary ON analyses(\n\
                 game_id, status, depth, {search_ms}, created_at, profile_id, {accuracy}, {rules_version})"
        );
        let summary_matches = |conn: &Connection| -> Result<bool> {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_analyses_summary'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(existing.as_deref() == Some(summary_sql.as_str()))
        };
        if !summary_matches(conn)? {
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            if !summary_matches(&tx)? {
                tx.execute_batch(&format!(
                    "DROP INDEX IF EXISTS idx_analyses_summary;\n{summary_sql};"
                ))?;
            }
            tx.commit()?;
        }
        conn.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS idx_analyses_search_ms ON analyses(
                 game_id, profile_id, {search_ms})
             WHERE {search_ms} IS NOT NULL;"
        ))?;
    }
    if table_exists(conn, "games")? {
        conn.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS idx_games_origin ON games(id, {origin})
             WHERE {origin} IS NOT NULL;"
        ))?;
        // Lets every launch see that no game needs a new opening name.
        conn.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS idx_games_opening_book ON games({BOOK_VERSION_SQL});"
        ))?;
        // Everything the Library's searches and newest-first list look at, ordered newest-first so
        // paged lists stop after `LIMIT` rows without sorting or reading the `games` table.
        // Changing `OPENING_FOLDS` needs a new index name, or this one no longer fits the query.
        let opening = folded_opening_sql().replace("g.", "");
        let search_sql = format!(
            "CREATE INDEX idx_games_search ON games(\n\
                 started_at DESC, id ASC, opening_eco, {opening}, white_rating, black_rating,\n\
                 white_l, black_l, platform, user_color, owner_override,\n\
                 speed, result, favourite)"
        );
        let search_matches = |conn: &Connection| -> Result<bool> {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_games_search'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(existing.as_deref() == Some(search_sql.as_str()))
        };
        if !search_matches(conn)? {
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            if !search_matches(&tx)? {
                tx.execute_batch(&format!(
                    "DROP INDEX IF EXISTS idx_games_search;\n{search_sql};"
                ))?;
            }
            tx.commit()?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_games_oldest ON games(
                 (started_at IS NULL), started_at ASC, id ASC);",
        )?;
    }
    if table_exists(conn, "tags")? {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_tags_lower_tag ON tags(lower(tag), game_id);",
        )?;
    }
    if table_exists(conn, "accounts")? {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_accounts_owner_lower
             ON accounts(platform, is_owner, lower(username));",
        )?;
    }
    Ok(())
}

const THINK_TIMES_CLEARED: &str = "maintenance.invented_think_times_cleared";

/// Until 0.3.0-3, imports worked out think times from the clocks of correspondence games and of
/// games without a time control, where the clocks do not tell. Forget those once, in the games and
/// in their analyses; recorded think times stay. Data only, so not a schema version.
pub(super) fn clear_invented_think_times(conn: &Connection) -> Result<()> {
    for table in ["settings", "games", "analyses"] {
        if !table_exists(conn, table)? {
            return Ok(());
        }
    }
    let done = |conn: &Connection| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)",
            [THINK_TIMES_CLEARED],
            |row| row.get(0),
        )?)
    };
    if done(conn)? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if done(&tx)? {
        return Ok(());
    }
    let ids: Vec<String> = tx
        .prepare(
            "SELECT id FROM games WHERE daily_seconds IS NOT NULL
                 OR speed IN ('daily', 'correspondence') OR (initial_ms = 0 AND increment_ms = 0)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let json: String =
            tx.query_row("SELECT game_json FROM games WHERE id = ?1", [&id], |row| {
                row.get(0)
            })?;
        let Ok(mut game) = serde_json::from_str::<Game>(&json) else {
            continue;
        };
        let control = &game.time_control;
        if control.is_known() && !control.is_correspondence() {
            continue;
        }
        let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
        let first = game.side_to_move_at_start();
        let as_if_from_zero = clock_differences(&clocks, first, 0, 0);
        let as_if_running =
            clock_differences(&clocks, first, control.initial_ms, control.increment_ms);
        let mut cleared: HashMap<u64, u64> = HashMap::new();
        for ((record, zero), running) in game
            .moves
            .iter_mut()
            .zip(as_if_from_zero)
            .zip(as_if_running)
        {
            if let Some(think) = record.think_ms
                && (record.think_ms == zero || record.think_ms == running)
            {
                cleared.insert(u64::from(record.ply), think);
                record.think_ms = None;
            }
        }
        if cleared.is_empty() {
            continue;
        }
        tx.execute(
            "UPDATE games SET game_json = ?1 WHERE id = ?2",
            rusqlite::params![serde_json::to_string(&game)?, id],
        )?;
        let analyses: Vec<(i64, String)> = tx
            .prepare("SELECT rowid, json FROM analyses WHERE game_id = ?1")?
            .query_map([&id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (row, json) in analyses {
            let Ok(mut analysis) = serde_json::from_str::<GameAnalysis>(&json) else {
                continue;
            };
            for ply in &mut analysis.plies {
                if ply.think_ms.is_some()
                    && ply.think_ms == cleared.get(&u64::from(ply.ply)).copied()
                {
                    ply.think_ms = None;
                }
            }
            tx.execute(
                "UPDATE analyses SET json = ?1 WHERE rowid = ?2",
                rusqlite::params![serde_json::to_string(&analysis)?, row],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'true')",
        [THINK_TIMES_CLEARED],
    )?;
    tx.commit()?;
    Ok(())
}

const CHESSCOM_GAMES_SEPARATED: &str = "maintenance.misfiled_chesscom_games_separated";

/// Until 0.3.0-4, the digits at the start of a Chess.com uuid were taken for a game number. Games
/// whose uuids start alike were filed as copies of one of them, or skipped as copies of a deleted
/// one. Forget the numbers that belong to other games once, and let the next sync read every month
/// again: it stores the games that are missing. Data only, so not a schema version.
pub(super) fn separate_misfiled_chesscom_games(conn: &Connection) -> Result<()> {
    for table in ["settings", "games", "deleted_game_ids"] {
        if !table_exists(conn, table)? {
            return Ok(());
        }
    }
    let done = |conn: &Connection| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)",
            [CHESSCOM_GAMES_SEPARATED],
            |row| row.get(0),
        )?)
    };
    if done(conn)? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if done(&tx)? {
        return Ok(());
    }
    // Both ids are Chess.com game numbers, and not the same one.
    let other_number = |known: &str| {
        format!(
            "{known} GLOB 'chesscom:[0-9]*' AND substr({known}, 10) NOT GLOB '*[^0-9]*'
             AND game_id GLOB 'chesscom:[0-9]*' AND substr(game_id, 10) NOT GLOB '*[^0-9]*'
             AND {known} != game_id"
        )
    };
    let ids: Vec<String> = tx
        .prepare(&format!(
            "SELECT DISTINCT game_id FROM game_alt_ids WHERE {}",
            other_number("alt_id")
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut separated = tx.execute(
        &format!("DELETE FROM deleted_game_ids WHERE {}", other_number("id")),
        [],
    )?;
    for id in ids {
        let json: String =
            tx.query_row("SELECT game_json FROM games WHERE id = ?1", [&id], |row| {
                row.get(0)
            })?;
        let Ok(mut game) = serde_json::from_str::<Game>(&json) else {
            continue;
        };
        // Nothing tells which of the uuids and content ids came from another game. Its own follow
        // from the game, and the next sync adds its uuid.
        game.alternate_ids = unique(content_ids_for_game(&game));
        tx.execute(
            "UPDATE games SET game_json = ?1 WHERE id = ?2",
            rusqlite::params![serde_json::to_string(&game)?, id],
        )?;
        tx.execute("DELETE FROM game_alt_ids WHERE game_id = ?1", [&id])?;
        for alias in &game.alternate_ids {
            tx.execute(
                "INSERT OR IGNORE INTO game_alt_ids (alt_id, game_id) VALUES (?1, ?2)",
                [alias, &id],
            )?;
        }
        separated += 1;
    }
    if separated > 0 {
        tx.execute(
            "UPDATE accounts SET sync_checkpoint = NULL WHERE platform = ?1",
            [enum_text(&Platform::ChessCom)?],
        )?;
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'true')",
        [CHESSCOM_GAMES_SEPARATED],
    )?;
    tx.commit()?;
    Ok(())
}

const UUID_NAMED_GAMES_SEPARATED: &str = "maintenance.uuid_named_chesscom_games_separated";

/// [`separate_misfiled_chesscom_games`] knows a wrong number by the real one beside it. A game
/// imported from a PGN has no real one: the digits its uuid starts with became its own id, and the
/// games whose uuids start alike were filed as copies of it. Forget what belongs to those, once,
/// and let the next sync bring them back. Nothing is deleted: the game keeps its id, and with it its
/// analysis and notes.
pub(super) fn separate_uuid_named_chesscom_games(conn: &Connection) -> Result<()> {
    for table in ["settings", "games", "deleted_game_ids"] {
        if !table_exists(conn, table)? {
            return Ok(());
        }
    }
    let done = |conn: &Connection| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)",
            [UUID_NAMED_GAMES_SEPARATED],
            |row| row.get(0),
        )?)
    };
    if done(conn)? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if done(&tx)? {
        return Ok(());
    }
    let linked: Vec<(String, String, String)> = tx
        .prepare(
            "SELECT id, url, game_json FROM games
             WHERE url LIKE '%chess.com%/game/%-%-%-%-%'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut separated = 0;
    for (id, url, json) in linked {
        let Some((uuid, Some(old_id))) = chesscom_uuid_link(&url) else {
            continue;
        };
        let Ok(mut game) = serde_json::from_str::<Game>(&json) else {
            continue;
        };
        if id != old_id && !game.alternate_ids.contains(&old_id) {
            continue;
        }
        // The first content id is the one the game was stored with. It differs from today's when
        // the PGN has another date or was edited here.
        let first = game
            .alternate_ids
            .iter()
            .find(|alias| alias.starts_with("pgn:"))
            .cloned();
        let own: Vec<String> = unique(
            first
                .into_iter()
                .chain(content_ids_for_game(&game))
                .chain([format!("chesscom:{uuid}")]),
        )
        .into_iter()
        .filter(|alias| *alias != id)
        .collect();
        let foreign: Vec<String> = std::mem::replace(&mut game.alternate_ids, own)
            .into_iter()
            .filter(|alias| !game.alternate_ids.contains(alias))
            .collect();
        if foreign.is_empty() {
            continue;
        }
        tx.execute(
            "UPDATE games SET game_json = ?1 WHERE id = ?2",
            rusqlite::params![serde_json::to_string(&game)?, id],
        )?;
        tx.execute("DELETE FROM game_alt_ids WHERE game_id = ?1", [&id])?;
        for alias in &game.alternate_ids {
            tx.execute(
                "INSERT OR IGNORE INTO game_alt_ids (alt_id, game_id) VALUES (?1, ?2)",
                [alias, &id],
            )?;
        }
        // These keep the id they were given, which has to lead to this game as before.
        for alias in &foreign {
            for table in ["review_bookmarks", "review_progress", "decision_journal"] {
                tx.execute(
                    &format!("UPDATE OR IGNORE {table} SET game_id = ?1 WHERE game_id = ?2"),
                    [&id, alias],
                )?;
            }
        }
        separated += usize::from(foreign.iter().any(|alias| *alias != old_id));
    }
    // Of a deleted game only the ids are left, in the order it got them: first its own content ids,
    // with and without the date. Later ones came from other games, which are not deleted. No uuid
    // starts with more than eight digits.
    separated += tx.execute(
        "DELETE FROM deleted_game_ids WHERE id IN (
             SELECT id FROM (
                 SELECT id, ROW_NUMBER() OVER (PARTITION BY game_id ORDER BY rowid) AS position
                 FROM deleted_game_ids
                 WHERE id GLOB 'pgn:*' AND game_id GLOB 'chesscom:[0-9]*'
                   AND substr(game_id, 10) NOT GLOB '*[^0-9]*' AND length(game_id) <= 17
             ) WHERE position > 2)",
        [],
    )?;
    if separated > 0 {
        tx.execute(
            "UPDATE accounts SET sync_checkpoint = NULL WHERE platform = ?1",
            [enum_text(&Platform::ChessCom)?],
        )?;
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'true')",
        [UUID_NAMED_GAMES_SEPARATED],
    )?;
    tx.commit()?;
    Ok(())
}

pub(super) fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )?)
}

pub(super) fn index_exists(conn: &Connection, index: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
        [index],
        |row| row.get(0),
    )?)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::super::Archive;

    #[test]
    fn reopening_archive_does_not_rebuild_search_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();
        let schema_v1: i64 = archive
            .conn
            .query_row("PRAGMA schema_version", [], |row| row.get(0))
            .unwrap();
        drop(archive);

        let reopened = Archive::open(&path).unwrap();
        let schema_v2: i64 = reopened
            .conn
            .query_row("PRAGMA schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(schema_v1, schema_v2, "reopening must not alter schema");
    }
}
