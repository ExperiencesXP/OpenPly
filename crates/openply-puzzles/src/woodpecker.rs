//! An ordered snapshot survives reanalysis and removal of the downloaded puzzle database.
use crate::model::{Puzzle, PuzzleSource};
use crate::store::{PuzzleError, PuzzleStore, Result};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params_from_iter};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_WOODPECKER_NAME_LEN: usize = 80;

/// Trim and validate a Woodpecker set name. Rejects empty and overly long names.
pub fn validate_woodpecker_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(PuzzleError::Woodpecker(
            "woodpecker set name cannot be empty".into(),
        ));
    }
    if trimmed.chars().count() > MAX_WOODPECKER_NAME_LEN {
        return Err(PuzzleError::Woodpecker(format!(
            "woodpecker set name must be {MAX_WOODPECKER_NAME_LEN} characters or fewer"
        )));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WoodpeckerOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub source: PuzzleSource,
    pub size: usize,
    pub min_rating: Option<i32>,
    pub max_rating: Option<i32>,
    #[serde(default)]
    pub themes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Cycle {
    pub cycle: u32,
    pub completed: u32,
    pub solved: u32,
    pub elapsed_ms: i64,
    pub last_played: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct WoodpeckerSet {
    pub id: i64,
    pub options: WoodpeckerOptions,
    pub cycles: Vec<Cycle>,
    pub puzzle: Puzzle,
    pub step: u32,
    pub pending_ms: i64,
}

#[derive(Debug, Deserialize)]
pub struct WoodpeckerProgress {
    pub set_id: i64,
    pub cycle: u32,
    pub slot: u32,
    /// Total active time on this puzzle, including any previous checkpoint.
    pub elapsed_ms: i64,
    pub step: u32,
    /// None checkpoints the current puzzle without recording an attempt.
    pub solved: Option<bool>,
}

impl WoodpeckerOptions {
    pub fn validate(&self) -> Result<()> {
        if let Some(name) = &self.name {
            validate_woodpecker_name(name)?;
        }
        if !matches!(self.size, 25 | 50 | 100 | 200)
            || self.source == PuzzleSource::LichessStarter
            || self
                .min_rating
                .zip(self.max_rating)
                .is_some_and(|(lo, hi)| lo > hi)
        {
            return Err(PuzzleError::Woodpecker(
                "Check the set size, source and rating range.".into(),
            ));
        }
        Ok(())
    }
}

impl PuzzleStore {
    /// Game puzzles come directly from the current player's analyses, never the shared
    /// puzzle pool (which can also contain opponent moves and obsolete positions).
    pub fn create_woodpecker(
        &self,
        options: &WoodpeckerOptions,
        games: &[Puzzle],
        now: i64,
    ) -> Result<WoodpeckerSet> {
        options.validate()?;
        let mut conn = self.conn()?;
        let puzzles = if options.source == PuzzleSource::Game {
            games
                .iter()
                .filter(|p| p.source == PuzzleSource::Game)
                .take(options.size)
                .map(serde_json::to_string)
                .collect::<std::result::Result<Vec<_>, _>>()?
        } else {
            sample_lichess_puzzles(&conn, options)?
        };
        if puzzles.len() < options.size {
            return Err(PuzzleError::Woodpecker(format!(
                "Found only {} of {} puzzles. Widen your filters, analyse more games or choose a smaller set.",
                puzzles.len(),
                options.size
            )));
        }
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO woodpecker_sets(options, created_at) VALUES (?1, ?2)",
            (serde_json::to_string(options)?, now),
        )?;
        let id = tx.last_insert_rowid();
        for (slot, json) in puzzles.iter().enumerate() {
            tx.execute(
                "INSERT INTO woodpecker_items(set_id, slot, puzzle) VALUES (?1, ?2, ?3)",
                (id, slot as u32, json),
            )?;
        }
        tx.execute(
            "INSERT INTO woodpecker_cycles(set_id, cycle) VALUES (?1, 1)",
            [id],
        )?;
        let set = read_set(&tx, id)?;
        tx.commit()?;
        Ok(set)
    }

    pub fn woodpecker_sets(&self) -> Result<Vec<WoodpeckerSet>> {
        let conn = self.conn()?;
        let mut stmt =
            conn.prepare("SELECT id FROM woodpecker_sets ORDER BY created_at DESC, id DESC")?;
        stmt.query_map([], |row| row.get(0))?
            .map(|id| read_set(&conn, id?))
            .collect()
    }

    pub fn save_woodpecker(
        &self,
        progress: &WoodpeckerProgress,
        now: i64,
    ) -> Result<WoodpeckerSet> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let set = read_set(&tx, progress.set_id)?;
        let active = set.cycles.last().unwrap();
        let solver_count = match set.puzzle.convention {
            crate::model::PuzzleConvention::OpponentFirst => set.puzzle.moves.len() / 2,
            crate::model::PuzzleConvention::SolverFirst => set.puzzle.moves.len().div_ceil(2),
        };
        if active.cycle != progress.cycle
            || active.completed != progress.slot
            || progress.elapsed_ms < set.pending_ms
            || progress.elapsed_ms > i64::MAX / 200
            || (progress.solved.is_none()
                && (progress.step < set.step || progress.step as usize >= solver_count))
        {
            return Err(PuzzleError::Woodpecker(
                "Progress changed. Reopen this set to resume.".into(),
            ));
        }
        let finished = progress.solved.is_some();
        tx.execute(
            "UPDATE woodpecker_cycles SET elapsed_ms = elapsed_ms - pending_ms + ?3,
            pending_ms = ?4, step = ?5 WHERE set_id = ?1 AND cycle = ?2",
            (
                set.id,
                active.cycle,
                progress.elapsed_ms,
                if finished { 0 } else { progress.elapsed_ms },
                if finished { 0 } else { progress.step },
            ),
        )?;
        if let Some(solved) = progress.solved {
            tx.execute(
                "INSERT INTO woodpecker_results(set_id, cycle, slot, solved, elapsed_ms, played_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (
                    set.id,
                    active.cycle,
                    progress.slot,
                    solved,
                    progress.elapsed_ms,
                    now,
                ),
            )?;
            if progress.slot as usize + 1 == set.options.size {
                tx.execute(
                    "INSERT INTO woodpecker_cycles(set_id, cycle) VALUES (?1, ?2)",
                    (set.id, active.cycle + 1),
                )?;
            }
        }
        let updated = read_set(&tx, set.id)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Rename a Woodpecker set in one transaction. Rejects empty, overly long and duplicate names.
    pub fn rename_woodpecker(&self, id: i64, name: &str) -> Result<WoodpeckerSet> {
        let trimmed = validate_woodpecker_name(name)?;
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT options FROM woodpecker_sets WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(raw) = raw else {
            return Err(PuzzleError::Woodpecker(format!(
                "unknown woodpecker set {id}"
            )));
        };
        let key = trimmed.to_lowercase();
        {
            let mut stmt = tx.prepare("SELECT options FROM woodpecker_sets WHERE id != ?1")?;
            let rows = stmt.query_map([id], |row| row.get::<_, String>(0))?;
            for row in rows {
                let other: WoodpeckerOptions = serde_json::from_str(&row?)?;
                if other
                    .name
                    .as_deref()
                    .is_some_and(|existing| existing.trim().to_lowercase() == key)
                {
                    return Err(PuzzleError::Woodpecker(
                        "a woodpecker set with that name already exists".into(),
                    ));
                }
            }
        }
        let mut options: WoodpeckerOptions = serde_json::from_str(&raw)?;
        options.name = Some(trimmed);
        tx.execute(
            "UPDATE woodpecker_sets SET options = ?2 WHERE id = ?1",
            (id, serde_json::to_string(&options)?),
        )?;
        let updated = read_set(&tx, id)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Delete a Woodpecker set and its items, cycles and results in one transaction.
    /// Never touches puzzles or games.
    pub fn delete_woodpecker(&self, id: i64) -> Result<bool> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM woodpecker_results WHERE set_id = ?1", [id])?;
        tx.execute("DELETE FROM woodpecker_cycles WHERE set_id = ?1", [id])?;
        tx.execute("DELETE FROM woodpecker_items WHERE set_id = ?1", [id])?;
        let deleted = tx.execute("DELETE FROM woodpecker_sets WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }
}

fn sample_lichess_puzzles(conn: &Connection, options: &WoodpeckerOptions) -> Result<Vec<String>> {
    let min_rating = options.min_rating.unwrap_or(0);
    let max_rating = options.max_rating.unwrap_or(i32::MAX);
    // Hold one read snapshot across all probes so SQLite does not re-acquire OS file locks on
    // every point lookup. `MIN(rowid)` / `MAX(rowid)` over `puzzles` are O(1) B-tree edge seeks.
    let tx = conn.unchecked_transaction()?;
    let bounds: Option<(i64, i64)> =
        tx.query_row("SELECT MIN(rowid), MAX(rowid) FROM puzzles", [], |row| {
            Ok(row
                .get::<_, Option<i64>>(0)?
                .zip(row.get::<_, Option<i64>>(1)?))
        })?;
    if let Some((min_id, max_id)) = bounds {
        let span = max_id.saturating_sub(min_id).saturating_add(1) as u64;
        if span >= options.size as u64 {
            let mut state: u64 =
                tx.query_row("SELECT random()", [], |row| row.get::<_, i64>(0))? as u64;
            if state == 0 {
                state = 0x9e37_79b9_7f4a_7c15;
            }
            let mut next_u64 = || -> u64 {
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^ (z >> 31)
            };
            let zone = u64::MAX - (u64::MAX % span);
            let mut sql = String::from(
                "SELECT p.json FROM puzzles p
                 WHERE p.rowid = ?1
                   AND p.source IN ('lichess','lichess_starter')
                   AND p.rating BETWEEN ?2 AND ?3",
            );
            let mut params = Vec::with_capacity(3 + options.themes.len());
            params.push(Value::Integer(0));
            params.push(Value::Integer(i64::from(min_rating)));
            params.push(Value::Integer(i64::from(max_rating)));
            if !options.themes.is_empty() {
                sql.push_str(" AND EXISTS (SELECT 1 FROM puzzle_themes t WHERE t.puzzle_id = p.id AND t.theme IN (");
                for (i, theme) in options.themes.iter().enumerate() {
                    if i > 0 {
                        sql.push_str(", ");
                    }
                    sql.push('?');
                    params.push(Value::Text(theme.clone()));
                }
                sql.push_str("))");
            }
            let mut probe = tx.prepare(&sql)?;
            let mut picked = Vec::with_capacity(options.size);
            let mut seen = HashSet::with_capacity(options.size);
            let max_probes = options.size.saturating_mul(24).max(1_000);
            for _ in 0..max_probes {
                let mut r = next_u64();
                while r >= zone {
                    r = next_u64();
                }
                let candidate = min_id + (r % span) as i64;
                if seen.contains(&candidate) {
                    continue;
                }
                params[0] = Value::Integer(candidate);
                if let Some(json) = probe
                    .query_row(params_from_iter(params.iter()), |row| {
                        row.get::<_, String>(0)
                    })
                    .optional()?
                {
                    seen.insert(candidate);
                    picked.push(json);
                    if picked.len() == options.size {
                        return Ok(picked);
                    }
                }
            }
        }
    }

    // Fallback for narrow rating windows, rare themes or shortages: sort just row ids.
    let mut query = tx.prepare(
        "SELECT json FROM puzzles WHERE rowid IN (
         SELECT p.rowid FROM puzzles p WHERE p.source IN ('lichess','lichess_starter')
         AND p.rating BETWEEN ?1 AND ?2
         AND (?3 = '[]' OR p.id IN (SELECT puzzle_id FROM puzzle_themes
             WHERE theme IN (SELECT value FROM json_each(?3))))
         ORDER BY random() LIMIT ?4) ORDER BY random()",
    )?;
    Ok(query
        .query_map(
            (
                min_rating,
                max_rating,
                serde_json::to_string(&options.themes)?,
                options.size as u32,
            ),
            |row| row.get::<_, String>(0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn read_set(conn: &Connection, id: i64) -> Result<WoodpeckerSet> {
    let options: String = conn.query_row(
        "SELECT options FROM woodpecker_sets WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    let mut stmt = conn.prepare("SELECT c.cycle, COUNT(r.slot), COALESCE(SUM(r.solved), 0), c.elapsed_ms,
        MAX(r.played_at), c.step, c.pending_ms FROM woodpecker_cycles c LEFT JOIN woodpecker_results r
        USING (set_id, cycle) WHERE c.set_id = ?1 GROUP BY c.cycle ORDER BY c.cycle")?;
    let mut rows = stmt.query([id])?;
    let mut cycles = Vec::new();
    let mut step = 0;
    let mut pending_ms = 0;
    while let Some(row) = rows.next()? {
        cycles.push(Cycle {
            cycle: row.get(0)?,
            completed: row.get(1)?,
            solved: row.get(2)?,
            elapsed_ms: row.get(3)?,
            last_played: row.get(4)?,
        });
        step = row.get(5)?;
        pending_ms = row.get(6)?;
    }
    let slot = cycles
        .last()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?
        .completed;
    let json: String = conn.query_row(
        "SELECT puzzle FROM woodpecker_items WHERE set_id = ?1 AND slot = ?2",
        (id, slot),
        |row| row.get(0),
    )?;
    Ok(WoodpeckerSet {
        id,
        options: serde_json::from_str(&options)?,
        cycles,
        puzzle: serde_json::from_str(&json)?,
        step,
        pending_ms,
    })
}
