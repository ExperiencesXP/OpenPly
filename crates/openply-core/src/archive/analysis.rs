//! Stored engine evaluations, graded game analyses, stale-analysis queries and the
//! shared position evaluation cache on [`Archive`].

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params_from_iter};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, Position};

use super::games::PositionEdit;
use super::{Archive, BEST_ANALYSIS_ORDER, BEST_ANALYSIS_ORDER_A2, RULES_VERSION_SQL, enum_text};
use crate::{
    CoreError, Game, GameAnalysis, GameEvals, GameId, PositionEval, Result, evals_search_ms,
};

/// One game whose best stored analysis predates the current grading rules version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleAnalysisRow {
    pub game_id: GameId,
    pub profile_id: String,
    pub rules_version: String,
    /// Whether this exact engine profile has stored evals to regrade from.
    pub has_evals: bool,
}

impl Archive {
    /// Store raw engine output. One row per (game, profile id); a deeper result replaces a
    /// shallower one for the same profile.
    pub fn put_evals(&self, evals: &GameEvals) -> Result<()> {
        // IMMEDIATE: this reads before it writes (see `upsert_game`).
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_evals(&tx, evals)?;
        tx.commit()?;
        Ok(())
    }

    /// The write of [`Archive::put_evals`]; the caller holds the transaction.
    fn write_evals(&self, conn: &Connection, evals: &GameEvals) -> Result<()> {
        let primary = self
            .resolve_id(evals.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(evals.game_id.0.clone()))?;
        let mut stored = evals.clone();
        stored.game_id = primary.clone();
        let new_depth = evals_depth(&stored.positions);
        let existing: Option<(u16, i64, String)> = conn
            .prepare_cached(
                "SELECT depth, updated_at, json FROM evals WHERE game_id = ?1 AND profile_id = ?2",
            )?
            .query_row(
                rusqlite::params![primary.as_str(), stored.profile.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (should_write, next_updated_at) = match &existing {
            None => (true, 1i64),
            Some((raw_depth, updated_at, existing_json)) => {
                // Earlier versions stored depth 0 for every game that ends in mate or stalemate.
                let existing_depth = if *raw_depth == 0 {
                    depth_of_json(existing_json)
                } else {
                    *raw_depth
                };
                let fingerprint_changed = weights_hash_of_json(existing_json)
                    .is_some_and(|prev_hash| prev_hash != stored.profile.weights_hash);
                let replace = new_depth >= existing_depth || fingerprint_changed;
                (replace, updated_at.saturating_add(1))
            }
        };
        if should_write {
            let json = serde_json::to_string(&stored)?;
            conn.execute(
                "INSERT INTO evals (game_id, profile_id, depth, json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(game_id, profile_id) DO UPDATE SET
                     json = excluded.json,
                     depth = excluded.depth,
                     updated_at = excluded.updated_at",
                rusqlite::params![
                    primary.as_str(),
                    stored.profile.id,
                    new_depth,
                    json,
                    next_updated_at
                ],
            )?;
        } else if let Some((0, _, existing_json)) = existing {
            conn.execute(
                "UPDATE evals SET depth = ?3 WHERE game_id = ?1 AND profile_id = ?2",
                rusqlite::params![
                    primary.as_str(),
                    stored.profile.id,
                    depth_of_json(&existing_json)
                ],
            )?;
        }
        // Full evals for the current moves supersede anything kept from before an edit.
        conn.execute(
            "DELETE FROM retained_evals WHERE game_id = ?1",
            [primary.as_str()],
        )?;
        Ok(())
    }

    /// Deepest stored evals for a game, optionally for one profile id.
    pub fn get_evals(&self, id: &GameId, profile_id: Option<&str>) -> Result<Option<GameEvals>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let json: Option<String> = match profile_id {
            Some(profile) => self
                .conn
                .prepare_cached(
                    "SELECT json FROM evals WHERE game_id = ?1 AND profile_id = ?2
                     ORDER BY depth DESC LIMIT 1",
                )?
                .query_row(rusqlite::params![primary.as_str(), profile], |row| {
                    row.get(0)
                })
                .optional()?,
            None => {
                let mut rows: Vec<(u16, u64, i64, String)> = self
                    .conn
                    .prepare_cached(
                        "SELECT depth, updated_at, json FROM evals WHERE game_id = ?1
                         ORDER BY depth DESC, updated_at DESC",
                    )?
                    .query_map([primary.as_str()], |row| {
                        Ok((row.get(0)?, 0u64, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                if rows.len() > 1 {
                    for (depth, search_ms, _, json) in &mut rows {
                        if let Ok(parsed) = serde_json::from_str::<GameEvals>(json) {
                            if *depth == 0 {
                                *depth = evals_depth(&parsed.positions);
                            }
                            *search_ms = evals_search_ms(&parsed.positions).unwrap_or(0);
                        }
                    }
                    rows.sort_by_key(|(depth, search_ms, updated_at, _)| {
                        std::cmp::Reverse((*depth, *search_ms, *updated_at))
                    });
                }
                rows.into_iter().next().map(|(_, _, _, json)| json)
            }
        };
        match json {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Store a graded analysis (replaces the previous one for the same game + profile id).
    pub fn put_analysis(&self, analysis: &GameAnalysis) -> Result<()> {
        let primary = self
            .resolve_id(analysis.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(analysis.game_id.0.clone()))?;
        let mut stored = analysis.clone();
        stored.game_id = primary.clone();
        let json = serde_json::to_string(&stored)?;
        let status = enum_text(&stored.status)?;
        self.conn.execute(
            "INSERT INTO analyses (game_id, profile_id, status, depth, created_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(game_id, profile_id) DO UPDATE SET
                 status = excluded.status,
                 depth = excluded.depth,
                 created_at = excluded.created_at,
                 json = excluded.json",
            rusqlite::params![
                primary.as_str(),
                stored.profile.id,
                status,
                stored.depth,
                stored.created_at,
                json
            ],
        )?;
        Ok(())
    }

    /// Store raw evals and the graded analysis together in one transaction.
    pub fn put_evals_and_analysis(&self, evals: &GameEvals, analysis: &GameAnalysis) -> Result<()> {
        // IMMEDIATE: the id lookups read before the writes (see `upsert_game`).
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_evals(&tx, evals)?;
        let analysis_primary = self
            .resolve_id(analysis.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(analysis.game_id.0.clone()))?;

        let mut stored_analysis = analysis.clone();
        stored_analysis.game_id = analysis_primary.clone();
        let analysis_json = serde_json::to_string(&stored_analysis)?;
        let status = enum_text(&stored_analysis.status)?;
        tx.execute(
            "INSERT INTO analyses (game_id, profile_id, status, depth, created_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(game_id, profile_id) DO UPDATE SET
                 status = excluded.status,
                 depth = excluded.depth,
                 created_at = excluded.created_at,
                 json = excluded.json",
            rusqlite::params![
                analysis_primary.as_str(),
                stored_analysis.profile.id,
                status,
                stored_analysis.depth,
                stored_analysis.created_at,
                analysis_json
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Store results from a job that may have overlapped a PGN edit or sync.
    /// Returns false if the job used stale inputs. Position evaluations can still be reused.
    pub fn put_game_analysis(
        &self,
        game: &Game,
        evals: &GameEvals,
        analysis: Option<&GameAnalysis>,
    ) -> Result<bool> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let stored = self.stored_game(&game.id)?;
        if !stored.analysis_inputs_match(game) && self.original_pgn(&stored.id)?.is_some() {
            return Ok(false);
        }
        // Whatever the provenance, results for a different sequence of positions (an import that
        // completed a truncated copy while the job ran) describe another game. Clocks
        // merged in meanwhile are tolerated here: a pushed copy routinely lacks them.
        if !PositionEdit::between(&stored, game).unchanged {
            return Ok(false);
        }
        self.write_evals(&tx, evals)?;
        if let Some(analysis) = analysis {
            // Sync can supply ratings while the engine runs. Keep the search, but
            // the grade must be recomputed with the current rating curves.
            if stored.white.rating != game.white.rating || stored.black.rating != game.black.rating
            {
                tx.commit()?;
                return Ok(false);
            }
            self.put_analysis(analysis)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Best stored analysis: the deepest Complete one, else the deepest Partial one.
    pub fn get_analysis(
        &self,
        id: &GameId,
        profile_id: Option<&str>,
    ) -> Result<Option<GameAnalysis>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let json: Option<String> = match profile_id {
            Some(profile) => self
                .conn
                .prepare_cached(
                    "SELECT json FROM analyses WHERE game_id = ?1 AND profile_id = ?2 LIMIT 1",
                )?
                .query_row(rusqlite::params![primary.as_str(), profile], |row| {
                    row.get(0)
                })
                .optional()?,
            None => self
                .conn
                .prepare_cached(&format!(
                    "SELECT json FROM analyses WHERE game_id = ?1
                         ORDER BY {BEST_ANALYSIS_ORDER} LIMIT 1"
                ))?
                .query_row([primary.as_str()], |row| row.get(0))
                .optional()?,
        };
        match json {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Games whose best stored analysis (the row [`Self::get_analysis`] and Insights read) was
    /// graded under a `rules_version` other than `current_rules_version`, newest games first.
    pub fn list_stale_analyses(
        &self,
        current_rules_version: &str,
    ) -> Result<Vec<StaleAnalysisRow>> {
        let sql = format!(
            "SELECT an.game_id, an.profile_id,
                    {RULES_VERSION_SQL} AS rules_version,
                    EXISTS(
                        SELECT 1 FROM evals e
                        WHERE e.game_id = an.game_id AND e.profile_id = an.profile_id
                    ) AS has_evals
             FROM analyses an
             JOIN games g ON g.id = an.game_id
             WHERE an.profile_id = (
                 SELECT a2.profile_id FROM analyses a2
                 WHERE a2.game_id = an.game_id
                 ORDER BY {BEST_ANALYSIS_ORDER_A2}
                 LIMIT 1
             )
             AND {RULES_VERSION_SQL} != ?1
             ORDER BY COALESCE(g.started_at, g.imported_at) DESC, an.game_id ASC"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([current_rules_version], |row| {
            Ok(StaleAnalysisRow {
                game_id: GameId(row.get(0)?),
                profile_id: row.get(1)?,
                rules_version: row.get(2)?,
                has_evals: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Read a backend-specific cached evaluation answer for one position. The JSON shape belongs
    /// to the backend (a cloud hit/miss includes its fetch time); the archive only keys it by FEN.
    pub fn get_cached_position(&self, fen: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM position_cache WHERE fen = ?1",
                [fen],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|json| serde_json::from_str(&json).map_err(Into::into))
            .transpose()
    }

    /// Insert or replace the cached evaluation answer for one position.
    pub fn put_cached_position(&self, fen: &str, value: &serde_json::Value) -> Result<()> {
        let raw = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO position_cache (fen, json) VALUES (?1, ?2)
             ON CONFLICT(fen) DO UPDATE SET json = excluded.json",
            rusqlite::params![fen, raw],
        )?;
        Ok(())
    }

    /// Read many cached position answers in chunked queries rather than one query per FEN.
    pub fn get_cached_positions(
        &self,
        keys: &[String],
    ) -> Result<HashMap<String, serde_json::Value>> {
        let mut out = HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        const CHUNK: usize = 500;
        for chunk in keys.chunks(CHUNK) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("SELECT fen, json FROM position_cache WHERE fen IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params_from_iter(chunk.iter().map(String::as_str)), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
            for row in rows {
                let (key, raw) = row?;
                if let Ok(value) = serde_json::from_str(&raw) {
                    out.insert(key, value);
                }
            }
        }
        Ok(out)
    }

    /// Insert or replace many cached position answers in one transaction.
    pub fn put_cached_positions(&self, entries: &[(String, serde_json::Value)]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO position_cache (fen, json) VALUES (?1, ?2)
                 ON CONFLICT(fen) DO UPDATE SET json = excluded.json",
            )?;
            for (key, value) in entries {
                let raw = serde_json::to_string(value)?;
                stmt.execute(rusqlite::params![key, raw])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Depth every position of a game was searched to. A final mate or stalemate has nothing to search
/// and does not count; any other position without lines counts with the depth it carries (0).
fn evals_depth(positions: &[PositionEval]) -> u16 {
    positions
        .iter()
        .filter(|position| !(position.lines.is_empty() && is_game_end(&position.fen)))
        .map(|position| position.depth)
        .min()
        .unwrap_or(0)
}

/// [`evals_depth`] of a stored row. A row that cannot be read is worth nothing.
fn depth_of_json(json: &str) -> u16 {
    serde_json::from_str::<GameEvals>(json).map_or(0, |evals| evals_depth(&evals.positions))
}

fn weights_hash_of_json(json: &str) -> Option<String> {
    serde_json::from_str::<GameEvals>(json)
        .ok()
        .map(|evals| evals.profile.weights_hash)
}

fn is_game_end(fen: &str) -> bool {
    Fen::from_ascii(fen.trim().as_bytes())
        .ok()
        .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok())
        .is_some_and(|position| position.legal_moves().is_empty())
}
