//! Resumable, sidecar position index for fast transposition-safe lookup across large archives.
//!
//! # Why a sidecar SQLite index?
//! - Zero schema change and zero upgrade time on `openply.sqlite`: old archives upgrade without
//!   touching a row, and backups/pre-upgrade copies stay free of derived index bloat.
//! - Background indexing writes only to `<archive>.positions-index`, never taking a write lock on
//!   `openply.sqlite` or blocking the analysis queue / browser extension.
//! - Progress commits in small batches (`scan_rowid`), so an interrupted build resumes cleanly on
//!   the next start.
//!
//! # Position identity
//! Matches pieces, side to move, castling rights and a *legally possible* en passant square,
//! ignoring halfmove and fullmove counters — via `shakmaty`'s `Zobrist64` and `Epd` with
//! `EnPassantMode::Legal`. Exact canonical EPD is verified on returned rows so hash collisions can
//! never surface false matches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde::{Deserialize, Serialize};
use shakmaty::fen::{Epd, Fen};
use shakmaty::uci::UciMove;
use shakmaty::zobrist::Zobrist64;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use crate::{CoreError, Game, Result, START_FEN};

const INDEX_VERSION: &str = "1";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Small archives catch up synchronously on search so callers immediately observe complete results.
const INLINE_CATCHUP_LIMIT: usize = 500;
/// Default batch size for resumable background indexing steps.
pub const DEFAULT_BATCH_SIZE: usize = 250;

const SIDECAR_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS indexed_games (
    gid INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id TEXT NOT NULL UNIQUE,
    archive_rowid INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    hashes BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS pos_hits (
    pos_hash INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    gid INTEGER NOT NULL,
    ply INTEGER NOT NULL,
    PRIMARY KEY (pos_hash, started_at DESC, gid, ply)
) WITHOUT ROWID;
"#;

/// Path of the derived position-index sidecar next to an archive file.
pub fn sidecar_path(archive_path: &Path) -> PathBuf {
    let mut os = archive_path.as_os_str().to_owned();
    os.push(".positions-index");
    os.into()
}

/// Remove the sidecar and any SQLite WAL/SHM/journal siblings (e.g. after restoring a backup).
/// Returns any non-`NotFound` removal errors so callers can log them.
pub fn remove_sidecar(archive_path: &Path) -> Vec<(PathBuf, std::io::Error)> {
    let base = sidecar_path(archive_path);
    let mut errors = Vec::new();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut os = base.as_os_str().to_owned();
        os.push(suffix);
        let target = PathBuf::from(os);
        if let Err(error) = std::fs::remove_file(&target)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            errors.push((target, error));
        }
    }
    errors
}

/// Canonical 64-bit Zobrist hash and 4-field EPD for a FEN string:
/// pieces, side to move, castling rights and a legally possible en passant square (no move clocks).
pub fn position_key(fen: &str) -> Result<(i64, String)> {
    let parsed = Fen::from_ascii(fen.trim().as_bytes())
        .map_err(|error| CoreError::Invalid(format!("invalid FEN: {error}")))?;
    let pos: Chess = parsed
        .into_position(CastlingMode::Standard)
        .map_err(|error| CoreError::Invalid(format!("invalid chess position: {error}")))?;
    Ok((zobrist_i64(&pos), canonical_epd(&pos)))
}

/// 64-bit Zobrist hash matching pieces, side to move, castling rights and legal en passant only.
#[inline]
pub fn zobrist_i64(pos: &Chess) -> i64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0 as i64
}

/// Canonical 4-field EPD matching pieces, side to move, castling rights and legal en passant only.
#[inline]
pub fn canonical_epd(pos: &Chess) -> String {
    Epd::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Verify whether a [`Game`] reaches `target_epd` at `ply`, returning `(ply, next_san, next_uci)`
/// when confirmed.
pub fn verify_game_ply(game: &Game, ply: u16, target_epd: &str) -> bool {
    let fen = if ply == 0 {
        if game.initial_fen.trim().is_empty() {
            START_FEN
        } else {
            game.initial_fen.as_str()
        }
    } else {
        match game.moves.get(usize::from(ply - 1)) {
            Some(mv) => mv.fen_after.as_str(),
            None => return false,
        }
    };
    position_key(fen).is_ok_and(|(_, epd)| epd == target_epd)
}

/// Progress snapshot for the position index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStatus {
    pub indexed_games: usize,
    pub total_games: usize,
    pub complete: bool,
}

/// One candidate hit returned from the index before hydrating the game row from the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedHit {
    pub game_id: String,
    pub ply: u16,
    pub started_at: Option<i64>,
    pub is_current_game: bool,
}

/// Result of querying the sidecar index for a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSearch {
    pub normalized_epd: String,
    pub total_matches: usize,
    pub hits: Vec<IndexedHit>,
    pub status: IndexStatus,
}

/// Minimal projection of `games.game_json` so indexing skips unused clocks, tags and comments.
#[derive(Deserialize)]
struct MinimalGame {
    #[serde(default)]
    initial_fen: String,
    #[serde(default)]
    moves: Vec<MinimalMove>,
}

#[derive(Deserialize)]
struct MinimalMove {
    #[serde(default)]
    uci: String,
    #[serde(default)]
    fen_after: String,
}

struct ArchiveRow {
    rowid: i64,
    game_id: String,
    revision: i64,
    started_at: i64,
    initial_fen: String,
    game_json: String,
}

struct ComputedGame {
    rowid: i64,
    game_id: String,
    revision: i64,
    started_at: i64,
    positions: Vec<(i64, u16)>,
    unique_hashes_blob: Vec<u8>,
}

fn parse_position(fen: &str) -> Option<Chess> {
    let text = if fen.trim().is_empty() {
        START_FEN
    } else {
        fen.trim()
    };
    Fen::from_ascii(text.as_bytes())
        .ok()?
        .into_position::<Chess>(CastlingMode::Standard)
        .ok()
}

fn compute_positions(row: ArchiveRow) -> ComputedGame {
    let parsed: Option<MinimalGame> = serde_json::from_str(&row.game_json).ok();
    let initial_fen = parsed
        .as_ref()
        .map(|g| g.initial_fen.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(row.initial_fen.as_str());

    let mut positions = Vec::new();
    let mut pos = parse_position(initial_fen);
    if let Some(ref p) = pos {
        positions.push((zobrist_i64(p), 0));
    }
    if let Some(game) = parsed {
        positions.reserve(game.moves.len());
        for (idx, mv) in game.moves.iter().enumerate() {
            let ply = u16::try_from(idx + 1).unwrap_or(u16::MAX);
            let advanced = pos.as_mut().and_then(|current| {
                let uci = UciMove::from_ascii(mv.uci.as_bytes()).ok()?;
                let legal = uci.to_move(current).ok()?;
                current.play_unchecked(legal);
                Some(zobrist_i64(current))
            });
            if let Some(hash) = advanced {
                positions.push((hash, ply));
            } else if let Some(fallback) = parse_position(&mv.fen_after) {
                let hash = zobrist_i64(&fallback);
                pos = Some(fallback);
                positions.push((hash, ply));
            } else {
                pos = None;
            }
        }
    }

    let mut unique: Vec<i64> = positions.iter().map(|(h, _)| *h).collect();
    unique.sort_unstable();
    unique.dedup();
    let mut blob = Vec::with_capacity(unique.len() * 8);
    for h in unique {
        blob.extend_from_slice(&h.to_le_bytes());
    }

    ComputedGame {
        rowid: row.rowid,
        game_id: row.game_id,
        revision: row.revision,
        started_at: row.started_at,
        positions,
        unique_hashes_blob: blob,
    }
}

/// Manages the derived position-index sidecar for one archive path.
pub struct PositionIndex {
    archive_path: PathBuf,
    sidecar_path: PathBuf,
    conn: Connection,
    reader: Connection,
    last_data_version: Option<i64>,
}

impl PositionIndex {
    /// Open (or create/recreate if corrupt or outdated) the sidecar index for `archive_path`.
    pub fn open(archive_path: &Path) -> Result<Self> {
        let sidecar = sidecar_path(archive_path);
        let reader = open_archive_reader(archive_path)?;
        let conn = open_or_reset_sidecar(&sidecar)?;
        Ok(Self {
            archive_path: archive_path.to_path_buf(),
            sidecar_path: sidecar,
            conn,
            reader,
            last_data_version: None,
        })
    }

    pub fn sidecar_file(&self) -> &Path {
        &self.sidecar_path
    }

    /// Return current indexing progress without doing heavy work.
    pub fn status(&self) -> Result<IndexStatus> {
        let (total_games, max_rowid) = self.archive_counts()?;
        let indexed_games = self.indexed_count()?;
        let scan_rowid = self.meta_i64("scan_rowid")?.unwrap_or(0);
        let complete = scan_rowid >= max_rowid && indexed_games == total_games;
        Ok(IndexStatus {
            indexed_games: indexed_games.min(total_games),
            total_games,
            complete,
        })
    }

    /// Advance indexing by at most `batch_size` games in one resumable step.
    ///
    /// Returns the updated [`IndexStatus`] after this step. Calling this in a loop until
    /// `status.complete` is `true` builds or updates the entire index without holding any write
    /// lock on `openply.sqlite`.
    pub fn step(&mut self, batch_size: usize) -> Result<IndexStatus> {
        let batch_size = batch_size.max(1);
        let data_version = self.archive_data_version()?;
        let (total_games, max_rowid) = self.archive_counts()?;
        let scan_rowid = self.meta_i64("scan_rowid")?.unwrap_or(0);
        let indexed_games = self.indexed_count()?;

        // Already completely up to date and nothing in `openply.sqlite` has changed.
        if self.last_data_version == Some(data_version)
            && scan_rowid >= max_rowid
            && indexed_games == total_games
        {
            return Ok(IndexStatus {
                indexed_games,
                total_games,
                complete: true,
            });
        }

        // 1. Backfill / tail-catchup new rows in rowid order.
        if scan_rowid < max_rowid {
            let rows = self.read_archive_batch_after(scan_rowid, batch_size)?;
            if !rows.is_empty() {
                let last_rowid = rows.last().map_or(scan_rowid, |r| r.rowid);
                let computed: Vec<ComputedGame> = rows.into_iter().map(compute_positions).collect();
                let known_new = indexed_games == 0 && scan_rowid == 0;
                self.write_batch(&computed, Some(last_rowid), known_new)?;
            } else {
                self.set_meta_i64("scan_rowid", max_rowid)?;
            }
            let new_indexed = self.indexed_count()?;
            let new_scan = self.meta_i64("scan_rowid")?.unwrap_or(0);
            let complete = new_scan >= max_rowid && new_indexed == total_games;
            if complete {
                self.last_data_version = Some(data_version);
            }
            return Ok(IndexStatus {
                indexed_games: new_indexed.min(total_games),
                total_games,
                complete,
            });
        }

        // 2. Prune deleted games (covering PK index on `games.id`).
        if indexed_games != total_games {
            self.reconcile_membership(batch_size)?;
        }

        // 3. Reconcile revision drift (edits made outside the in-app mutation hook).
        // Small archives reconcile in one pass; large archives sweep in resumable batches.
        if total_games <= INLINE_CATCHUP_LIMIT {
            self.reconcile_revisions_small()?;
        } else {
            let sweep_done = self.reconcile_revisions_step(batch_size)?;
            if !sweep_done {
                let current_indexed = self.indexed_count()?;
                return Ok(IndexStatus {
                    indexed_games: current_indexed.min(total_games),
                    total_games,
                    complete: true,
                });
            }
        }

        let final_indexed = self.indexed_count()?;
        let final_scan = self.meta_i64("scan_rowid")?.unwrap_or(0);
        let complete = final_scan >= max_rowid && final_indexed == total_games;
        if complete {
            self.last_data_version = Some(data_version);
        }
        Ok(IndexStatus {
            indexed_games: final_indexed.min(total_games),
            total_games,
            complete,
        })
    }

    /// Immediately synchronise specific game IDs (after in-app import, PGN edit, merge or delete).
    /// Games missing from `openply.sqlite` are removed from the index; changed ones are re-indexed.
    pub fn sync_game_ids(&mut self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut to_upsert = Vec::new();
        let mut to_delete = Vec::new();
        {
            let mut stmt = self.reader.prepare_cached(
                "SELECT rowid, id, revision, COALESCE(started_at, ?2), initial_fen, game_json
                 FROM games WHERE id = ?1",
            )?;
            for id in ids {
                let row = stmt
                    .query_row(params![id, i64::MIN], |row| {
                        Ok(ArchiveRow {
                            rowid: row.get(0)?,
                            game_id: row.get(1)?,
                            revision: row.get(2)?,
                            started_at: row.get(3)?,
                            initial_fen: row.get(4)?,
                            game_json: row.get(5)?,
                        })
                    })
                    .optional()?;
                match row {
                    Some(found) => to_upsert.push(compute_positions(found)),
                    None => to_delete.push(id.clone()),
                }
            }
        }
        let prev_scan = self.meta_i64("scan_rowid")?.unwrap_or(0);
        let (archive_total, archive_max_rowid) = self.archive_counts()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for id in &to_delete {
            delete_game_tx(&tx, id)?;
        }
        let mut max_synced_rowid = prev_scan;
        for game in &to_upsert {
            upsert_game_tx(&tx, game)?;
            max_synced_rowid = max_synced_rowid.max(game.rowid);
        }
        // Only advance `scan_rowid` if backfill was already caught up (so we never skip unindexed
        // rows between `prev_scan` and a freshly inserted row during an ongoing initial backfill).
        let indexed_after: i64 =
            tx.query_row("SELECT COUNT(*) FROM indexed_games", [], |row| row.get(0))?;
        if max_synced_rowid > prev_scan
            && (indexed_after.max(0) as usize) == archive_total
            && max_synced_rowid >= archive_max_rowid
        {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('scan_rowid', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [max_synced_rowid.to_string()],
            )?;
        }
        tx.commit()?;
        self.last_data_version = None;
        Ok(())
    }

    /// Search for all indexed games reaching `fen`.
    ///
    /// Small archives (≤ 500 unindexed games) catch up synchronously so results are immediately
    /// complete; huge archives return all matches indexed so far without blocking, alongside
    /// [`IndexStatus`] so the UI can show progress and refresh once background indexing completes.
    pub fn search(
        &mut self,
        fen: &str,
        current_game_id: Option<&str>,
        limit: usize,
    ) -> Result<IndexSearch> {
        let (target_hash, normalized_epd) = position_key(fen)?;
        let limit = limit.clamp(1, 500);

        let status = self.catch_up_for_search()?;

        let current_gid: Option<i64> = match current_game_id {
            Some(id) => self
                .conn
                .prepare_cached("SELECT gid FROM indexed_games WHERE game_id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()?,
            None => None,
        };

        let total_matches: usize = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM pos_hits WHERE pos_hash = ?1")?
            .query_row([target_hash], |row| row.get::<_, i64>(0))?
            .max(0) as usize;

        let mut hits = Vec::with_capacity(limit.min(total_matches));

        // 1. Other games first, ordered newest-first in O(limit) using the WITHOUT ROWID PK
        //    `(pos_hash, started_at DESC, gid, ply)`. If `limit` lands inside a `started_at` tie
        //    group (e.g. undated games), fetch up to 256 additional ties at that exact timestamp
        //    so `game_id` tie-breaking matches the archive scan deterministically.
        if let Some(cur_gid) = current_gid {
            let mut stmt = self.conn.prepare_cached(
                "SELECT ig.game_id, ph.ply, ph.started_at
                 FROM pos_hits ph
                 JOIN indexed_games ig ON ig.gid = ph.gid
                 WHERE ph.pos_hash = ?1 AND ph.gid != ?2
                 ORDER BY ph.started_at DESC, ph.gid ASC, ph.ply ASC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![target_hash, cur_gid, limit as i64], |row| {
                let started: i64 = row.get(2)?;
                Ok(IndexedHit {
                    game_id: row.get(0)?,
                    ply: row.get::<_, u16>(1)?,
                    started_at: (started != i64::MIN).then_some(started),
                    is_current_game: false,
                })
            })?;
            for hit in rows {
                hits.push(hit?);
            }
            if hits.len() == limit {
                let boundary = hits.last().and_then(|h| h.started_at).unwrap_or(i64::MIN);
                let mut tie_stmt = self.conn.prepare_cached(
                    "SELECT ig.game_id, ph.ply, ph.started_at
                     FROM pos_hits ph
                     JOIN indexed_games ig ON ig.gid = ph.gid
                     WHERE ph.pos_hash = ?1 AND ph.started_at = ?2 AND ph.gid != ?3
                     ORDER BY ph.gid ASC, ph.ply ASC
                     LIMIT 512",
                )?;
                let mut seen: HashSet<(String, u16)> =
                    hits.iter().map(|h| (h.game_id.clone(), h.ply)).collect();
                for row in tie_stmt.query_map(params![target_hash, boundary, cur_gid], |row| {
                    let started: i64 = row.get(2)?;
                    Ok(IndexedHit {
                        game_id: row.get(0)?,
                        ply: row.get::<_, u16>(1)?,
                        started_at: (started != i64::MIN).then_some(started),
                        is_current_game: false,
                    })
                })? {
                    let hit = row?;
                    if seen.insert((hit.game_id.clone(), hit.ply)) {
                        hits.push(hit);
                    }
                }
            }
            sort_hits(&mut hits);
            hits.truncate(limit);
            // 2. Append matches from the current game if space remains in the page.
            if hits.len() < limit {
                let rem = (limit - hits.len()) as i64;
                let mut cur_stmt = self.conn.prepare_cached(
                    "SELECT ig.game_id, ph.ply, ph.started_at
                     FROM pos_hits ph
                     JOIN indexed_games ig ON ig.gid = ph.gid
                     WHERE ph.pos_hash = ?1 AND ph.gid = ?2
                     ORDER BY ph.ply ASC
                     LIMIT ?3",
                )?;
                let rows = cur_stmt.query_map(params![target_hash, cur_gid, rem], |row| {
                    let started: i64 = row.get(2)?;
                    Ok(IndexedHit {
                        game_id: row.get(0)?,
                        ply: row.get::<_, u16>(1)?,
                        started_at: (started != i64::MIN).then_some(started),
                        is_current_game: true,
                    })
                })?;
                for hit in rows {
                    hits.push(hit?);
                }
            }
        } else {
            let mut stmt = self.conn.prepare_cached(
                "SELECT ig.game_id, ph.ply, ph.started_at
                 FROM pos_hits ph
                 JOIN indexed_games ig ON ig.gid = ph.gid
                 WHERE ph.pos_hash = ?1
                 ORDER BY ph.started_at DESC, ph.gid ASC, ph.ply ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![target_hash, limit as i64], |row| {
                let started: i64 = row.get(2)?;
                Ok(IndexedHit {
                    game_id: row.get(0)?,
                    ply: row.get::<_, u16>(1)?,
                    started_at: (started != i64::MIN).then_some(started),
                    is_current_game: false,
                })
            })?;
            for hit in rows {
                hits.push(hit?);
            }
            if hits.len() == limit {
                let boundary = hits.last().and_then(|h| h.started_at).unwrap_or(i64::MIN);
                let mut tie_stmt = self.conn.prepare_cached(
                    "SELECT ig.game_id, ph.ply, ph.started_at
                     FROM pos_hits ph
                     JOIN indexed_games ig ON ig.gid = ph.gid
                     WHERE ph.pos_hash = ?1 AND ph.started_at = ?2
                     ORDER BY ph.gid ASC, ph.ply ASC
                     LIMIT 512",
                )?;
                let mut seen: HashSet<(String, u16)> =
                    hits.iter().map(|h| (h.game_id.clone(), h.ply)).collect();
                for row in tie_stmt.query_map(params![target_hash, boundary], |row| {
                    let started: i64 = row.get(2)?;
                    Ok(IndexedHit {
                        game_id: row.get(0)?,
                        ply: row.get::<_, u16>(1)?,
                        started_at: (started != i64::MIN).then_some(started),
                        is_current_game: false,
                    })
                })? {
                    let hit = row?;
                    if seen.insert((hit.game_id.clone(), hit.ply)) {
                        hits.push(hit);
                    }
                }
            }
            sort_hits(&mut hits);
            hits.truncate(limit);
        }

        sort_hits(&mut hits);

        Ok(IndexSearch {
            normalized_epd,
            total_matches,
            hits,
            status,
        })
    }

    /// Reopen the read-only archive connection if the underlying file was replaced.
    pub fn reopen_reader(&mut self) -> Result<()> {
        self.reader = open_archive_reader(&self.archive_path)?;
        self.last_data_version = None;
        Ok(())
    }

    fn catch_up_for_search(&mut self) -> Result<IndexStatus> {
        let data_version = self.archive_data_version()?;
        let status = self.status()?;
        if status.complete && self.last_data_version == Some(data_version) {
            return Ok(status);
        }
        let remaining = status.total_games.saturating_sub(status.indexed_games);
        if status.total_games <= INLINE_CATCHUP_LIMIT || remaining <= INLINE_CATCHUP_LIMIT {
            // Small archive or small delta: finish catching up immediately (< ~50ms).
            let mut latest = status;
            for _ in 0..8 {
                latest = self.step(DEFAULT_BATCH_SIZE)?;
                if latest.complete {
                    break;
                }
            }
            return Ok(latest);
        }
        // Large archive mid-backfill: don't block the UI; return current progress.
        Ok(status)
    }

    fn archive_data_version(&self) -> Result<i64> {
        Ok(self
            .reader
            .query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    fn archive_counts(&self) -> Result<(usize, i64)> {
        let (count, max_rowid): (i64, i64) = self.reader.query_row(
            "SELECT COUNT(*), COALESCE(MAX(rowid), 0) FROM games",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((count.max(0) as usize, max_rowid))
    }

    fn indexed_count(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM indexed_games", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    fn meta_i64(&self, key: &str) -> Result<Option<i64>> {
        let raw: Option<String> = self
            .conn
            .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?;
        Ok(raw.and_then(|s| s.parse::<i64>().ok()))
    }

    fn set_meta_i64(&self, key: &str, value: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value.to_string()],
        )?;
        Ok(())
    }

    fn read_archive_batch_after(&self, after_rowid: i64, limit: usize) -> Result<Vec<ArchiveRow>> {
        let mut stmt = self.reader.prepare_cached(
            "SELECT rowid, id, revision, COALESCE(started_at, ?3), initial_fen, game_json
             FROM games
             WHERE rowid > ?1
             ORDER BY rowid ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_rowid, limit as i64, i64::MIN], |row| {
            Ok(ArchiveRow {
                rowid: row.get(0)?,
                game_id: row.get(1)?,
                revision: row.get(2)?,
                started_at: row.get(3)?,
                initial_fen: row.get(4)?,
                game_json: row.get(5)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    fn write_batch(
        &mut self,
        games: &[ComputedGame],
        scan_rowid: Option<i64>,
        known_new: bool,
    ) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut all_hits: Vec<(i64, i64, i64, u16)> = Vec::new();
        for game in games {
            if !known_new {
                let existing: Option<(i64, i64)> = tx
                    .prepare_cached("SELECT gid, revision FROM indexed_games WHERE game_id = ?1")?
                    .query_row([game.game_id.as_str()], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })
                    .optional()?;
                if let Some((_, rev)) = existing {
                    if rev == game.revision {
                        continue;
                    }
                    delete_game_tx(&tx, &game.game_id)?;
                }
            }
            tx.prepare_cached(
                "INSERT INTO indexed_games (game_id, archive_rowid, revision, started_at, hashes)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![
                game.game_id,
                game.rowid,
                game.revision,
                game.started_at,
                game.unique_hashes_blob
            ])?;
            let gid = tx.last_insert_rowid();
            all_hits.reserve(game.positions.len());
            for &(hash, ply) in &game.positions {
                all_hits.push((hash, game.started_at, gid, ply));
            }
        }
        // Sort by the PRIMARY KEY order `(pos_hash ASC, started_at DESC, gid ASC, ply ASC)`
        // before inserting into the WITHOUT ROWID B-tree for sequential page-cache locality.
        all_hits.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.3.cmp(&b.3))
        });
        {
            let mut insert_hit = tx.prepare_cached(
                "INSERT OR IGNORE INTO pos_hits (pos_hash, started_at, gid, ply) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (hash, started_at, gid, ply) in all_hits {
                insert_hit.execute(params![hash, started_at, gid, ply])?;
            }
        }
        if let Some(cursor) = scan_rowid {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('scan_rowid', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [cursor.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Reconcile deletions (and any missing rows whose rowid was <= scan_rowid).
    fn reconcile_membership(&mut self, batch_size: usize) -> Result<()> {
        let archive_ids: HashSet<String> = {
            let mut stmt = self.reader.prepare_cached("SELECT id FROM games")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let indexed_ids: HashSet<String> = {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT game_id FROM indexed_games")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };

        let stale: Vec<String> = indexed_ids
            .difference(&archive_ids)
            .take(batch_size)
            .cloned()
            .collect();
        let missing: Vec<String> = archive_ids
            .difference(&indexed_ids)
            .take(batch_size)
            .cloned()
            .collect();

        if !stale.is_empty() {
            let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
            for id in &stale {
                delete_game_tx(&tx, id)?;
            }
            tx.commit()?;
        }
        if !missing.is_empty() {
            self.sync_game_ids(&missing)?;
        }
        Ok(())
    }

    /// For large archives, sweep indexed games in resumable batches to catch external in-place
    /// updates (e.g. `openply-link` merges or edits made outside the app's mutation hooks).
    /// Returns `true` when the sweep has reached the end of `indexed_games`.
    fn reconcile_revisions_step(&mut self, batch_size: usize) -> Result<bool> {
        let cursor = self.meta_i64("rev_cursor")?.unwrap_or(0);
        let batch: Vec<(i64, String, i64)> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT gid, game_id, revision FROM indexed_games
                 WHERE gid > ?1 ORDER BY gid ASC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![cursor, batch_size as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if batch.is_empty() {
            self.set_meta_i64("rev_cursor", 0)?;
            return Ok(true);
        }
        let next_cursor = batch.last().map_or(cursor, |(gid, _, _)| *gid);
        let mut drifted = Vec::new();
        {
            let mut stmt = self
                .reader
                .prepare_cached("SELECT revision FROM games WHERE id = ?1")?;
            for (_, id, rev) in &batch {
                let current: Option<i64> = stmt.query_row([id], |row| row.get(0)).optional()?;
                if current != Some(*rev) {
                    drifted.push(id.clone());
                }
            }
        }
        if !drifted.is_empty() {
            self.sync_game_ids(&drifted)?;
        }
        let done = batch.len() < batch_size;
        self.set_meta_i64("rev_cursor", if done { 0 } else { next_cursor })?;
        Ok(done)
    }

    /// For small archives, detect any direct-to-SQLite revision changes (such as PGN edits).
    fn reconcile_revisions_small(&mut self) -> Result<()> {
        let archive_revs: HashMap<String, i64> = {
            let mut stmt = self
                .reader
                .prepare_cached("SELECT id, revision FROM games")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let indexed_revs: HashMap<String, i64> = {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT game_id, revision FROM indexed_games")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let changed: Vec<String> = archive_revs
            .iter()
            .filter(|(id, rev)| indexed_revs.get(*id) != Some(*rev))
            .map(|(id, _)| id.clone())
            .collect();
        if !changed.is_empty() {
            self.sync_game_ids(&changed)?;
        }
        Ok(())
    }
}

fn sort_hits(hits: &mut [IndexedHit]) {
    hits.sort_by(|a, b| {
        a.is_current_game
            .cmp(&b.is_current_game)
            .then_with(|| {
                b.started_at
                    .unwrap_or(i64::MIN)
                    .cmp(&a.started_at.unwrap_or(i64::MIN))
            })
            .then_with(|| a.game_id.cmp(&b.game_id))
            .then_with(|| a.ply.cmp(&b.ply))
    });
}

fn open_archive_reader(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    Ok(conn)
}

fn open_or_reset_sidecar(path: &Path) -> Result<Connection> {
    match try_open_sidecar(path) {
        Ok(conn) => Ok(conn),
        Err(_) => {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let mut os = path.as_os_str().to_owned();
                os.push(suffix);
                let _ = std::fs::remove_file(PathBuf::from(os));
            }
            try_open_sidecar(path)
        }
    }
}

fn try_open_sidecar(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -64000;",
    )?;
    let existing_version: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get(0)
        })
        .optional()
        .ok()
        .flatten();
    if let Some(ref found) = existing_version
        && found != INDEX_VERSION
    {
        conn.execute_batch(
            "DROP TABLE IF EXISTS pos_hits;
             DROP TABLE IF EXISTS indexed_games;
             DROP TABLE IF EXISTS meta;",
        )?;
    }
    conn.execute_batch(SIDECAR_SCHEMA)?;
    conn.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('version', ?1)",
        [INDEX_VERSION],
    )?;
    Ok(conn)
}

fn delete_game_tx(tx: &Transaction<'_>, game_id: &str) -> Result<()> {
    let existing: Option<(i64, i64, Vec<u8>)> = tx
        .prepare_cached("SELECT gid, started_at, hashes FROM indexed_games WHERE game_id = ?1")?
        .query_row([game_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    let Some((gid, started_at, hashes)) = existing else {
        return Ok(());
    };
    {
        let mut del = tx.prepare_cached(
            "DELETE FROM pos_hits WHERE pos_hash = ?1 AND started_at = ?2 AND gid = ?3",
        )?;
        for &chunk in hashes.as_chunks::<8>().0 {
            let hash = i64::from_le_bytes(chunk);
            del.execute(params![hash, started_at, gid])?;
        }
    }
    tx.prepare_cached("DELETE FROM indexed_games WHERE gid = ?1")?
        .execute([gid])?;
    Ok(())
}

fn upsert_game_tx(tx: &Transaction<'_>, game: &ComputedGame) -> Result<()> {
    let existing: Option<(i64, i64)> = tx
        .prepare_cached("SELECT gid, revision FROM indexed_games WHERE game_id = ?1")?
        .query_row([game.game_id.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    if let Some((_, rev)) = existing {
        if rev == game.revision {
            return Ok(());
        }
        delete_game_tx(tx, &game.game_id)?;
    }
    tx.prepare_cached(
        "INSERT INTO indexed_games (game_id, archive_rowid, revision, started_at, hashes)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        game.game_id,
        game.rowid,
        game.revision,
        game.started_at,
        game.unique_hashes_blob
    ])?;
    let gid = tx.last_insert_rowid();
    let mut insert_hit = tx.prepare_cached(
        "INSERT OR IGNORE INTO pos_hits (pos_hash, started_at, gid, ply) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for &(hash, ply) in &game.positions {
        insert_hit.execute(params![hash, game.started_at, gid, ply])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::Archive;
    use crate::{
        GameId, GameResult, MoveRecord, Platform, Player, Source, Speed, SpeedOrigin, TimeControl,
    };

    fn make_game(id: &str, started_at: i64, initial_fen: &str, ucis: &[&str]) -> Game {
        let mut pos = parse_position(initial_fen).expect("valid start FEN");
        let mut moves = Vec::with_capacity(ucis.len());
        for (i, uci_str) in ucis.iter().enumerate() {
            let uci = UciMove::from_ascii(uci_str.as_bytes()).expect("valid uci");
            let m = uci.to_move(&pos).expect("legal move");
            let san = shakmaty::san::SanPlus::from_move_and_play_unchecked(&mut pos, m).to_string();
            let fen_after = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
            moves.push(MoveRecord {
                ply: (i + 1) as u16,
                uci: (*uci_str).to_string(),
                san,
                fen_after,
                clock_ms: None,
                think_ms: None,
            });
        }
        Game {
            id: GameId(id.to_string()),
            source: Source::Pgn,
            platform: Platform::Unknown,
            external_id: None,
            alternate_ids: vec![],
            url: None,
            white: Player {
                name: "PlayerA".into(),
                rating: Some(1500),
                title: None,
            },
            black: Player {
                name: "PlayerB".into(),
                rating: Some(1500),
                title: None,
            },
            user_color: None,
            result: GameResult::WhiteWins,
            termination: None,
            time_control: TimeControl {
                raw: "300+0".into(),
                initial_ms: 300_000,
                increment_ms: 0,
                delay_ms: 0,
                delay_kind: crate::DelayKind::None,
                periods: vec![],
                daily_seconds_per_move: None,
                speed: Some(Speed::Blitz),
                speed_origin: SpeedOrigin::Derived,
            },
            rated: Some(true),
            started_at: Some(started_at),
            initial_fen: initial_fen.to_string(),
            moves,
            opening: None,
            pgn: String::new(),
            tags: vec![],
            favourite: false,
            imported_at: started_at,
            updated_at: started_at,
            origin: None,
        }
    }

    #[test]
    fn matches_pieces_turn_castling_and_legal_ep_but_not_move_counters() {
        // 1. Move counters differ, everything else identical -> same key.
        let (h1, e1) = position_key(START_FEN).unwrap();
        let (h2, e2) =
            position_key("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 14 27").unwrap();
        assert_eq!((h1, e1), (h2, e2));

        // 2. Pseudo-legal ep square (no opposing pawn can capture) matches `-`.
        let (h_pseudo, e_pseudo) =
            position_key("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1").unwrap();
        let (h_none, e_none) =
            position_key("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
        assert_eq!((h_pseudo, e_pseudo), (h_none, e_none));

        // 3. Horizontally pinned en passant pawn: ep capture would expose king on a5 to rook on h5!
        let (h_pinned_ep, e_pinned_ep) = position_key("4k3/8/8/K2pP2r/8/8/8/8 w - d6 0 1").unwrap();
        let (h_pinned_no_ep, e_pinned_no_ep) =
            position_key("4k3/8/8/K2pP2r/8/8/8/8 w - - 0 1").unwrap();
        assert_eq!((h_pinned_ep, e_pinned_ep), (h_pinned_no_ep, e_pinned_no_ep));

        // 4. Legally possible en passant DOES NOT match the same board without ep right.
        let (h_legal_ep, e_legal_ep) = position_key("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        let (h_no_ep, e_no_ep) = position_key("4k3/8/8/3pP3/8/8/8/4K3 w - - 0 1").unwrap();
        assert_ne!(h_legal_ep, h_no_ep);
        assert_ne!(e_legal_ep, e_no_ep);

        // 5. Castling rights differ -> different key.
        let (h_castle, _) = position_key("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        let (h_no_castle, _) = position_key("r3k2r/8/8/8/8/8/8/R3K2R w Kq - 0 1").unwrap();
        assert_ne!(h_castle, h_no_castle);

        // 6. Side to move differs -> different key.
        let (h_w, _) = position_key("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let (h_b, _) = position_key("4k3/8/8/8/8/8/8/4K3 b - - 0 1").unwrap();
        assert_ne!(h_w, h_b);
    }

    #[test]
    fn resumable_steps_reopen_edits_deletes_and_repetitions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();

        // Insert 25 games; game 5 repeats the starting position at ply 4!
        for i in 0..25 {
            let ucis: Vec<&str> = if i == 5 {
                vec!["g1f3", "g8f6", "f3g1", "f6g8", "e2e4", "e7e5"]
            } else if i % 2 == 0 {
                vec!["e2e4", "e7e5", "g1f3", "b8c6"]
            } else {
                vec!["d2d4", "d7d5", "c2c4", "e7e6"]
            };
            let g = make_game(
                &format!("pgn:g{i:02}"),
                1_700_000_000_000 + i * 1000,
                START_FEN,
                &ucis,
            );
            archive.upsert_game(&g).unwrap();
        }

        // Build index in small resumable steps of 7, stopping mid-way and reopening.
        let mut idx = PositionIndex::open(&path).unwrap();
        let s1 = idx.step(7).unwrap();
        assert_eq!(s1.indexed_games, 7);
        assert_eq!(s1.total_games, 25);
        assert!(!s1.complete);
        drop(idx);

        let mut idx = PositionIndex::open(&path).unwrap();
        let s2 = idx.step(7).unwrap();
        assert_eq!(s2.indexed_games, 14);
        assert!(!s2.complete);
        while !idx.step(7).unwrap().complete {}
        let done = idx.status().unwrap();
        assert_eq!(done.indexed_games, 25);
        assert!(done.complete);

        // Starting position: 25 games at ply 0 + game 5 again at ply 4 = 26 hits!
        let start_res = idx.search(START_FEN, None, 100).unwrap();
        assert_eq!(start_res.total_matches, 26);
        assert_eq!(
            start_res
                .hits
                .iter()
                .filter(|h| h.game_id == "pgn:g05")
                .count(),
            2
        );

        // Delete game 00 -> index reflects removal cleanly.
        archive.delete_games(&[GameId("pgn:g00".into())]).unwrap();
        idx.sync_game_ids(&["pgn:g00".into()]).unwrap();
        let after_del = idx.search(START_FEN, None, 100).unwrap();
        assert_eq!(after_del.total_matches, 25);
        assert!(!after_del.hits.iter().any(|h| h.game_id == "pgn:g00"));

        // Edit game 01's moves from 1.d4 d5 to 1.e4 c5 via save_game_pgn_with_outcome.
        let old_g1 = archive
            .get_game(&GameId("pgn:g01".into()))
            .unwrap()
            .unwrap();
        let mut new_g1 = make_game(
            "pgn:g01",
            old_g1.started_at.unwrap(),
            START_FEN,
            &["e2e4", "c7c5"],
        );
        new_g1.updated_at = old_g1.updated_at + 1000;
        archive
            .save_game_pgn_with_outcome(&old_g1, &new_g1)
            .unwrap();
        idx.sync_game_ids(&["pgn:g01".into()]).unwrap();

        let sicilian = "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        let sic_res = idx.search(sicilian, None, 100).unwrap();
        assert_eq!(sic_res.total_matches, 1);
        assert_eq!(sic_res.hits[0].game_id, "pgn:g01");
        assert_eq!(sic_res.hits[0].ply, 2);
    }

    #[test]
    #[ignore = "100,000-game scale benchmark; run with cargo test -p openply-core --release benchmark_100k_games -- --ignored --nocapture"]
    fn benchmark_100k_games() {
        use std::time::Instant;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bench100k.sqlite");
        drop(Archive::open(&path).unwrap());

        // Generate 64 genuinely distinct, 100%-legal ~60-ply games from common opening prefixes
        // plus one rare 10-ply line occurring in only 2 of the 100,000 games.
        let prefixes: [&[&str]; 4] = [
            &["e2e4", "e7e5", "g1f3", "b8c6"],
            &["e2e4", "c7c5", "g1f3", "d7d6"],
            &["d2d4", "d7d5", "c2c4", "e7e6"],
            &["c2c4", "e7e5", "b1c3", "g8f6"],
        ];
        let mut template_jsons: Vec<(i64, String)> = Vec::with_capacity(64);
        for seed in 0..64_u64 {
            let mut pos = Chess::default();
            let mut ucis: Vec<String> = Vec::with_capacity(60);
            for mv_str in prefixes[(seed as usize) % prefixes.len()] {
                let uci = UciMove::from_ascii(mv_str.as_bytes()).unwrap();
                let m = uci.to_move(&pos).unwrap();
                pos.play_unchecked(m);
                ucis.push((*mv_str).to_string());
            }
            let mut rng = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            while ucis.len() < 60 {
                let legals = pos.legal_moves();
                if legals.is_empty() {
                    break;
                }
                rng = rng
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let chosen = legals[(rng >> 33) as usize % legals.len()];
                let uci_str = chosen.to_uci(CastlingMode::Standard).to_string();
                pos.play_unchecked(chosen);
                ucis.push(uci_str);
            }
            let refs: Vec<&str> = ucis.iter().map(String::as_str).collect();
            let g = make_game(
                &format!("pgn:tpl{seed}"),
                1_700_000_000_000,
                START_FEN,
                &refs,
            );
            let plies = g.moves.len() as i64;
            template_jsons.push((plies, serde_json::to_string(&g).unwrap()));
        }
        // Rare 10-ply line used in only 2 of the 100,000 games.
        let rare_line: &[&str] = &[
            "f2f4", "d7d5", "g1f3", "g7g6", "e2e3", "f8g7", "f1e2", "g8f6", "e1g1", "e8g8",
        ];
        let rare_game = make_game("pgn:rare", 1_700_000_000_000, START_FEN, rare_line);
        let rare_target_fen = rare_game.moves.last().unwrap().fen_after.clone();
        let rare_json = serde_json::to_string(&rare_game).unwrap();

        // Populate 100,000 games directly in one fast transaction (simulating an existing archive).
        let gen_start = Instant::now();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA synchronous = OFF; PRAGMA journal_mode = WAL;")
                .unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            let mut stmt = tx
                .prepare(
                    "INSERT INTO games (
                        id, source, platform, white_name, white_l, black_name, black_l,
                        result, speed_origin, time_control_raw, initial_ms, increment_ms,
                        delay_ms, delay_kind, periods, started_at, initial_fen, ply_count,
                        pgn, favourite, imported_at, updated_at, game_json
                    ) VALUES (
                        ?1, 'bench', 'pgn', 'PlayerA', 'playera', 'PlayerB', 'playerb',
                        '1-0', 'derived', '300+0', 300000, 0, 0, 'none', '[]', ?2, ?3, ?4,
                        '', 0, ?2, ?2, ?5
                    )",
                )
                .unwrap();
            for i in 0..100_000_i64 {
                let id = format!("pgn:bench-{i:06}");
                let started_at = 1_700_000_000_000 + i * 1000;
                let (ply_count, json) = if i == 42_000 || i == 99_999 {
                    (rare_line.len() as i64, rare_json.as_str())
                } else {
                    let (plies, ref s) = template_jsons[(i as usize) % template_jsons.len()];
                    (plies, s.as_str())
                };
                stmt.execute(params![id, started_at, START_FEN, ply_count, json])
                    .unwrap();
            }
            drop(stmt);
            tx.commit().unwrap();
        }
        let gen_s = gen_start.elapsed().as_secs_f64();
        let archive_mb = std::fs::metadata(&path).unwrap().len() as f64 / (1024.0 * 1024.0);

        // Measure opening Archive (upgrade/startup cost).
        let open_start = Instant::now();
        let _archive = Archive::open(&path).unwrap();
        let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;

        // Measure resumable step-by-step indexing (batch = 500).
        let mut idx = PositionIndex::open(&path).unwrap();
        let build_start = Instant::now();
        let mut step_ms = Vec::new();
        loop {
            let t0 = Instant::now();
            let st = idx.step(500).unwrap();
            step_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            if st.complete {
                break;
            }
        }
        let build_s = build_start.elapsed().as_secs_f64();
        step_ms.sort_by(|a, b| a.total_cmp(b));
        let p50 = step_ms[step_ms.len() / 2];
        let p95 = step_ms[(step_ms.len() * 95) / 100];

        // Checkpoint sidecar so file size reflects full on-disk footprint.
        idx.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        let sidecar_mb =
            std::fs::metadata(idx.sidecar_file()).unwrap().len() as f64 / (1024.0 * 1024.0);

        // Measure queries!
        // Note: i=42_000 (even, would have been 1.e4) and i=99_999 (odd, 1.c4) use the rare 1.f4 line,
        // so 1.e4 occurs in 50,000 - 1 = 49,999 games.
        let queries = [
            ("start_100k_matches", START_FEN, 100_000usize),
            (
                "common_e4_50k_matches",
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
                49_999usize,
            ),
            ("rare_2_matches", rare_target_fen.as_str(), 2usize),
            (
                "unmatched_0_matches",
                "4k3/8/8/8/8/8/4Q3/4K3 b - - 0 1",
                0usize,
            ),
        ];
        eprintln!(
            "=== 100,000-GAME BENCHMARK ===\n\
             Fixture generation: {gen_s:.2}s | openply.sqlite: {archive_mb:.1} MiB\n\
             Archive::open (upgrade/startup): {open_ms:.2} ms\n\
             Full resumable index build (batch=500): {build_s:.2}s (step p50={p50:.1}ms, p95={p95:.1}ms)\n\
             Sidecar size (.positions-index): {sidecar_mb:.1} MiB ({:.1}% of archive)",
            100.0 * sidecar_mb / archive_mb
        );
        for (name, fen, expected_total) in queries {
            let t0 = Instant::now();
            let res = idx.search(fen, None, 100).unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(res.total_matches, expected_total, "{name}");
            eprintln!(
                "  query {name:24}: {ms:6.2} ms (total={}, returned={})",
                res.total_matches,
                res.hits.len()
            );
        }

        // Measure incremental single-game update & delete on 100,000 games.
        let t_del = Instant::now();
        _archive
            .delete_games(&[GameId("pgn:bench-042000".into())])
            .unwrap();
        idx.sync_game_ids(&["pgn:bench-042000".into()]).unwrap();
        let del_ms = t_del.elapsed().as_secs_f64() * 1000.0;
        let after_del = idx.search(&rare_target_fen, None, 100).unwrap();
        assert_eq!(after_del.total_matches, 1);
        eprintln!(
            "  incremental delete+sync  : {del_ms:6.2} ms (rare matches now={})",
            after_del.total_matches
        );
    }
}
