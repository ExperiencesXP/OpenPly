use openply_core::archive::GameQuery;
use openply_puzzles::generate::generate_from_analysis;
use openply_puzzles::model::{Puzzle, PuzzleQuery};
use openply_puzzles::store::{
    AttemptOutcome, AttemptRecord, DatabaseStatus, PuzzleError, PuzzleStats, ThemeSolveRate,
};
use serde::Serialize;

use crate::commands::Backend;
use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PuzzleGeneration {
    pub games: usize,
    pub generated: usize,
    pub inserted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LichessPuzzleInfo {
    pub url: String,
    pub licence: String,
    pub compressed_size: u64,
    pub columns: String,
}

impl From<PuzzleError> for AppError {
    fn from(error: PuzzleError) -> Self {
        AppError::Archive(error.to_string())
    }
}

impl Backend {
    pub fn puzzle_counts(&self) -> Result<DatabaseStatus, AppError> {
        Ok(self.puzzles.counts()?)
    }

    pub fn list_puzzles(&self, query: Option<PuzzleQuery>) -> Result<Vec<Puzzle>, AppError> {
        Ok(self.puzzles.list(&query.unwrap_or_default())?)
    }

    pub fn daily_puzzle(&self, date: String) -> Result<Option<Puzzle>, AppError> {
        Ok(self.puzzles.daily(&date)?)
    }

    pub fn generate_puzzles(&self, include_opponent: bool) -> Result<PuzzleGeneration, AppError> {
        let archive = self.archive();
        let summaries = {
            let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
            archive.list_games(&GameQuery {
                analysed_only: true,
                ..GameQuery::default()
            })?
        };
        let mut generated = Vec::new();
        for summary in &summaries {
            let (game, analysis, evals) = {
                let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
                let Some(game) = archive.get_game(&summary.id)? else {
                    continue;
                };
                let Some(analysis) = archive.get_analysis(&summary.id, None)? else {
                    continue;
                };
                let evals = archive.get_evals(&summary.id, None)?;
                (game, analysis, evals)
            };
            generated.extend(generate_from_analysis(
                &game,
                &analysis,
                evals.as_ref(),
                include_opponent,
            ));
        }
        let inserted = self.puzzles.import_puzzles(&generated)?.inserted;
        Ok(PuzzleGeneration {
            games: summaries.len(),
            generated: generated.len(),
            inserted,
        })
    }

    pub fn record_puzzle_attempt(
        &self,
        puzzle_id: String,
        solved: bool,
        mode: String,
    ) -> Result<AttemptOutcome, AppError> {
        Ok(self
            .puzzles
            .record_attempt(&puzzle_id, solved, crate::now_ms(), &mode)?)
    }

    pub fn puzzle_stats(&self) -> Result<PuzzleStats, AppError> {
        Ok(self.puzzles.stats()?)
    }

    pub fn puzzle_history(&self, limit: Option<usize>) -> Result<Vec<AttemptRecord>, AppError> {
        Ok(self.puzzles.history(limit.unwrap_or(100))?)
    }

    pub fn puzzle_theme_rates(&self) -> Result<Vec<ThemeSolveRate>, AppError> {
        Ok(self.puzzles.theme_rates()?)
    }

    pub fn remove_puzzle_database(&self) -> Result<usize, AppError> {
        Ok(self.puzzles.remove_downloaded()?)
    }

    pub fn lichess_puzzle_info(&self) -> LichessPuzzleInfo {
        LichessPuzzleInfo {
            url: openply_puzzles::csv::LICHESS_PUZZLE_URL.to_string(),
            licence: openply_puzzles::csv::LICHESS_PUZZLE_LICENCE.to_string(),
            // Verified by a live HEAD on 2026-11-25; the downloader refreshes this with its own HEAD.
            compressed_size: 309_751_173,
            columns: openply_puzzles::csv::LICHESS_PUZZLE_COLUMNS.join(","),
        }
    }
}
