//! Free-board analysis studies, review bookmarks, resumable review progress and
//! decision-journal persistence on [`Archive`].

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::{Archive, enum_from_text, enum_text, provenance};
use crate::{CoreError, Result};

/// One persisted decision-journal entry: the user's pre-reveal evaluation, candidate move,
/// confidence, and reasoning paired with the post-reveal engine/coach comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionEntry {
    pub id: String,
    pub game_id: String,
    pub ply: u32,
    pub fen: String,
    pub color: String,
    pub user_eval: String,
    pub candidate_uci: String,
    pub candidate_san: String,
    pub confidence: u8,
    pub reasoning: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revealed_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_best_uci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_best_san: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_eval_cp: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_eval_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_uci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_san: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coach_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_best: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_accurate: Option<bool>,
    #[serde(default)]
    pub missed_defense: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

/// User's review progress for a game, distinct from engine-analysis coverage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    #[default]
    Unreviewed,
    InReview,
    Reviewed,
}

/// Persisted per-game review session state: which key moments, variations, and coach explanations
/// the user has actually examined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewProgress {
    pub game_id: String,
    pub status: ReviewStatus,
    #[serde(default)]
    pub key_moments_total: u32,
    #[serde(default)]
    pub examined_plies: Vec<u32>,
    #[serde(default)]
    pub examined_variations: Vec<String>,
    #[serde(default)]
    pub examined_explanations: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ply: Option<u32>,
    #[serde(default)]
    pub updated_at: i64,
}

/// One saved review position. Field names match the UI's `ReviewBookmark` (camelCase), and
/// `branches` is the UI's variation tree, stored as opaque JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBookmark {
    pub game_id: String,
    pub ply: u32,
    pub position: String,
    pub game: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches: Option<serde_json::Value>,
}

/// A free-board study. Its source game, when supplied, is descriptive and may be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStudy {
    pub id: String,
    pub name: String,
    pub source_game: Option<StudySourceGame>,
    /// Screenshot-derived positions must stay off remote evaluation and explorer services.
    #[serde(default)]
    pub local_only: bool,
    pub tree: StudyTree,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudySourceGame {
    pub game_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ply: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyTree {
    pub fen: String,
    pub comment: String,
    pub moves: Vec<StudyMove>,
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyMove {
    /// An earlier entry in this tree, indexed with the root at zero.
    pub parent: usize,
    pub uci: String,
    pub comment: String,
}

impl Archive {
    /// Free-board studies, most recently edited first.
    pub fn analysis_studies(&self) -> Result<Vec<AnalysisStudy>> {
        let mut stmt = self
            .conn
            .prepare("SELECT study FROM analysis_studies ORDER BY updated_at DESC, id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn save_analysis_study(&self, study: &AnalysisStudy, now_ms: i64) -> Result<()> {
        if study.id.is_empty() || study.name.trim().is_empty() {
            return Err(CoreError::Invalid("study ID and name are required".into()));
        }
        if study.tree.selected > study.tree.moves.len()
            || study
                .tree
                .moves
                .iter()
                .enumerate()
                .any(|(i, node)| node.parent > i)
        {
            return Err(CoreError::Invalid("invalid study move tree".into()));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO analysis_studies (id, study, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET study = excluded.study, updated_at = excluded.updated_at",
            rusqlite::params![study.id, serde_json::to_string(study)?, now_ms],
        )?;
        provenance::record_study(&tx, study)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_analysis_study(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM analysis_studies WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every saved review position, in the order the user keeps them (newest first).
    pub fn review_bookmarks(&self) -> Result<Vec<ReviewBookmark>> {
        let mut statement = self.conn.prepare(
            "SELECT game_id, ply, position, game, note, branches FROM review_bookmarks
             ORDER BY sort_order, game_id, ply",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (game_id, ply, position, game, note, branches) = row?;
            let branches = match branches {
                Some(raw) => Some(serde_json::from_str(&raw)?),
                None => None,
            };
            out.push(ReviewBookmark {
                game_id,
                ply: ply.max(0) as u32,
                position,
                game,
                note,
                branches,
            });
        }
        Ok(out)
    }

    /// Replace the saved review positions with `items`, in one transaction. The UI edits the list
    /// as a whole, so the archive stores exactly what it was given; a later duplicate of the same
    /// game and ply wins over an earlier one.
    pub fn replace_review_bookmarks(&self, items: &[ReviewBookmark], now_ms: i64) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM review_bookmarks", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO review_bookmarks
                    (game_id, ply, sort_order, position, game, note, branches, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(game_id, ply) DO UPDATE SET
                    sort_order = excluded.sort_order, position = excluded.position,
                    game = excluded.game, note = excluded.note, branches = excluded.branches,
                    updated_at = excluded.updated_at",
            )?;
            for (order, item) in items.iter().enumerate() {
                let branches = match &item.branches {
                    Some(value) if !value.is_null() => Some(serde_json::to_string(value)?),
                    _ => None,
                };
                insert.execute(rusqlite::params![
                    item.game_id,
                    i64::from(item.ply),
                    order as i64,
                    item.position,
                    item.game,
                    item.note,
                    branches,
                    now_ms,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Return the persisted review session progress for one game, if any.
    pub fn get_review_progress(&self, game_id: &str) -> Result<Option<ReviewProgress>> {
        let row = self
            .conn
            .query_row(
                "SELECT game_id, status, key_moments_total, examined_plies, examined_variations,
                        examined_explanations, last_ply, updated_at
                 FROM review_progress
                 WHERE game_id = ?1",
                [game_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some(r) => Ok(Some(parse_review_progress(r)?)),
            None => Ok(None),
        }
    }

    /// Return all persisted review sessions, newest first.
    pub fn list_review_progress(&self) -> Result<Vec<ReviewProgress>> {
        let mut statement = self.conn.prepare(
            "SELECT game_id, status, key_moments_total, examined_plies, examined_variations,
                    examined_explanations, last_ply, updated_at
             FROM review_progress
             ORDER BY updated_at DESC, game_id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(parse_review_progress(row?)?);
        }
        Ok(out)
    }

    /// Persist or update one game's review session progress.
    pub fn save_review_progress(&self, progress: &ReviewProgress, now_ms: i64) -> Result<()> {
        let status = enum_text(&progress.status)?;
        let examined_plies = serde_json::to_string(&progress.examined_plies)?;
        let examined_variations = serde_json::to_string(&progress.examined_variations)?;
        let examined_explanations = serde_json::to_string(&progress.examined_explanations)?;
        let updated_at = if progress.updated_at > 0 {
            progress.updated_at
        } else {
            now_ms
        };
        self.conn.execute(
            "INSERT INTO review_progress
                (game_id, status, key_moments_total, examined_plies, examined_variations,
                 examined_explanations, last_ply, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(game_id) DO UPDATE SET
                status = excluded.status,
                key_moments_total = excluded.key_moments_total,
                examined_plies = excluded.examined_plies,
                examined_variations = excluded.examined_variations,
                examined_explanations = excluded.examined_explanations,
                last_ply = excluded.last_ply,
                updated_at = excluded.updated_at",
            rusqlite::params![
                progress.game_id,
                status,
                i64::from(progress.key_moments_total),
                examined_plies,
                examined_variations,
                examined_explanations,
                progress.last_ply.map(i64::from),
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// Delete persisted review progress for one game (resets it to unreviewed).
    pub fn delete_review_progress(&self, game_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM review_progress WHERE game_id = ?1", [game_id])?;
        Ok(())
    }

    /// Return persisted decision-journal entries (optionally filtered to one game), newest first.
    pub fn list_decision_entries(&self, game_id: Option<&str>) -> Result<Vec<DecisionEntry>> {
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<DecisionEntry> {
            let tags_raw: String = row.get(10)?;
            let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
            let matched_best: Option<i64> = row.get(20)?;
            let eval_accurate: Option<i64> = row.get(21)?;
            let missed_defense: i64 = row.get(22)?;
            Ok(DecisionEntry {
                id: row.get(0)?,
                game_id: row.get(1)?,
                ply: row.get::<_, i64>(2)?.max(0) as u32,
                fen: row.get(3)?,
                color: row.get(4)?,
                user_eval: row.get(5)?,
                candidate_uci: row.get(6)?,
                candidate_san: row.get(7)?,
                confidence: row.get::<_, i64>(8)?.clamp(1, 5) as u8,
                reasoning: row.get(9)?,
                tags,
                revealed_at: row.get(11)?,
                engine_best_uci: row.get(12)?,
                engine_best_san: row.get(13)?,
                engine_eval_cp: row.get::<_, Option<i64>>(14)?.map(|v| v as i32),
                engine_eval_label: row.get(15)?,
                played_uci: row.get(16)?,
                played_san: row.get(17)?,
                played_class: row.get(18)?,
                coach_summary: row.get(19)?,
                matched_best: matched_best.map(|v| v != 0),
                eval_accurate: eval_accurate.map(|v| v != 0),
                missed_defense: missed_defense != 0,
                created_at: row.get(23)?,
                updated_at: row.get(24)?,
            })
        };

        let mut out = Vec::new();
        if let Some(gid) = game_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                        confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                        engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                        coach_summary, matched_best, eval_accurate, missed_defense, created_at,
                        updated_at
                 FROM decision_journal
                 WHERE game_id = ?1
                 ORDER BY ply ASC, created_at DESC",
            )?;
            let rows = stmt.query_map([gid], map_row)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                        confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                        engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                        coach_summary, matched_best, eval_accurate, missed_defense, created_at,
                        updated_at
                 FROM decision_journal
                 ORDER BY created_at DESC, id ASC",
            )?;
            let rows = stmt.query_map([], map_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    /// Persist or update a decision-journal entry.
    pub fn save_decision_entry(&self, entry: &DecisionEntry, now_ms: i64) -> Result<()> {
        let tags = serde_json::to_string(&entry.tags)?;
        let created_at = if entry.created_at > 0 {
            entry.created_at
        } else {
            now_ms
        };
        let updated_at = if entry.updated_at > 0 {
            entry.updated_at
        } else {
            now_ms
        };
        self.conn.execute(
            "INSERT INTO decision_journal (
                id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                coach_summary, matched_best, eval_accurate, missed_defense, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19,
                ?20, ?21, ?22, ?23, ?24, ?25
             )
             ON CONFLICT(id) DO UPDATE SET
                game_id = excluded.game_id,
                ply = excluded.ply,
                fen = excluded.fen,
                color = excluded.color,
                user_eval = excluded.user_eval,
                candidate_uci = excluded.candidate_uci,
                candidate_san = excluded.candidate_san,
                confidence = excluded.confidence,
                reasoning = excluded.reasoning,
                tags = excluded.tags,
                revealed_at = excluded.revealed_at,
                engine_best_uci = excluded.engine_best_uci,
                engine_best_san = excluded.engine_best_san,
                engine_eval_cp = excluded.engine_eval_cp,
                engine_eval_label = excluded.engine_eval_label,
                played_uci = excluded.played_uci,
                played_san = excluded.played_san,
                played_class = excluded.played_class,
                coach_summary = excluded.coach_summary,
                matched_best = excluded.matched_best,
                eval_accurate = excluded.eval_accurate,
                missed_defense = excluded.missed_defense,
                updated_at = excluded.updated_at",
            rusqlite::params![
                entry.id,
                entry.game_id,
                i64::from(entry.ply),
                entry.fen,
                entry.color,
                entry.user_eval,
                entry.candidate_uci,
                entry.candidate_san,
                i64::from(entry.confidence.clamp(1, 5)),
                entry.reasoning,
                tags,
                entry.revealed_at,
                entry.engine_best_uci,
                entry.engine_best_san,
                entry.engine_eval_cp.map(i64::from),
                entry.engine_eval_label,
                entry.played_uci,
                entry.played_san,
                entry.played_class,
                entry.coach_summary,
                entry.matched_best.map(i64::from),
                entry.eval_accurate.map(i64::from),
                i64::from(entry.missed_defense),
                created_at,
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// Delete one decision-journal entry by id.
    pub fn delete_decision_entry(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM decision_journal WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---- internals -------------------------------------------------------------------------
}

#[allow(clippy::type_complexity)]
fn parse_review_progress(
    row: (
        String,
        String,
        i64,
        String,
        String,
        String,
        Option<i64>,
        i64,
    ),
) -> Result<ReviewProgress> {
    let (
        game_id,
        status_raw,
        key_moments_total,
        examined_plies_raw,
        examined_variations_raw,
        examined_explanations_raw,
        last_ply,
        updated_at,
    ) = row;
    let status = enum_from_text::<ReviewStatus>(&status_raw).unwrap_or(ReviewStatus::Unreviewed);
    let examined_plies: Vec<u32> = serde_json::from_str(&examined_plies_raw).unwrap_or_default();
    let examined_variations: Vec<String> =
        serde_json::from_str(&examined_variations_raw).unwrap_or_default();
    let examined_explanations: Vec<u32> =
        serde_json::from_str(&examined_explanations_raw).unwrap_or_default();
    Ok(ReviewProgress {
        game_id,
        status,
        key_moments_total: key_moments_total.max(0) as u32,
        examined_plies,
        examined_variations,
        examined_explanations,
        last_ply: last_ply.map(|p| p.max(0) as u32),
        updated_at,
    })
}
