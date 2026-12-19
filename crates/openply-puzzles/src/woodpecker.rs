//! An ordered snapshot survives reanalysis and removal of the downloaded puzzle database.
use crate::model::{Puzzle, PuzzleSource};
use crate::store::{PuzzleError, PuzzleStore, Result};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct WoodpeckerOptions {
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
            // Sort just row ids, not millions of puzzle payloads.
            let mut query = conn.prepare(
                "SELECT json FROM puzzles WHERE rowid IN (
                 SELECT p.rowid FROM puzzles p WHERE p.source IN ('lichess','lichess_starter')
                 AND p.rating BETWEEN ?1 AND ?2
                 AND (?3 = '[]' OR p.id IN (SELECT puzzle_id FROM puzzle_themes
                     WHERE theme IN (SELECT value FROM json_each(?3))))
                 ORDER BY random() LIMIT ?4) ORDER BY random()",
            )?;
            query
                .query_map(
                    (
                        options.min_rating.unwrap_or(0),
                        options.max_rating.unwrap_or(i32::MAX),
                        serde_json::to_string(&options.themes)?,
                        options.size as u32,
                    ),
                    |row| row.get::<_, String>(0),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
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
