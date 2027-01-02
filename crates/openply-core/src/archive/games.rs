//! Game CRUD, import/upsert, PGN edits with retained evaluations, owner overrides,
//! favourites, tags, Library collections and deletion tombstones on [`Archive`].

use std::collections::{BTreeMap, HashMap};

use rusqlite::named_params;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::dedupe::{
    as_graded, bare_chesscom_alias, game_chesscom_kind, is_bare_chesscom_number, merge_alternates,
    merge_missing_tracking, normalize_for_insert, public_id, server_game,
};
use super::query::GameSummary;
use super::{
    Archive, BEST_ANALYSIS_ORDER, BOOK_VERSION_SQL, enum_from_text, enum_text, provenance,
    training, unique,
};
use crate::ids::{ChessComGameKind, chesscom_typed_id, content_ids_for_game};
use crate::{
    Color, CoreError, Game, GameAnalysis, GameEvals, GameId, Opening, Platform, PositionEval,
    Result, START_FEN,
};

/// What saving a PGN edit did to the game's stored analysis.
///
/// An edit that changes what the analysis was computed from (moves, start position, clocks, the
/// time control or a rating) removes the graded analysis, but engine evaluations describe
/// positions, not games: every evaluation of a position the edited game still reaches stays
/// valid. Those are kept so the next analysis run searches only what the edit changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgnEditAnalysis {
    /// The stored graded analysis no longer describes the game and was removed.
    pub invalidated: bool,
    /// Every position is the same as before (only clocks, ratings or the time control changed).
    /// The stored evaluations were kept in place, so the game can be regraded without the engine.
    pub positions_unchanged: bool,
    /// Plies at the start of the game whose positions are unchanged (the common prefix of the
    /// old and new move lists from the same start position).
    pub preserved_plies: u16,
    /// Position evaluations kept to seed the next analysis run when the moves changed: the
    /// unchanged prefix plus any later position the edited game still reaches by transposition.
    pub retained_positions: usize,
}

/// The owner's side in a game, derived from the owner-flagged linked accounts on its platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerSide {
    White,
    Black,
    Both,
    Neither,
}

/// Owner-perspective result filter. Win/Loss/Draw require exactly one owned side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerResult {
    Win,
    Loss,
    Draw,
    Both,
    Neither,
    /// At least one side is the owner: White, Black or Both. The counterpart of `Neither`.
    Mine,
}

/// Only an explicit import may restore a game the user removed from the Library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Manual,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpsertOutcome {
    Inserted,
    /// Already stored, or previously deleted and skipped by an automatic import.
    Duplicate,
    /// Same game already stored; missing fields (clocks, ratings, url, opening) were filled in.
    Updated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertResult {
    pub game_id: GameId,
    pub outcome: UpsertOutcome,
}

const GAME_COLUMNS: &str = "id, source, platform, external_id, url,
    white_name, white_l, white_rating, white_title,
    black_name, black_l, black_rating, black_title,
    user_color, result, termination, speed, speed_origin,
    time_control_raw, initial_ms, increment_ms, delay_ms, delay_kind, periods, daily_seconds,
    rated, started_at, initial_fen, ply_count,
    opening_eco, opening_name, opening_book_plies,
    pgn, favourite, imported_at, updated_at, game_json";

impl Archive {
    /// Insert or merge a game. Dedupe matches on `id` and on every `alternate_ids` entry in both
    /// directions. On a match the stored record keeps its id and gains missing data.
    pub fn upsert_game(&self, game: &Game) -> Result<UpsertResult> {
        self.import_game(game, ImportMode::Manual)
    }

    /// Keep the check for a previous deletion in the same transaction as the insert.
    pub fn import_game(&self, game: &Game, mode: ImportMode) -> Result<UpsertResult> {
        // IMMEDIATE: this reads (dedupe) before it writes. A deferred transaction would fail with
        // SQLITE_BUSY_SNAPSHOT, without waiting, whenever another connection (the link host, the
        // practice store) committed in between.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let existing = self.find_existing(game)?;
        // An incoming mark applies to the record it merges into, even when nothing else changes.
        let incoming_local_only = self.is_local_only(game)?;
        if incoming_local_only {
            provenance::record_game(&tx, game)?;
            if let Some(id) = &existing
                && let Some(stored) = self.load_game(id)?
            {
                provenance::record_game(&tx, &stored)?;
            }
        }
        let result = match existing {
            None => {
                let mut stored = normalize_for_insert(game);
                let incoming_kind = game_chesscom_kind(&stored);
                // If an existing legacy row occupies primary `games.id = chesscom:<digits>` with
                // the opposite kind (e.g. a legacy daily game when the live game with the same
                // number arrives), store this game under its typed id so both stay in the archive.
                if let Some((None, number)) = chesscom_typed_id(stored.id.as_str())
                    && self.primary_exists(stored.id.as_str())?
                {
                    let number = number.to_string();
                    let typed = match incoming_kind {
                        Some(ChessComGameKind::Daily) => format!("chesscom:daily-{number}"),
                        _ => format!("chesscom:live-{number}"),
                    };
                    stored.id = GameId(typed);
                    stored.alternate_ids.retain(|id| {
                        id != stored.id.as_str() && !is_bare_chesscom_number(id, &number)
                    });
                }
                if let Some(deleted) = self.deleted_identity(game)? {
                    if mode == ImportMode::Automatic {
                        return Ok(UpsertResult {
                            game_id: deleted,
                            outcome: UpsertOutcome::Duplicate,
                        });
                    }
                    // Restore the old aliases too, so another source will recognise this copy.
                    // If a pre-update tombstone matched only on a bare `chesscom:<n>` while its
                    // recorded `pgn:` content ids belong to another game (e.g. a deleted daily
                    // game before daily ids were separated), do not copy those foreign aliases
                    // onto this game and leave the other game's content/uuid tombstones intact.
                    let bare_self = bare_chesscom_alias(stored.id.as_str());
                    let stored_content = content_ids_for_game(&stored);
                    let mut aliases_stmt =
                        tx.prepare("SELECT id FROM deleted_game_ids WHERE game_id = ?1")?;
                    let deleted_aliases: Vec<String> = aliases_stmt
                        .query_map([deleted.as_str()], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    drop(aliases_stmt);
                    let has_tombstone_content =
                        deleted_aliases.iter().any(|id| id.starts_with("pgn:"));
                    let matches_content_or_alt = deleted_aliases.iter().any(|id| {
                        stored_content.iter().any(|c| c == id)
                            || (id != stored.id.as_str()
                                && stored.alternate_ids.iter().any(|a| a == id))
                    });
                    let foreign_bare_tombstone =
                        matches!(chesscom_typed_id(stored.id.as_str()), Some((None, _)))
                            && has_tombstone_content
                            && !matches_content_or_alt;
                    if foreign_bare_tombstone {
                        tx.execute(
                            "DELETE FROM deleted_game_ids WHERE id = ?1",
                            [stored.id.as_str()],
                        )?;
                    } else {
                        for alias in deleted_aliases {
                            if alias != stored.id.as_str()
                                && bare_self.as_deref() != Some(alias.as_str())
                                && !stored.alternate_ids.contains(&alias)
                            {
                                stored.alternate_ids.push(alias);
                            }
                        }
                        tx.execute(
                            "DELETE FROM deleted_game_ids WHERE game_id = ?1",
                            [deleted.as_str()],
                        )?;
                    }
                }
                // Earlier versions could file this game under another one with the same moves, or
                // merge a Chess.com live and daily game sharing the same number. Reclaim aliases
                // that belong to `stored` and not to the other row.
                let own = server_game(stored.id.as_str());
                let public = public_id(stored.id.as_str());
                let mut touched = std::collections::HashSet::new();
                for known in std::iter::once(&stored.id.0)
                    .chain(&public)
                    .chain(&stored.alternate_ids)
                {
                    let Some(wrong) = self.resolve_id_direct(known)? else {
                        continue;
                    };
                    if wrong == stored.id || !touched.insert(wrong.0.clone()) {
                        continue;
                    }
                    if let Some(mut other) = self.load_game(&wrong)? {
                        let other_content = content_ids_for_game(&other);
                        let before_len = other.alternate_ids.len();
                        other.alternate_ids.retain(|id| {
                            if id == stored.id.as_str() || (own.is_some() && server_game(id) == own)
                            {
                                return false;
                            }
                            if stored.alternate_ids.iter().any(|s| s == id)
                                && !other_content.iter().any(|c| c == id)
                            {
                                return false;
                            }
                            true
                        });
                        if other.alternate_ids.len() != before_len {
                            self.replace_row(&tx, &other)?;
                            self.replace_alternates(&tx, &other)?;
                        }
                    }
                }
                self.insert_game(&tx, &stored, incoming_local_only)?;
                UpsertResult {
                    game_id: stored.id.clone(),
                    outcome: UpsertOutcome::Inserted,
                }
            }
            Some(id) => {
                let mut stored = self
                    .load_game(&id)?
                    .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
                let (changed, tags_changed, alts_changed, before_for_analysis) =
                    if self.original_pgn(&id)?.is_some() {
                        // A local edit is authoritative, including fields the user explicitly cleared.
                        let alts = merge_alternates(&mut stored, game);
                        (alts, false, alts, None)
                    } else {
                        merge_missing_tracking(&mut stored, game)
                    };
                if !changed {
                    tx.commit()?;
                    return Ok(UpsertResult {
                        game_id: id,
                        outcome: UpsertOutcome::Duplicate,
                    });
                }
                stored.updated_at = stored.updated_at.max(game.updated_at);
                self.replace_row_checked(&tx, &stored, true)?;
                if tags_changed {
                    self.replace_tags(&tx, &stored)?;
                }
                if alts_changed {
                    self.replace_alternates(&tx, &stored)?;
                }
                if let Some(before) = before_for_analysis
                    && !as_graded(&before).analysis_inputs_match(&as_graded(&stored))
                {
                    // The merge filled in moves, clocks or ratings: the graded analysis no longer
                    // describes the game. Same rule as a PGN edit: drop the analysis, keep every
                    // evaluation of a position the merged game still reaches.
                    let edit = PositionEdit::between(&before, &stored);
                    tx.execute(
                        "DELETE FROM analyses WHERE game_id = ?1",
                        [stored.id.as_str()],
                    )?;
                    if !edit.unchanged {
                        self.retain_evals(&tx, &stored.id, &edit)?;
                    }
                }
                UpsertResult {
                    game_id: stored.id.clone(),
                    outcome: UpsertOutcome::Updated,
                }
            }
        };
        tx.commit()?;
        Ok(result)
    }

    pub fn get_game(&self, id: &GameId) -> Result<Option<Game>> {
        match self.resolve_id(id.as_str())? {
            Some(primary) => {
                let Some((mut game, owner_override)) = self.load_game_with_override(&primary)?
                else {
                    return Ok(None);
                };
                game.user_color = match self.owner_side_for_game(&game, owner_override)? {
                    OwnerSide::White => Some(Color::White),
                    OwnerSide::Black => Some(Color::Black),
                    OwnerSide::Both | OwnerSide::Neither => None,
                };
                Ok(Some(game))
            }
            None => Ok(None),
        }
    }

    /// Fetch both records for a primary id and owner already resolved by the game list.
    /// One statement keeps the pair consistent and avoids two alternate-id lookups and
    /// another owner query per analysed game.
    pub fn listed_game_analysis(
        &self,
        summary: &GameSummary,
    ) -> Result<(Option<Game>, Option<GameAnalysis>)> {
        let sql = format!(
            "SELECT g.game_json, (SELECT json FROM analyses WHERE game_id = g.id
              ORDER BY {BEST_ANALYSIS_ORDER} LIMIT 1) FROM games g WHERE g.id = ?1"
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        let mut rows = statement.query([summary.id.as_str()])?;
        let Some(row) = rows.next()? else {
            return Ok((None, None));
        };
        let mut game: Game = serde_json::from_str(&row.get::<_, String>(0)?)?;
        game.user_color = summary.user_color;
        let analysis = row
            .get::<_, Option<String>>(1)?
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        Ok((Some(game), analysis))
    }

    /// Explicitly mark which side the archive owner played for this game, or pass `None` to
    /// clear the override and return to automatic account matching. Returns the effective side.
    pub fn set_game_owner_override(
        &self,
        id: &GameId,
        side: Option<OwnerSide>,
    ) -> Result<OwnerSide> {
        let primary = self
            .resolve_id(id.as_str())?
            .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
        let raw = side.map(|s| enum_text(&s)).transpose()?;
        self.conn.execute(
            "UPDATE games SET owner_override = ?1 WHERE id = ?2",
            rusqlite::params![raw, primary.as_str()],
        )?;
        let Some((game, owner_override)) = self.load_game_with_override(&primary)? else {
            return Err(CoreError::NotFound(primary.0));
        };
        self.owner_side_for_game(&game, owner_override)
    }

    /// The explicit per-game owner override stored on this game, or `None` when automatic.
    pub fn get_game_owner_override(&self, id: &GameId) -> Result<Option<OwnerSide>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT owner_override FROM games WHERE id = ?1",
                [primary.as_str()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        raw.as_deref().map(enum_from_text).transpose()
    }

    /// The effective owner side for this game (explicit override when set, else derived).
    pub fn get_game_owner_side(&self, id: &GameId) -> Result<Option<OwnerSide>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let Some((game, owner_override)) = self.load_game_with_override(&primary)? else {
            return Ok(None);
        };
        Ok(Some(self.owner_side_for_game(&game, owner_override)?))
    }

    /// The PGN saved before the first local edit, addressed by the primary game id.
    pub fn original_pgn(&self, id: &GameId) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT pgn FROM original_game_pgns WHERE game_id = ?1")?
            .query_row([id.as_str()], |row| row.get(0))
            .optional()?)
    }

    /// Save a parsed edit and preserve the original in the same transaction. Returns whether the
    /// stored analysis was invalidated; [`Archive::save_game_pgn_with_outcome`] says what was kept.
    pub fn save_game_pgn(&self, previous: &Game, edited: &Game) -> Result<bool> {
        Ok(self
            .save_game_pgn_with_outcome(previous, edited)?
            .invalidated)
    }

    /// Save a parsed edit and preserve the original in the same transaction.
    ///
    /// When the edit invalidates the graded analysis, only the analysis is dropped outright. If
    /// every position is unchanged the evaluations stay where they are. Otherwise each stored
    /// evaluation of a position the edited game still reaches (the unchanged prefix, and later
    /// positions reached again by transposition) moves to the retained store, which seeds the
    /// next run (see [`Archive::get_retained_evals`]); the rest are discarded.
    pub fn save_game_pgn_with_outcome(
        &self,
        previous: &Game,
        edited: &Game,
    ) -> Result<PgnEditAnalysis> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let stored = self.stored_game(&previous.id)?;
        if stored.pgn != previous.pgn || stored.updated_at != previous.updated_at {
            return Err(CoreError::Invalid(
                "This game changed in the library. Reopen the PGN editor to load the latest version.".into(),
            ));
        }

        let mut game = edited.clone();
        game.id = stored.id;
        // Known under the edited text too, so importing that again does not add a second copy.
        game.alternate_ids = unique(
            stored
                .alternate_ids
                .into_iter()
                .chain(content_ids_for_game(&game)),
        );
        game.alternate_ids.retain(|id| *id != game.id.0);
        game.tags = stored.tags;
        game.favourite = stored.favourite;
        game.user_color = stored.user_color;
        let analysis_invalidated = !previous.analysis_inputs_match(&game);
        tx.execute(
            "INSERT OR IGNORE INTO original_game_pgns (game_id, pgn) VALUES (?1, ?2)",
            rusqlite::params![game.id.as_str(), stored.pgn],
        )?;
        self.replace_row(&tx, &game)?;
        self.replace_alternates(&tx, &game)?;
        let mut outcome = PgnEditAnalysis {
            invalidated: analysis_invalidated,
            ..PgnEditAnalysis::default()
        };
        if analysis_invalidated {
            // `previous` is the stored version (checked above): the one the stored evals describe.
            let edit = PositionEdit::between(previous, &game);
            outcome.positions_unchanged = edit.unchanged;
            outcome.preserved_plies = edit.preserved_plies();
            tx.execute(
                "DELETE FROM analyses WHERE game_id = ?1",
                [game.id.as_str()],
            )?;
            if !edit.unchanged {
                outcome.retained_positions = self.retain_evals(&tx, &game.id, &edit)?;
            }
        }
        tx.commit()?;
        Ok(outcome)
    }

    /// Move the still-valid evaluations of an edited game from `evals` (and an earlier edit's
    /// retained store) into the retained store, dropping the rest. Returns how many were kept.
    fn retain_evals(&self, conn: &Connection, id: &GameId, edit: &PositionEdit) -> Result<usize> {
        let mut by_profile: Vec<(String, GameEvals)> = Vec::new();
        for (table, aligned) in [("evals", true), ("retained_evals", false)] {
            let mut statement = conn.prepare(&format!(
                "SELECT profile_id, json FROM {table} WHERE game_id = ?1 ORDER BY profile_id"
            ))?;
            let rows = statement.query_map([id.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (profile_id, json) = row?;
                let Ok(evals) = serde_json::from_str::<GameEvals>(&json) else {
                    continue;
                };
                let kept = edit.retain(&evals.positions, aligned);
                match by_profile
                    .iter_mut()
                    .find(|(stored, _)| *stored == profile_id)
                {
                    Some((_, existing)) => existing.positions.extend(kept),
                    None => by_profile.push((
                        profile_id,
                        GameEvals {
                            game_id: id.clone(),
                            profile: evals.profile,
                            positions: kept,
                        },
                    )),
                }
            }
        }
        conn.execute("DELETE FROM evals WHERE game_id = ?1", [id.as_str()])?;
        conn.execute(
            "DELETE FROM retained_evals WHERE game_id = ?1",
            [id.as_str()],
        )?;
        let mut retained = 0;
        for (profile_id, mut evals) in by_profile {
            evals.positions = deepest_per_position(evals.positions);
            if evals.positions.is_empty() {
                continue;
            }
            retained += evals.positions.len();
            conn.execute(
                "INSERT INTO retained_evals (game_id, profile_id, json) VALUES (?1, ?2, ?3)",
                rusqlite::params![id.as_str(), profile_id, serde_json::to_string(&evals)?],
            )?;
        }
        Ok(retained)
    }

    /// Evaluations kept from before a PGN edit that changed the moves, for every engine profile,
    /// shallowest first (so a consumer that lets the last match win takes the deepest). They are
    /// keyed by FEN, not by ply: positions the edited game reaches, in no particular game order.
    /// Empty once the game has been analysed again (storing evals clears them).
    pub fn get_retained_evals(&self, id: &GameId) -> Result<Vec<PositionEval>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(Vec::new());
        };
        let mut statement = self
            .conn
            .prepare("SELECT json FROM retained_evals WHERE game_id = ?1 ORDER BY profile_id")?;
        let rows = statement.query_map([primary.as_str()], |row| row.get::<_, String>(0))?;
        let mut positions = Vec::new();
        for json in rows {
            let evals: GameEvals = serde_json::from_str(&json?)?;
            positions.extend(evals.positions);
        }
        positions.sort_by_key(|position| position.depth);
        Ok(positions)
    }

    pub fn set_favourite(&self, id: &GameId, favourite: bool) -> Result<()> {
        // The read-modify-write of the whole row runs in one IMMEDIATE transaction, so a
        // concurrent upsert in another connection cannot be overwritten by a stale copy.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_favourite(&tx, id, favourite)?;
        tx.commit()?;
        Ok(())
    }

    /// Set the same favourite state for the whole selection in one transaction.
    pub fn set_favourites(&self, ids: &[GameId], favourite: bool) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for id in ids {
            self.write_favourite(&tx, id, favourite)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove games, retaining just their ids to prevent automatic re-import. This deletes
    /// tags, evaluations, analyses, the original PGN, the review progress, the saved review
    /// positions, the decision-journal entries and the training results. Any id a game is known under is accepted; ids
    /// that match no game are skipped. Returns how many were deleted.
    pub fn delete_games(&self, ids: &[GameId]) -> Result<usize> {
        self.delete_games_with(ids, true)
    }

    /// Like [`Archive::delete_games`], but keeps no record of the ids, so a later sync may bring
    /// the games back: linking a removed account again downloads its games like the first time.
    pub fn delete_games_for_unlink(&self, ids: &[GameId]) -> Result<usize> {
        self.delete_games_with(ids, false)
    }

    fn delete_games_with(&self, ids: &[GameId], block_reimport: bool) -> Result<usize> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut deleted = 0;
        for id in ids {
            let Some(primary) = self.resolve_id(id.as_str())? else {
                continue;
            };
            // A legacy daily game stored as bare `chesscom:<n>` records its typed daily id so
            // deleting it does not block automatic import of a live game with the same number.
            let deleted_primary = match chesscom_typed_id(primary.as_str()) {
                Some((None, number))
                    if self.chesscom_kind_of_primary(&primary)?
                        == Some(ChessComGameKind::Daily) =>
                {
                    format!("chesscom:daily-{number}")
                }
                _ => primary.0.clone(),
            };
            if block_reimport {
                tx.execute(
                    "INSERT OR IGNORE INTO deleted_game_ids (id, game_id)
                     SELECT ?1, ?2
                     UNION ALL
                     SELECT alt_id, game_id FROM game_alt_ids
                     WHERE game_id = ?2 AND (?1 = ?2 OR alt_id != ?2)",
                    rusqlite::params![deleted_primary, primary.as_str()],
                )?;
            }
            tx.execute(
                "DELETE FROM review_progress WHERE game_id = ?1",
                [primary.as_str()],
            )?;
            // Bookmarks and journal entries have no foreign key (a bookmark survives a re-import)
            // and keep the game id as it was given, so match the alternate ids too. This has to
            // run before the game row is deleted, which deletes its `game_alt_ids` rows as well.
            for table in ["review_bookmarks", "decision_journal"] {
                tx.execute(
                    &format!(
                        "DELETE FROM {table} WHERE game_id = ?1
                            OR game_id IN (SELECT alt_id FROM game_alt_ids WHERE game_id = ?1)"
                    ),
                    [primary.as_str()],
                )?;
            }
            training::delete_for_game(&tx, primary.as_str())?;
            deleted += tx.execute("DELETE FROM games WHERE id = ?1", [primary.as_str()])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// The favourite write itself; the caller holds the transaction.
    fn write_favourite(&self, conn: &Connection, id: &GameId, favourite: bool) -> Result<()> {
        let primary = self
            .resolve_id(id.as_str())?
            .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
        let current: i64 = conn
            .prepare_cached("SELECT favourite FROM games WHERE id = ?1")?
            .query_row([primary.as_str()], |row| row.get(0))
            .optional()?
            .ok_or_else(|| CoreError::NotFound(primary.0.clone()))?;
        if (current != 0) != favourite {
            let json_bool = if favourite { "true" } else { "false" };
            conn.prepare_cached(
                "UPDATE games
                 SET favourite = ?1,
                     game_json = json_set(game_json, '$.favourite', json(?2))
                 WHERE id = ?3",
            )?
            .execute(rusqlite::params![
                i64::from(favourite),
                json_bool,
                primary.as_str()
            ])?;
        }
        Ok(())
    }

    /// Games whose opening was not classified by `book_version`, unnamed ones included. Answered in
    /// SQL so the check every launch makes does not load the whole library to find nothing to do.
    /// The three ranges spell out `IS NOT ?1`, which SQLite cannot look up in an index, and the `+`
    /// keeps it from reading every game in order instead.
    pub fn games_with_other_opening_book(&self, book_version: &str) -> Result<Vec<GameId>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT id FROM games
             WHERE {BOOK_VERSION_SQL} IS NULL OR {BOOK_VERSION_SQL} < ?1 OR {BOOK_VERSION_SQL} > ?1
             ORDER BY +rowid"
        ))?;
        let ids = statement.query_map([book_version], |row| Ok(GameId(row.get(0)?)))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    /// Replace one game's book classification without going through import dedupe. Returns false
    /// when the stored value was already identical, so book-versioned archive refreshes stay lazy.
    pub fn set_opening(&self, id: &GameId, opening: Option<Opening>) -> Result<bool> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut game = self.stored_game(id)?;
        if game.opening == opening {
            return Ok(false);
        }
        game.opening = opening;
        self.replace_row(&tx, &game)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn set_tags(&self, id: &GameId, tags: &[String]) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut game = self.stored_game(id)?;
        game.tags = unique(tags.iter().cloned());
        self.replace_row(&tx, &game)?;
        self.replace_tags(&tx, &game)?;
        tx.commit()?;
        Ok(())
    }

    /// Names available for filtering, using the same case-insensitive comparison as the query.
    pub fn library_tags(&self) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT MIN(tag) AS name FROM tags
             WHERE lower(tag) != 'practice' AND length(trim(tag)) > 0
             GROUP BY lower(tag) ORDER BY lower(name), name",
        )?;
        let tags = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(tags)
    }

    /// Add or remove one tag across a selection while preserving the other stored tags.
    pub fn edit_library_tag(&self, ids: &[GameId], tag: &str, add: bool) -> Result<()> {
        let tag = if add { tag.trim() } else { tag };
        if tag.trim().is_empty() || tag.eq_ignore_ascii_case("practice") {
            return Err(CoreError::Invalid("Enter a non-reserved tag name.".into()));
        }
        if add && (tag.chars().count() > 80 || tag.chars().any(char::is_control)) {
            return Err(CoreError::Invalid(
                "A tag must have at most 80 characters and cannot contain control characters."
                    .into(),
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        {
            let mut read_tags = tx.prepare_cached(
                "SELECT json_extract(game_json, '$.tags') FROM games WHERE id = ?1",
            )?;
            let mut update_json = tx.prepare_cached(
                "UPDATE games SET game_json = json_set(game_json, '$.tags', json(?1)) WHERE id = ?2",
            )?;
            let mut insert_tag =
                tx.prepare_cached("INSERT OR IGNORE INTO tags (game_id, tag) VALUES (?1, ?2)")?;
            let mut delete_tag =
                tx.prepare_cached("DELETE FROM tags WHERE game_id = ?1 AND tag = ?2")?;
            for id in ids {
                let primary = self
                    .resolve_id(id.as_str())?
                    .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
                let raw_tags: Option<String> = read_tags
                    .query_row([primary.as_str()], |row| row.get(0))
                    .optional()?
                    .ok_or_else(|| CoreError::NotFound(primary.0.clone()))?;
                let mut tags: Vec<String> = match raw_tags {
                    Some(raw) => serde_json::from_str(&raw)?,
                    None => Vec::new(),
                };
                let exists = tags
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(tag));
                if exists == add {
                    continue;
                }
                if add {
                    tags.push(tag.to_owned());
                    update_json.execute(rusqlite::params![
                        serde_json::to_string(&tags)?,
                        primary.as_str()
                    ])?;
                    insert_tag.execute(rusqlite::params![primary.as_str(), tag])?;
                } else {
                    let mut removed = Vec::new();
                    tags.retain(|existing| {
                        if existing.eq_ignore_ascii_case(tag) {
                            removed.push(existing.clone());
                            false
                        } else {
                            true
                        }
                    });
                    update_json.execute(rusqlite::params![
                        serde_json::to_string(&tags)?,
                        primary.as_str()
                    ])?;
                    for gone in removed {
                        delete_tag.execute(rusqlite::params![primary.as_str(), gone])?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Named Library views in the archive settings. Filtering remains a UI-level preference.
    pub fn library_collections(&self) -> Result<BTreeMap<String, serde_json::Value>> {
        let mut statement = self.conn.prepare(
            "SELECT substr(key, length('library.collection.') + 1), value
             FROM settings WHERE key GLOB 'library.collection.*' ORDER BY key",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut collections = BTreeMap::new();
        for row in rows {
            let (name, filters) = row?;
            collections.insert(name, serde_json::from_str(&filters)?);
        }
        Ok(collections)
    }

    /// Save a collection, or remove it when filters are absent.
    pub fn save_library_collection(
        &self,
        name: &str,
        filters: Option<&serde_json::Value>,
    ) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(CoreError::Invalid(
                "Enter a collection name of 1–80 characters.".into(),
            ));
        }
        let key = format!("library.collection.{name}");
        if let Some(filters) = filters {
            if !filters.is_object() {
                return Err(CoreError::Invalid(
                    "Expected a Library filter object.".into(),
                ));
            }
            self.set_setting(&key, filters)?;
        } else {
            self.conn
                .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        }
        Ok(())
    }

    fn owner_side_for_game(
        &self,
        game: &Game,
        owner_override: Option<OwnerSide>,
    ) -> Result<OwnerSide> {
        if let Some(side) = owner_override {
            return Ok(side);
        }
        // A practice game is the archive owner's by construction; its stored colour is the
        // authority, not a linked account (the "You" player is not an account name).
        if game.platform == Platform::Practice {
            return Ok(match game.user_color {
                Some(Color::White) => OwnerSide::White,
                Some(Color::Black) => OwnerSide::Black,
                None => OwnerSide::Neither,
            });
        }
        let platform = enum_text(&game.platform)?;
        let white = game.white.name.to_lowercase();
        let black = game.black.name.to_lowercase();
        let mut statement = self.conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM accounts a
                            WHERE a.platform = ?1 AND a.is_owner = 1 AND lower(a.username) = ?2),
                    EXISTS (SELECT 1 FROM accounts a
                            WHERE a.platform = ?1 AND a.is_owner = 1 AND lower(a.username) = ?3)",
        )?;
        let (white, black) = statement
            .query_row(rusqlite::params![platform, white, black], |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?))
            })?;
        Ok(match (white, black) {
            (true, true) => OwnerSide::Both,
            (true, false) => OwnerSide::White,
            (false, true) => OwnerSide::Black,
            (false, false) => OwnerSide::Neither,
        })
    }

    pub(super) fn stored_game(&self, id: &GameId) -> Result<Game> {
        let primary = self
            .resolve_id(id.as_str())?
            .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
        self.load_game(&primary)?
            .ok_or_else(|| CoreError::NotFound(primary.0))
    }

    pub(super) fn load_game(&self, id: &GameId) -> Result<Option<Game>> {
        Ok(self.load_game_with_override(id)?.map(|(game, _)| game))
    }

    fn load_game_with_override(&self, id: &GameId) -> Result<Option<(Game, Option<OwnerSide>)>> {
        let row: Option<(String, Option<String>)> = self
            .conn
            .prepare_cached("SELECT game_json, owner_override FROM games WHERE id = ?1")?
            .query_row([id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        match row {
            Some((json, raw_override)) => {
                let game = serde_json::from_str(&json)?;
                let owner_override = raw_override
                    .as_deref()
                    .and_then(|value| enum_from_text::<OwnerSide>(value).ok());
                Ok(Some((game, owner_override)))
            }
            None => Ok(None),
        }
    }

    fn insert_game(
        &self,
        tx: &Transaction<'_>,
        game: &Game,
        incoming_local_only: bool,
    ) -> Result<()> {
        // When `import_game` already proved the incoming game is not local-only and no local-only
        // identities exist, skip rescanning `game.pgn` in `replace_row`.
        let check_provenance = incoming_local_only || provenance::has_recorded_identities(tx)?;
        self.replace_row_checked(tx, game, check_provenance)?;
        self.replace_tags(tx, game)?;
        self.replace_alternates(tx, game)?;
        Ok(())
    }

    fn replace_row(&self, conn: &Connection, game: &Game) -> Result<()> {
        self.replace_row_checked(conn, game, true)
    }

    fn replace_row_checked(
        &self,
        conn: &Connection,
        game: &Game,
        check_provenance: bool,
    ) -> Result<()> {
        let json = serde_json::to_string(game)?;
        let periods = serde_json::to_string(&game.time_control.periods)?;
        let sql = format!(
            "INSERT INTO games ({GAME_COLUMNS}) VALUES (
                 :id, :source, :platform, :external_id, :url,
                 :white_name, :white_l, :white_rating, :white_title,
                 :black_name, :black_l, :black_rating, :black_title,
                 :user_color, :result, :termination, :speed, :speed_origin,
                 :time_control_raw, :initial_ms, :increment_ms, :delay_ms, :delay_kind, :periods,
                 :daily_seconds, :rated, :started_at, :initial_fen, :ply_count,
                 :opening_eco, :opening_name, :opening_book_plies,
                 :pgn, :favourite, :imported_at, :updated_at, :game_json)
             ON CONFLICT(id) DO UPDATE SET
                 source = excluded.source,
                 platform = excluded.platform,
                 external_id = excluded.external_id,
                 url = excluded.url,
                 white_name = excluded.white_name,
                 white_l = excluded.white_l,
                 white_rating = excluded.white_rating,
                 white_title = excluded.white_title,
                 black_name = excluded.black_name,
                 black_l = excluded.black_l,
                 black_rating = excluded.black_rating,
                 black_title = excluded.black_title,
                 user_color = excluded.user_color,
                 result = excluded.result,
                 termination = excluded.termination,
                 speed = excluded.speed,
                 speed_origin = excluded.speed_origin,
                 time_control_raw = excluded.time_control_raw,
                 initial_ms = excluded.initial_ms,
                 increment_ms = excluded.increment_ms,
                 delay_ms = excluded.delay_ms,
                 delay_kind = excluded.delay_kind,
                 periods = excluded.periods,
                 daily_seconds = excluded.daily_seconds,
                 rated = excluded.rated,
                 started_at = excluded.started_at,
                 initial_fen = excluded.initial_fen,
                 ply_count = excluded.ply_count,
                 opening_eco = excluded.opening_eco,
                 opening_name = excluded.opening_name,
                 opening_book_plies = excluded.opening_book_plies,
                 pgn = excluded.pgn,
                 favourite = excluded.favourite,
                 imported_at = excluded.imported_at,
                 updated_at = excluded.updated_at,
                 game_json = excluded.game_json"
        );
        conn.prepare_cached(&sql)?.execute(named_params! {
            ":id": game.id.as_str(),
            ":source": enum_text(&game.source)?,
            ":platform": enum_text(&game.platform)?,
            ":external_id": game.external_id,
            ":url": game.url,
            ":white_name": game.white.name,
            ":white_l": game.white.name.to_lowercase(),
            ":white_rating": game.white.rating.map(i64::from),
            ":white_title": game.white.title,
            ":black_name": game.black.name,
            ":black_l": game.black.name.to_lowercase(),
            ":black_rating": game.black.rating.map(i64::from),
            ":black_title": game.black.title,
            ":user_color": game.user_color.map(|color| enum_text(&color)).transpose()?,
            ":result": enum_text(&game.result)?,
            ":termination": game.termination,
            ":speed": game.time_control.speed.map(|speed| enum_text(&speed)).transpose()?,
            ":speed_origin": enum_text(&game.time_control.speed_origin)?,
            ":time_control_raw": game.time_control.raw,
            ":initial_ms": as_i64(game.time_control.initial_ms),
            ":increment_ms": as_i64(game.time_control.increment_ms),
            ":delay_ms": as_i64(game.time_control.delay_ms),
            ":delay_kind": enum_text(&game.time_control.delay_kind)?,
            ":periods": periods,
            ":daily_seconds": game.time_control.daily_seconds_per_move.map(as_i64),
            ":rated": game.rated.map(i64::from),
            ":started_at": game.started_at,
            ":initial_fen": game.initial_fen,
            ":ply_count": i64::from(game.moves.len().min(usize::from(u16::MAX)) as u16),
            ":opening_eco": game.opening.as_ref().and_then(|opening| opening.eco.clone()),
            ":opening_name": game.opening.as_ref().map(|opening| opening.name.clone()),
            ":opening_book_plies": game
                .opening
                .as_ref()
                .and_then(|opening| opening.book_plies)
                .map(i64::from),
            ":pgn": game.pgn,
            ":favourite": i64::from(game.favourite),
            ":imported_at": game.imported_at,
            ":updated_at": game.updated_at,
            ":game_json": json,
        })?;
        if check_provenance {
            provenance::record_if_local_only(conn, game)?;
        }
        Ok(())
    }

    fn replace_tags(&self, conn: &Connection, game: &Game) -> Result<()> {
        conn.prepare_cached("DELETE FROM tags WHERE game_id = ?1")?
            .execute([game.id.as_str()])?;
        let mut statement =
            conn.prepare_cached("INSERT OR IGNORE INTO tags (game_id, tag) VALUES (?1, ?2)")?;
        for tag in &game.tags {
            statement.execute(rusqlite::params![game.id.as_str(), tag])?;
        }
        Ok(())
    }

    fn replace_alternates(&self, conn: &Connection, game: &Game) -> Result<()> {
        conn.prepare_cached("DELETE FROM game_alt_ids WHERE game_id = ?1")?
            .execute([game.id.as_str()])?;
        let mut statement = conn.prepare_cached(
            "INSERT OR IGNORE INTO game_alt_ids (alt_id, game_id) VALUES (?1, ?2)",
        )?;
        for alt in &game.alternate_ids {
            if alt == game.id.as_str() {
                continue;
            }
            statement.execute(rusqlite::params![alt, game.id.as_str()])?;
        }
        Ok(())
    }
}

/// How a PGN edit changed a game's positions, for deciding which evaluations stay valid.
pub(super) struct PositionEdit {
    /// Same start position and the same moves: every position is unchanged.
    pub(super) unchanged: bool,
    /// Leading positions (index 0 = start, i = after ply i) identical in both games, or `None`
    /// when the start position changed.
    prefix: Option<usize>,
    /// Position keys of every position the edited game reaches.
    reached: std::collections::HashSet<String>,
}

impl PositionEdit {
    pub(super) fn between(before: &Game, after: &Game) -> PositionEdit {
        let same_start = start_fen(before) == start_fen(after);
        let common = before
            .moves
            .iter()
            .zip(&after.moves)
            .take_while(|(old, new)| old.uci == new.uci)
            .count();
        let unchanged = same_start && common == before.moves.len() && common == after.moves.len();
        let reached = std::iter::once(start_fen(after))
            .chain(after.moves.iter().map(|record| record.fen_after.as_str()))
            .map(position_key)
            .collect();
        PositionEdit {
            unchanged,
            prefix: same_start.then_some(common),
            reached,
        }
    }

    fn preserved_plies(&self) -> u16 {
        self.prefix
            .map_or(0, |plies| u16::try_from(plies).unwrap_or(u16::MAX))
    }

    /// The evaluations in `positions` that still describe a position of the edited game.
    /// `aligned` evals are indexed like the pre-edit game, so the unchanged prefix is kept by
    /// index; every other position is kept when the edited game reaches the same position.
    /// Positions never analysed (no lines) carry nothing worth keeping.
    fn retain(&self, positions: &[PositionEval], aligned: bool) -> Vec<PositionEval> {
        positions
            .iter()
            .enumerate()
            .filter(|(index, eval)| {
                !eval.lines.is_empty()
                    && ((aligned && self.prefix.is_some_and(|prefix| *index <= prefix))
                        || self.reached.contains(&position_key(&eval.fen)))
            })
            .map(|(_, eval)| eval.clone())
            .collect()
    }
}

pub(super) fn start_fen(game: &Game) -> &str {
    match game.initial_fen.trim() {
        "" => START_FEN,
        fen => fen,
    }
}

/// Placement, side to move, castling rights and en-passant square: what an engine evaluation of
/// a FEN depends on, short of the move counters. The analysis runner matches seeds with its own
/// (stricter) key, so a coarse match here can only keep an evaluation it then declines to use.
fn position_key(fen: &str) -> String {
    fen.split_ascii_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One evaluation per position (the deepest; on a tie the one with more lines), in a stable order.
fn deepest_per_position(positions: Vec<PositionEval>) -> Vec<PositionEval> {
    let mut best: Vec<PositionEval> = Vec::with_capacity(positions.len());
    let mut index: HashMap<String, usize> = HashMap::with_capacity(positions.len());
    for eval in positions {
        let key = eval.fen.trim().to_string();
        match index.get(&key) {
            Some(&slot) => {
                let existing = &best[slot];
                if eval.depth > existing.depth
                    || (eval.depth == existing.depth && eval.lines.len() > existing.lines.len())
                {
                    best[slot] = eval;
                }
            }
            None => {
                index.insert(key, best.len());
                best.push(eval);
            }
        }
    }
    best
}

fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
