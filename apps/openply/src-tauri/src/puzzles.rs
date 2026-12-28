use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use openply_coach::{CoachLanguage, CoachVoice};
use openply_core::archive::GameQuery;
use openply_core::{BlunderCause, Game, GameAnalysis, GameEvals, GameId};
use openply_puzzles::generate::{
    NotAPuzzle, ShieldDrill, generate_for_cause, generate_from_analysis, order_for_training,
    puzzle_for_move, shield_drills,
};
use openply_puzzles::model::{Puzzle, PuzzleQuery, PuzzleSource};
use openply_puzzles::store::{
    AttemptOutcome, AttemptRecord, DatabaseStatus, ImportSummary, PuzzleError, PuzzleStats,
    PuzzleStore, ThemeSolveRate,
};
use openply_puzzles::woodpecker::{WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::commands::Backend;
use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PuzzleGeneration {
    pub games: usize,
    pub generated: usize,
    pub inserted: usize,
}

/// The most puzzles one cause-targeted session is served.
const CAUSE_TRAINING_LIMIT: usize = 200;

/// Puzzles for one recorded blunder cause, and how much of the request could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CauseTraining {
    pub puzzles: Vec<Puzzle>,
    /// Distinct games asked about.
    pub games: usize,
    /// Of those, games that are gone, not analysed, or have no owner.
    pub unavailable: usize,
}

/// What "Add to training" did with one review move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingStatus {
    /// A new puzzle is in the training set.
    Added,
    /// The move was already a puzzle (added before, or by "generate from my games").
    AlreadyThere,
    /// Only inaccuracies, mistakes, misses and blunders can be drills.
    NotAnError,
    /// The stored analysis has no replayable best line for this position.
    NoSolution,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrainingAdd {
    pub status: TrainingStatus,
    /// The puzzle's id when it exists (added or already there).
    pub puzzle_id: Option<String>,
    /// Solver moves in the drill (1 for a single-move drill).
    pub solver_moves: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LichessPuzzleInfo {
    pub url: String,
    pub licence: String,
    pub compressed_size: u64,
    pub columns: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadPhase {
    #[default]
    Idle,
    Downloading,
    Importing,
    Complete,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleDownloadStatus {
    pub phase: DownloadPhase,
    pub url: String,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub imported: usize,
    pub rejected: usize,
    pub error: Option<String>,
}

impl Default for PuzzleDownloadStatus {
    fn default() -> Self {
        Self {
            phase: DownloadPhase::Idle,
            url: openply_puzzles::csv::LICHESS_PUZZLE_URL.to_string(),
            total_bytes: None,
            downloaded_bytes: 0,
            imported: 0,
            rejected: 0,
            error: None,
        }
    }
}

#[derive(Debug, Default)]
pub struct DownloadControl {
    status: Mutex<PuzzleDownloadStatus>,
    cancel: AtomicBool,
}

impl DownloadControl {
    fn status(&self) -> PuzzleDownloadStatus {
        self.status
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn update(&self, update: impl FnOnce(&mut PuzzleDownloadStatus)) {
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        update(&mut status);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn begin(&self, url: &str) -> Result<(), AppError> {
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if matches!(
            status.phase,
            DownloadPhase::Downloading | DownloadPhase::Importing
        ) {
            return Err(AppError::Invalid(
                "the puzzle database is already being downloaded or imported".into(),
            ));
        }
        self.cancel.store(false, Ordering::Relaxed);
        *status = PuzzleDownloadStatus {
            phase: DownloadPhase::Downloading,
            url: url.to_string(),
            ..PuzzleDownloadStatus::default()
        };
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PuzzleImportReport {
    pub inserted: usize,
    pub duplicates: usize,
    pub rejected: usize,
}

impl From<PuzzleError> for AppError {
    fn from(error: PuzzleError) -> Self {
        AppError::Archive(error.to_string())
    }
}

/// The download always comes from the built-in Lichess URL; the check keeps the transport honest
/// (HTTPS only; plain HTTP to loopback only for the unit-test fixture).
fn validate_download_url(raw: &str) -> Result<reqwest::Url, AppError> {
    let url = reqwest::Url::parse(raw).map_err(|error| AppError::Invalid(error.to_string()))?;
    let loopback_fixture =
        cfg!(test) && url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1"));
    if url.scheme() != "https" && !loopback_fixture {
        return Err(AppError::Invalid(
            "the puzzle database URL must use HTTPS".into(),
        ));
    }
    Ok(url)
}

/// Stalled connections fail instead of hanging the download (and its Cancel button) forever.
const DOWNLOAD_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Download only on explicit command. A `.partial` file resumes with Range; a complete file is
/// reused for an interrupted import. Cancellation leaves either file available for the next run.
async fn download_database_files(
    raw_url: &str,
    partial: &Path,
    complete: &Path,
    control: &DownloadControl,
) -> Result<u64, AppError> {
    if let Ok(metadata) = std::fs::metadata(complete) {
        return Ok(metadata.len());
    }
    let url = validate_download_url(raw_url)?;
    if let Some(parent) = partial.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(|error| AppError::Import(format!("puzzle database client: {error}")))?;
    let head = client
        .head(url.clone())
        .send()
        .await
        .map_err(|error| AppError::Import(format!("puzzle database HEAD failed: {error}")))?;
    if !head.status().is_success() {
        return Err(AppError::Import(format!(
            "puzzle database HEAD returned {}",
            head.status()
        )));
    }
    let total = head
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    control.update(|status| status.total_bytes = total);
    let offset = std::fs::metadata(partial)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if total == Some(offset) && offset > 0 {
        tokio::fs::rename(partial, complete).await?;
        return Ok(offset);
    }
    let request = client
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes={offset}-"));
    let mut response = request
        .send()
        .await
        .map_err(|error| AppError::Import(format!("puzzle database download failed: {error}")))?;
    if !response.status().is_success() {
        return Err(AppError::Import(format!(
            "puzzle database download returned {}",
            response.status()
        )));
    }
    let append = offset > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(partial)
        .await?;
    let mut downloaded = if append { offset } else { 0 };
    control.update(|status| status.downloaded_bytes = downloaded);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| AppError::Import(format!("puzzle database stream failed: {error}")))?
    {
        if control.cancelled() {
            return Err(AppError::Import("puzzle download cancelled".into()));
        }
        file.write_all(&chunk).await?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        control.update(|status| status.downloaded_bytes = downloaded);
    }
    file.flush().await?;
    drop(file);
    if let Some(expected) = total
        && downloaded != expected
    {
        return Err(AppError::Import(format!(
            "puzzle database is incomplete: got {downloaded} of {expected} bytes"
        )));
    }
    if complete.exists() {
        tokio::fs::remove_file(complete).await?;
    }
    tokio::fs::rename(partial, complete).await?;
    Ok(downloaded)
}

fn read_csv_record(reader: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut record = String::new();
    let mut quoted = false;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            if quoted {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "unterminated quoted CSV field",
                ));
            }
            return Ok((!record.is_empty()).then_some(record));
        }
        let bytes = line.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'"' {
                if quoted && bytes.get(index + 1) == Some(&b'"') {
                    index += 2;
                    continue;
                }
                quoted = !quoted;
            }
            index += 1;
        }
        record.push_str(&line);
        if !quoted {
            return Ok(Some(record));
        }
    }
}

fn import_zstd(
    store: &PuzzleStore,
    path: &Path,
    control: &DownloadControl,
) -> Result<PuzzleImportReport, AppError> {
    let file = std::fs::File::open(path)?;
    let decoder = zstd::stream::read::Decoder::new(file)?;
    let mut reader = BufReader::new(decoder);
    let header = read_csv_record(&mut reader)?
        .ok_or_else(|| AppError::Import("the puzzle CSV is empty".into()))?;
    let mut report = PuzzleImportReport::default();
    let mut batch = String::new();
    let mut records = 0_usize;
    while let Some(record) = read_csv_record(&mut reader)? {
        if control.cancelled() {
            return Err(AppError::Import("puzzle import cancelled".into()));
        }
        batch.push_str(&record);
        records += 1;
        if records == 500 {
            import_batch(store, &header, &batch, &mut report, control)?;
            batch.clear();
            records = 0;
        }
    }
    if records > 0 {
        import_batch(store, &header, &batch, &mut report, control)?;
    }
    if report.inserted + report.duplicates == 0 {
        return Err(AppError::Import(
            "the puzzle CSV contained no valid puzzles".into(),
        ));
    }
    Ok(report)
}

fn import_batch(
    store: &PuzzleStore,
    header: &str,
    records: &str,
    report: &mut PuzzleImportReport,
    control: &DownloadControl,
) -> Result<(), AppError> {
    let parsed = openply_puzzles::csv::parse_lichess_csv(&format!("{header}{records}"))
        .map_err(|error| AppError::Import(error.to_string()))?;
    report.rejected += parsed.errors.len();
    let ImportSummary {
        inserted,
        duplicates,
    } = store.import_puzzles(&parsed.puzzles)?;
    report.inserted += inserted;
    report.duplicates += duplicates;
    control.update(|status| {
        status.imported = report.inserted;
        status.rejected = report.rejected;
    });
    Ok(())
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

    pub fn woodpecker_sets(&self) -> Result<Vec<WoodpeckerSet>, AppError> {
        Ok(self.puzzles.woodpecker_sets()?)
    }

    pub fn create_woodpecker(&self, options: WoodpeckerOptions) -> Result<WoodpeckerSet, AppError> {
        options.validate()?;
        let mut games = Vec::new();
        if options.source == PuzzleSource::Game {
            self.visit_analyses(true, |game, analysis, evals| {
                games.extend(generate_from_analysis(game, analysis, evals, false));
                games.len() < options.size
            })?;
        }
        Ok(self
            .puzzles
            .create_woodpecker(&options, &games, crate::now_ms())?)
    }

    pub fn save_woodpecker(&self, progress: WoodpeckerProgress) -> Result<WoodpeckerSet, AppError> {
        Ok(self.puzzles.save_woodpecker(&progress, crate::now_ms())?)
    }

    pub fn rename_woodpecker(&self, id: i64, name: &str) -> Result<WoodpeckerSet, AppError> {
        Ok(self.puzzles.rename_woodpecker(id, name)?)
    }

    pub fn delete_woodpecker(&self, id: i64) -> Result<bool, AppError> {
        Ok(self.puzzles.delete_woodpecker(id)?)
    }

    pub fn blunder_shield(
        &self,
        limit: usize,
        language: CoachLanguage,
    ) -> Result<Vec<ShieldDrill>, AppError> {
        let limit = limit.clamp(1, 200);
        let settings = self.get_settings();
        // The drills keep the plain coach at full length, as before; only the language follows.
        let voice = CoachVoice {
            addressing: settings.coach_addressing,
            language,
            ..CoachVoice::default()
        };
        let mut drills = Vec::new();
        self.visit_analyses(true, |game, analysis, evals| {
            drills.extend(shield_drills(game, analysis, evals, voice));
            drills.len() < limit
        })?;
        drills.truncate(limit);
        Ok(drills)
    }

    pub fn generate_puzzles(&self, include_opponent: bool) -> Result<PuzzleGeneration, AppError> {
        let mut generated = Vec::new();
        let games = self.visit_analyses(false, |game, analysis, evals| {
            generated.extend(generate_from_analysis(
                game,
                analysis,
                evals,
                include_opponent,
            ));
            true
        })?;
        let inserted = self.puzzles.import_puzzles(&generated)?.inserted;
        Ok(PuzzleGeneration {
            games,
            generated: generated.len(),
            inserted,
        })
    }

    /// Release the archive lock before replaying moves or producing coach notes.
    fn visit_analyses(
        &self,
        require_owner: bool,
        mut visit: impl FnMut(&Game, &GameAnalysis, Option<&GameEvals>) -> bool,
    ) -> Result<usize, AppError> {
        let archive = self.archive();
        let summaries = {
            let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
            archive.list_games(&GameQuery {
                analysed_only: true,
                ..GameQuery::default()
            })?
        };
        for summary in &summaries {
            if require_owner && summary.user_color.is_none() {
                continue;
            }
            let (game, analysis, evals) = {
                let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
                let Some(game) = archive.get_game(&summary.id)? else {
                    continue;
                };
                if require_owner && game.user_color.is_none() {
                    continue;
                }
                let Some(analysis) = archive.get_analysis(&summary.id, None)? else {
                    continue;
                };
                let evals = archive.get_evals(
                    &summary.id,
                    require_owner.then_some(analysis.profile.id.as_str()),
                )?;
                (game, analysis, evals)
            };
            if !visit(&game, &analysis, evals.as_ref()) {
                break;
            }
        }
        Ok(summaries.len())
    }

    /// "Train this" on a blunder-cause claim: the owner's puzzles from `game_ids` whose current
    /// recorded cause is exactly `cause`, imported so attempts can be recorded. An unknown cause is
    /// an error and no match is an empty list: neither widens to other mistakes.
    pub fn cause_training(
        &self,
        cause: &str,
        game_ids: &[String],
    ) -> Result<CauseTraining, AppError> {
        let cause: BlunderCause =
            serde_json::from_value(serde_json::Value::String(cause.to_string()))
                .map_err(|_| AppError::Invalid(format!("unknown blunder cause: {cause}")))?;
        let ids: BTreeSet<&str> = game_ids.iter().map(String::as_str).collect();
        let mut puzzles = Vec::new();
        let mut unavailable = 0;
        for id in &ids {
            // Read as Review reads it: regraded under the current rules when it is older.
            let loaded = self
                .game(id)
                .and_then(|game| self.analysis(id).map(|analysis| (game, analysis)));
            let (game, analysis) = match loaded {
                Ok(loaded) => loaded,
                Err(AppError::GameNotFound(_) | AppError::NotAnalysed(_)) => {
                    unavailable += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            if game.user_color.is_none() {
                unavailable += 1;
                continue;
            }
            let evals = {
                let archive = self.archive();
                let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
                archive.get_evals(&game.id, Some(&analysis.profile.id))?
            };
            puzzles.extend(generate_for_cause(&game, &analysis, evals.as_ref(), cause));
        }
        order_for_training(&mut puzzles);
        puzzles.truncate(CAUSE_TRAINING_LIMIT);
        self.puzzles.import_puzzles(&puzzles)?;
        Ok(CauseTraining {
            puzzles,
            games: ids.len(),
            unavailable,
        })
    }

    /// "Add to training": turn one reviewed move into a puzzle from its stored analysis. Any
    /// error qualifies (see [`puzzle_for_move`]); adding the same move twice is a no-op.
    pub fn add_training_puzzle(&self, id: &str, ply: u16) -> Result<TrainingAdd, AppError> {
        let (game, analysis, evals) = {
            let archive = self.archive();
            let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
            let game_id = GameId(id.to_string());
            let game = archive
                .get_game(&game_id)?
                .ok_or_else(|| AppError::GameNotFound(id.to_string()))?;
            let analysis = archive
                .get_analysis(&game.id, None)?
                .ok_or_else(|| AppError::NotAnalysed(id.to_string()))?;
            let evals = archive.get_evals(&game.id, None)?;
            (game, analysis, evals)
        };
        let puzzle = match puzzle_for_move(&game, &analysis, evals.as_ref(), ply) {
            Ok(puzzle) => puzzle,
            Err(NotAPuzzle::NotAnError) | Err(NotAPuzzle::NoSuchMove) => {
                return Ok(TrainingAdd {
                    status: TrainingStatus::NotAnError,
                    puzzle_id: None,
                    solver_moves: 0,
                });
            }
            Err(NotAPuzzle::NoSolution) => {
                return Ok(TrainingAdd {
                    status: TrainingStatus::NoSolution,
                    puzzle_id: None,
                    solver_moves: 0,
                });
            }
        };
        let solver_moves = puzzle.moves.len().div_ceil(2);
        let puzzle_id = puzzle.id.clone();
        let existed = self.puzzles.get(&puzzle_id)?.is_some();
        if !existed {
            self.puzzles.import_puzzles(std::slice::from_ref(&puzzle))?;
        }
        Ok(TrainingAdd {
            status: if existed {
                TrainingStatus::AlreadyThere
            } else {
                TrainingStatus::Added
            },
            puzzle_id: Some(puzzle_id),
            solver_moves,
        })
    }

    pub fn record_puzzle_attempt(
        &self,
        puzzle_id: String,
        solved: bool,
        mode: String,
        rated: bool,
    ) -> Result<AttemptOutcome, AppError> {
        let miss_delay = self.get_settings().missed_puzzle_delay.unwrap_or_default();
        Ok(self.puzzles.record_attempt(
            &puzzle_id,
            solved,
            crate::now_ms(),
            &mode,
            rated,
            miss_delay,
        )?)
    }

    pub fn puzzle_stats(&self) -> Result<PuzzleStats, AppError> {
        Ok(self.puzzles.stats()?)
    }

    pub fn puzzle_history(
        &self,
        limit: Option<usize>,
        rated_only: Option<bool>,
    ) -> Result<Vec<AttemptRecord>, AppError> {
        Ok(self
            .puzzles
            .history(limit.unwrap_or(100), rated_only.unwrap_or(false))?)
    }

    pub fn puzzle_theme_rates(&self) -> Result<Vec<ThemeSolveRate>, AppError> {
        Ok(self.puzzles.theme_rates()?)
    }

    pub fn remove_puzzle_database(&self) -> Result<usize, AppError> {
        if matches!(
            self.puzzle_download.status().phase,
            DownloadPhase::Downloading | DownloadPhase::Importing
        ) {
            return Err(AppError::Invalid(
                "cancel the puzzle download before removing it".into(),
            ));
        }
        let removed = self.puzzles.remove_downloaded()?;
        let (partial, complete) = self.puzzle_file_paths();
        for path in [partial, complete] {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
        }
        self.puzzle_download.update(|status| {
            *status = PuzzleDownloadStatus::default();
        });
        Ok(removed)
    }

    pub fn puzzle_download_status(&self) -> PuzzleDownloadStatus {
        self.puzzle_download.status()
    }

    pub fn cancel_puzzle_download(&self) -> bool {
        let active = matches!(
            self.puzzle_download.status().phase,
            DownloadPhase::Downloading | DownloadPhase::Importing
        );
        if active {
            self.puzzle_download.cancel.store(true, Ordering::Relaxed);
        }
        active
    }

    /// Download and import the Lichess puzzle database from its built-in URL. The URL is not a
    /// parameter: the webview cannot make the shell fetch (and keep) anything else.
    pub async fn download_puzzle_database(
        self: &Arc<Self>,
    ) -> Result<PuzzleImportReport, AppError> {
        let url = openply_puzzles::csv::LICHESS_PUZZLE_URL;
        validate_download_url(url)?;
        self.puzzle_download.begin(url)?;
        let result = async {
            let (partial, complete) = self.puzzle_file_paths();
            download_database_files(url, &partial, &complete, &self.puzzle_download).await?;
            self.puzzle_download.update(|status| {
                status.phase = DownloadPhase::Importing;
            });
            // Millions of rows: decompress and insert on the blocking pool, not an async worker.
            let backend = Arc::clone(self);
            tokio::task::spawn_blocking(move || {
                import_zstd(&backend.puzzles, &complete, &backend.puzzle_download)
            })
            .await
            .map_err(|error| AppError::Import(error.to_string()))?
        }
        .await;
        match &result {
            Ok(_) => self.puzzle_download.update(|status| {
                status.phase = DownloadPhase::Complete;
                status.error = None;
            }),
            Err(error) => self.puzzle_download.update(|status| {
                status.phase = if self.puzzle_download.cancelled() {
                    DownloadPhase::Cancelled
                } else {
                    DownloadPhase::Failed
                };
                status.error = Some(error.to_string());
            }),
        }
        result
    }

    fn puzzle_file_paths(&self) -> (PathBuf, PathBuf) {
        let directory = self
            .database_path
            .parent()
            .unwrap_or_else(|| Path::new("."));
        (
            directory.join("lichess_db_puzzle.csv.zst.partial"),
            directory.join("lichess_db_puzzle.csv.zst"),
        )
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

#[cfg(test)]
mod download_tests {
    use super::*;
    use openply_puzzles::store::PuzzleStore;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const CSV: &str = "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags,DailyDate\n00sHx,q3k1nr/1pp1nQpp/3p4/1P2p3/4P3/B1PP1b2/B5PP/5K2 b k - 0 17,e8d7 a2e6 d7d8 f7f8,1760,80,83,72,mate mateIn2 middlegame short,https://lichess.org/yyznGmXs/black#34,Italian_Game,\n00sJb,Q1b2r1k/p2np2p/5bp1/q7/5P2/4B3/PPP3PP/2KR1B1R w - - 1 17,d1d7 a5e1 d7d1 e1e3 c1b1 e3b6,2235,76,97,64,advantage fork long,https://lichess.org/kiuvTFoE#33,Sicilian_Defense,\n";

    fn fixture() -> Vec<u8> {
        zstd::stream::encode_all(std::io::Cursor::new(CSV.as_bytes()), 1).unwrap()
    }

    #[test]
    fn a_small_zstd_fixture_decompresses_verifies_and_imports() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("puzzles.zst");
        std::fs::write(&path, fixture()).unwrap();
        let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
        let control = DownloadControl::default();
        let summary = import_zstd(&store, &path, &control).unwrap();
        assert_eq!(summary.inserted, 2);
        assert_eq!(store.counts().unwrap().downloaded, 2);
        assert!(store.get("00sHx").unwrap().is_some());
    }

    #[test]
    fn only_https_puzzle_downloads_are_accepted() {
        assert!(validate_download_url(openply_puzzles::csv::LICHESS_PUZZLE_URL).is_ok());
        for url in [
            "http://example.com/puzzles.zst",
            "http://localhost:8080/puzzles.zst",
            "http://[::1]:8080/puzzles.zst",
            "file:///etc/passwd",
        ] {
            assert!(validate_download_url(url).is_err(), "{url}");
        }
    }

    #[tokio::test]
    async fn the_download_path_uses_a_loopback_fixture() {
        let bytes = fixture();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/puzzles.zst", listener.local_addr().unwrap());
        let served = bytes.clone();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 1024];
                let count = stream.read(&mut request).unwrap();
                let head = String::from_utf8_lossy(&request[..count]);
                if head.starts_with("HEAD") {
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        served.len()
                    )
                    .unwrap();
                } else {
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        served.len()
                    )
                    .unwrap();
                    stream.write_all(&served).unwrap();
                }
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("download.partial");
        let complete = dir.path().join("download.zst");
        let control = DownloadControl::default();
        let downloaded = download_database_files(&url, &partial, &complete, &control)
            .await
            .unwrap();
        assert_eq!(downloaded, bytes.len() as u64);
        assert_eq!(std::fs::read(complete).unwrap(), bytes);
    }
}
