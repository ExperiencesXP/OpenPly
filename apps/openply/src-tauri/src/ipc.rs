//! The `#[tauri::command]` layer: one wrapper per [`Backend`] method, `snake_case` argument names
//! so the TypeScript side passes exactly the field names the wire types use.
//!
//! No logic lives here. Every wrapper is `async` so it runs on Tauri's runtime instead of the main
//! thread, and the returned JSON is the `Backend` value's own serde shape.

use std::sync::Arc;

use openply_coach::{CoachNote, Span};
use openply_core::archive::{
    AnalysisStudy, DecisionEntry, GameQuery, OwnerSide, ReviewBookmark, ReviewProgress,
};
use openply_core::{Game, GameAnalysis, LinkedAccount, Platform, PositionEval};
use openply_insights::{InsightsFilter, InsightsReport};
use openply_puzzles::model::{Puzzle, PuzzleQuery};
use openply_puzzles::store::{
    AttemptOutcome, AttemptRecord, DatabaseStatus, PuzzleStats, ThemeSolveRate,
};
use tauri::State;

use crate::bundle::ReviewBundle;
use crate::commands::{
    AccountView, Backend, BatchReport, BranchGrade, EditablePgn, EngineComparison, EngineReport,
    GameListItem, ImportOutcome, LinkHostReport, PgnEditOutcome, PositionValidation, SyncOutcome,
};
use crate::error::AppError;
use crate::openings::{ArchiveExplorer, ExplorerDatabase, RemoteExplorer};
use crate::review_tools::{
    AnnotatedPgnExport, ExportPgnOptions, PositionLookupResult, ReviewTablebaseReport, ThreatReport,
};
use crate::puzzles::{
    LichessPuzzleInfo, PuzzleDownloadStatus, PuzzleGeneration, PuzzleImportReport, TrainingAdd,
};
use crate::queue::{QueueSnapshot, RequestOutcome};
use crate::sealed_live::SealedLiveWarning;
use crate::settings::{AnalysisDepth, Settings};

type Shared<'a> = State<'a, Arc<Backend>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn list_games(
    state: Shared<'_>,
    query: Option<GameQuery>,
) -> Result<Vec<GameListItem>, AppError> {
    state.list_games(query)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn count_games(state: Shared<'_>, query: GameQuery) -> Result<u64, AppError> {
    state.count_games(query)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_cloud_eval(
    state: Shared<'_>,
    id: String,
    ply: usize,
) -> Result<Option<PositionEval>, AppError> {
    state.review_cloud_eval(&id, ply).await
}

/// Cloud evaluation of one position by FEN, for the analysis board.
#[tauri::command(rename_all = "snake_case")]
pub async fn cloud_eval_fen(
    state: Shared<'_>,
    fen: String,
) -> Result<Option<PositionEval>, AppError> {
    state.cloud_eval_fen(&fen).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_threat(
    state: Shared<'_>,
    game_id: Option<String>,
    ply: Option<usize>,
    fen_before: String,
    fen_after: String,
    played_uci: Option<String>,
    depth: Option<u16>,
) -> Result<ThreatReport, AppError> {
    state
        .review_threat(
            game_id.as_deref(),
            ply,
            &fen_before,
            &fen_after,
            played_uci.as_deref(),
            depth,
        )
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_tablebase(
    practice: PracticeShared<'_>,
    fen: String,
) -> Result<ReviewTablebaseReport, AppError> {
    practice.review_tablebase(&fen).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_find_position(
    state: Shared<'_>,
    fen: String,
    current_game_id: Option<String>,
    limit: Option<usize>,
) -> Result<PositionLookupResult, AppError> {
    let backend = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        backend.review_find_position(&fen, current_game_id.as_deref(), limit)
    })
    .await
    .map_err(|error| AppError::Archive(error.to_string()))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_annotated_pgn(
    state: Shared<'_>,
    options: ExportPgnOptions,
) -> Result<AnnotatedPgnExport, AppError> {
    state.export_annotated_pgn(&options)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_game(state: Shared<'_>, id: String) -> Result<Game, AppError> {
    state.get_game(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_analysis(state: Shared<'_>, id: String) -> Result<GameAnalysis, AppError> {
    state.get_analysis(&id)
}

/// The library star. Rejects when the game is not in the archive, so the UI can revert the click.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_favourite(state: Shared<'_>, id: String, favourite: bool) -> Result<(), AppError> {
    state.set_favourite(&id, favourite)
}

/// Explicitly mark White, Black, Both, or Neither as yourself for one game (or `None` to clear).
#[tauri::command(rename_all = "snake_case")]
pub async fn set_game_owner_override(
    state: Shared<'_>,
    id: String,
    side: Option<OwnerSide>,
) -> Result<OwnerSide, AppError> {
    state.set_game_owner_override(&id, side)
}

/// Saved review positions with their notes and named branches.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_review_bookmarks(state: Shared<'_>) -> Result<Vec<ReviewBookmark>, AppError> {
    state.review_bookmarks()
}

/// Replace the saved review positions (the UI edits the list as a whole).
#[tauri::command(rename_all = "snake_case")]
pub async fn save_review_bookmarks(
    state: Shared<'_>,
    items: Vec<ReviewBookmark>,
) -> Result<(), AppError> {
    state.save_review_bookmarks(&items)
}

/// Persisted decision-journal entries (optionally filtered to one game), newest first.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_decision_journal(
    state: Shared<'_>,
    game_id: Option<String>,
) -> Result<Vec<DecisionEntry>, AppError> {
    state.list_decision_journal(game_id.as_deref())
}

/// Persist or update one decision-journal entry.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_decision_entry(
    state: Shared<'_>,
    entry: DecisionEntry,
) -> Result<(), AppError> {
    state.save_decision_entry(&entry)
}

/// Delete one decision-journal entry by id.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_decision_entry(state: Shared<'_>, id: String) -> Result<(), AppError> {
    state.delete_decision_entry(&id)
}

/// Persisted review session progress for one game.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_review_progress(
    state: Shared<'_>,
    game_id: String,
) -> Result<Option<ReviewProgress>, AppError> {
    state.review_progress(&game_id)
}

/// All persisted review session progress records.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_review_progress(state: Shared<'_>) -> Result<Vec<ReviewProgress>, AppError> {
    state.list_review_progress()
}

/// Save or update one game's review session progress.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_review_progress(
    state: Shared<'_>,
    progress: ReviewProgress,
) -> Result<(), AppError> {
    state.save_review_progress(&progress)
}

/// Reset one game's persisted review progress back to unreviewed.
#[tauri::command(rename_all = "snake_case")]
pub async fn reset_review_progress(state: Shared<'_>, game_id: String) -> Result<(), AppError> {
    state.reset_review_progress(&game_id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_analysis_studies(state: Shared<'_>) -> Result<Vec<AnalysisStudy>, AppError> {
    state.analysis_studies()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_analysis_study(state: Shared<'_>, study: AnalysisStudy) -> Result<(), AppError> {
    state.save_analysis_study(&study)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_analysis_study(state: Shared<'_>, id: String) -> Result<(), AppError> {
    state.delete_analysis_study(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_coach_notes(state: Shared<'_>, id: String) -> Result<Vec<CoachNote>, AppError> {
    state.get_coach_notes(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_summary_line(state: Shared<'_>, id: String) -> Result<Vec<Span>, AppError> {
    state.get_summary_line(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn grade_branch_move(
    state: Shared<'_>,
    game_id: String,
    fen_before: String,
    uci: String,
    san: String,
    before: PositionEval,
    after: PositionEval,
) -> Result<BranchGrade, AppError> {
    state.grade_branch_move(&game_id, fen_before, uci, san, before, after)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_bundle(
    state: Shared<'_>,
    id: String,
    owner_override: Option<OwnerSide>,
) -> Result<ReviewBundle, AppError> {
    state.get_bundle_with_owner(&id, owner_override)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_settings(state: Shared<'_>) -> Result<Settings, AppError> {
    Ok(state.get_settings())
}

/// `acknowledged_warning: true` is required to turn `link.sealed_live` on (see
/// [`crate::sealed_live`]); every other save ignores it.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_settings(
    state: Shared<'_>,
    settings: Settings,
    acknowledged_warning: Option<bool>,
) -> Result<Settings, AppError> {
    state.set_settings(settings, acknowledged_warning)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_sealed_live_warning(state: Shared<'_>) -> Result<SealedLiveWarning, AppError> {
    Ok(state.get_sealed_live_warning())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_editable_pgn(state: Shared<'_>, id: String) -> Result<EditablePgn, AppError> {
    state.get_editable_pgn(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_game_pgn(
    state: Shared<'_>,
    id: String,
    expected_pgn: String,
    pgn: String,
) -> Result<PgnEditOutcome, AppError> {
    state.save_game_pgn(&id, &expected_pgn, &pgn)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn import_pgn_url(state: Shared<'_>, url: String) -> Result<ImportOutcome, AppError> {
    crate::pgn_stream::import_url(state.inner().clone(), &url).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn import_pgn(
    state: Shared<'_>,
    text: String,
    platform_hint: Option<Platform>,
) -> Result<ImportOutcome, AppError> {
    state.import_pgn(&text, platform_hint)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn sync_account(
    state: Shared<'_>,
    platform: Platform,
    username: String,
) -> Result<SyncOutcome, AppError> {
    state.sync_account(platform, &username).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn watched_pgn_status(
    state: State<'_, Arc<crate::watched_pgn::WatchedPgn>>,
) -> Result<crate::watched_pgn::WatchedPgnStatus, AppError> {
    Ok(state.status())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_watched_pgn_folder(
    state: State<'_, Arc<crate::watched_pgn::WatchedPgn>>,
    folder: Option<std::path::PathBuf>,
) -> Result<crate::watched_pgn::WatchedPgnStatus, AppError> {
    state.set_folder(folder)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_accounts(state: Shared<'_>) -> Result<Vec<AccountView>, AppError> {
    state.list_account_views()
}

/// `minutes: None` turns automatic syncing of the account off.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_account_auto_sync(
    state: Shared<'_>,
    platform: Platform,
    username: String,
    minutes: Option<u32>,
) -> Result<(), AppError> {
    state.set_account_auto_sync(platform, &username, minutes)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn add_account(
    state: Shared<'_>,
    platform: Platform,
    username: String,
) -> Result<LinkedAccount, AppError> {
    state.add_account(platform, &username)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_account_owner(
    state: Shared<'_>,
    platform: Platform,
    username: String,
    is_owner: bool,
) -> Result<(), AppError> {
    state.set_account_owner(platform, &username, is_owner)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_account(
    state: Shared<'_>,
    platform: Platform,
    username: String,
) -> Result<(), AppError> {
    state.remove_account(platform, &username)
}

/// `target` is how deep to go (`fast`, `deep`, `maximum`); without it the depth chosen in the
/// settings. A deepen action passes one explicitly.
#[tauri::command(rename_all = "snake_case")]
pub async fn request_analysis(
    state: Shared<'_>,
    id: String,
    target: Option<AnalysisDepth>,
) -> Result<RequestOutcome, AppError> {
    state.request_analysis(&id, target)
}

/// Move a waiting game to the front without interrupting the running game.
#[tauri::command(rename_all = "snake_case")]
pub async fn prioritise_analysis(state: Shared<'_>, id: String) -> Result<bool, AppError> {
    Ok(state.prioritise_analysis(&id))
}

/// Queue many games in one round trip; the queue still runs them one at a time.
#[tauri::command(rename_all = "snake_case")]
pub async fn request_analysis_batch(
    state: Shared<'_>,
    ids: Vec<String>,
    target: Option<AnalysisDepth>,
) -> Result<BatchReport, AppError> {
    state.request_analysis_batch(&ids, target)
}

/// Stop the running game and clear the queue. Answers how many games were stopped.
#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_all_analysis(state: Shared<'_>) -> Result<usize, AppError> {
    Ok(state.cancel_all_analysis())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pause_analysis(state: Shared<'_>) -> Result<(), AppError> {
    state.pause_analysis();
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn resume_analysis(state: Shared<'_>) -> Result<(), AppError> {
    state.resume_analysis();
    Ok(())
}

/// What the queue holds right now (the `analysis-queue` event carries the same shape).
#[tauri::command(rename_all = "snake_case")]
pub async fn analysis_queue(state: Shared<'_>) -> Result<QueueSnapshot, AppError> {
    Ok(state.analysis_queue())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_analysis(state: Shared<'_>, id: String) -> Result<bool, AppError> {
    Ok(state.cancel_analysis(&id))
}

/// Bounded Multi-PV 3 analysis of one try-a-move position, sharing the queue's UCI process.
#[tauri::command(rename_all = "snake_case")]
pub async fn analyse_position(
    state: Shared<'_>,
    fen: String,
    depth: u16,
) -> Result<PositionEval, AppError> {
    state.analyse_position(&fen, depth).await
}

/// Exact-depth (1..=40) Multi-PV 3 analysis of one position for the depth-stability study.
#[tauri::command(rename_all = "snake_case")]
pub async fn analyse_position_exact(
    state: Shared<'_>,
    fen: String,
    depth: u16,
) -> Result<PositionEval, AppError> {
    state.analyse_position_exact(&fen, depth).await
}

/// Authoritative position-legality check for the board editor.
#[tauri::command(rename_all = "snake_case")]
pub async fn validate_position(
    state: Shared<'_>,
    fen: String,
) -> Result<PositionValidation, AppError> {
    Ok(state.validate_position(&fen))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn engine_status(state: Shared<'_>) -> Result<EngineReport, AppError> {
    Ok(state.engine_status())
}

/// Multi-PV 3 comparison of one position with two engines at one shared depth.
#[tauri::command(rename_all = "snake_case")]
pub async fn compare_engines(
    state: Shared<'_>,
    fen: String,
    depth: u16,
    secondary_path: Option<String>,
) -> Result<EngineComparison, AppError> {
    state
        .compare_engines(&fen, depth, secondary_path.as_deref())
        .await
}

/// Registers the Ply Link native-messaging host. Only ever reached from an explicit user action.
#[tauri::command(rename_all = "snake_case")]
pub async fn install_link_host(state: Shared<'_>) -> Result<LinkHostReport, AppError> {
    state.install_link_host()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn uninstall_link_host(state: Shared<'_>) -> Result<LinkHostReport, AppError> {
    state.uninstall_link_host()
}

/// The registration that exists on disk right now (settings shows it without installing first).
#[tauri::command(rename_all = "snake_case")]
pub async fn link_host_status(state: Shared<'_>) -> Result<LinkHostReport, AppError> {
    Ok(state.link_host_status())
}

/// The insights report (claims, focus list, trend series) for the archive owner's games. Runs on
/// the blocking pool: a report over thousands of games is seconds of CPU, not an async wait.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_insights(
    state: Shared<'_>,
    filter: Option<InsightsFilter>,
) -> Result<InsightsReport, AppError> {
    let backend = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || backend.get_insights(filter))
        .await
        .map_err(|error| AppError::Archive(error.to_string()))?
}

// ---- Opening explorer ---------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub async fn archive_opening_explorer(
    state: Shared<'_>,
    fen: String,
) -> Result<ArchiveExplorer, AppError> {
    let backend = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || backend.archive_opening_explorer(&fen))
        .await
        .map_err(|error| AppError::Archive(error.to_string()))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn opening_explorer(
    state: Shared<'_>,
    database: ExplorerDatabase,
    fen: String,
) -> Result<RemoteExplorer, AppError> {
    state.opening_explorer(database, &fen).await
}

// ---- Practice (append-only command surface) ---------------------------------------------------
use openply_core::Color;
use openply_practice::lessons::{Goal, Lesson};
use openply_practice::repertoire::{MoveStat, Repertoire, ReviewSchedule};
use openply_practice::session::{MiniReview, PracticeGameInput};
use openply_practice::store::{LessonProgress, PracticeOverview, ReviewItem};
use openply_practice::strength::MoveChoice;
use openply_practice::tablebase::{MoveJudgement, TablebaseMove, TablebaseResponse};

use crate::practice::PracticeBackend;

type PracticeShared<'a> = State<'a, Arc<PracticeBackend>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_lessons() -> Result<Vec<Lesson>, AppError> {
    Ok(PracticeBackend::lessons().to_vec())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_overview(state: PracticeShared<'_>) -> Result<PracticeOverview, AppError> {
    state.overview()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_tablebase(
    state: PracticeShared<'_>,
    fen: String,
) -> Result<TablebaseResponse, AppError> {
    state.tablebase(&fen).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_judge(
    before: TablebaseResponse,
    uci: String,
    goal: Goal,
) -> Result<MoveJudgement, AppError> {
    Ok(openply_practice::tablebase::judge_move(
        &before, &uci, goal,
    )?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_best_defence(
    before: TablebaseResponse,
) -> Result<Option<TablebaseMove>, AppError> {
    Ok(openply_practice::tablebase::best_defence(&before).cloned())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_tablebase_enabled(state: PracticeShared<'_>) -> Result<bool, AppError> {
    state.tablebase_enabled()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_set_tablebase(
    state: PracticeShared<'_>,
    enabled: bool,
) -> Result<bool, AppError> {
    state.set_tablebase_enabled(enabled)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_record_lesson(
    state: PracticeShared<'_>,
    lesson_id: String,
    succeeded: bool,
    plies: u16,
) -> Result<LessonProgress, AppError> {
    state.record_lesson(&lesson_id, succeeded, plies)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_mine_repertoire(
    state: PracticeShared<'_>,
    name: String,
    color: Color,
    max_plies: u16,
) -> Result<Repertoire, AppError> {
    state.mine_repertoire(&name, color, max_plies)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_import_repertoire(
    state: PracticeShared<'_>,
    name: String,
    color: Color,
    pgn: String,
    max_plies: u16,
) -> Result<Repertoire, AppError> {
    state.import_repertoire(&name, color, &pgn, max_plies)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_repertoires(state: PracticeShared<'_>) -> Result<Vec<Repertoire>, AppError> {
    state.repertoires()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_opening_stats(
    state: PracticeShared<'_>,
    repertoire_id: String,
    fen: String,
) -> Result<Vec<MoveStat>, AppError> {
    state.opening_stats(&repertoire_id, &fen)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_review_move(
    state: PracticeShared<'_>,
    repertoire_id: String,
    fen: String,
    uci: String,
    correct: bool,
) -> Result<ReviewSchedule, AppError> {
    state.review_move(&repertoire_id, &fen, &uci, correct)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_due_reviews(
    state: PracticeShared<'_>,
    repertoire_id: String,
) -> Result<Vec<ReviewItem>, AppError> {
    state.due_reviews(&repertoire_id)
}

/// Rated practice opponent: the search itself always goes through the shared engine command.
#[tauri::command(rename_all = "snake_case")]
pub async fn practice_choose_move(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    fen: String,
    rating: Option<u16>,
    seed: u64,
) -> Result<MoveChoice, AppError> {
    practice
        .choose_engine_move(&state, &fen, rating, seed)
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_from_game(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    game_id: String,
    ply: u16,
) -> Result<PracticeGameInput, AppError> {
    practice.position_from_game(&state, &game_id, ply)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_finish(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    input: PracticeGameInput,
    evaluations: Vec<PositionEval>,
) -> Result<MiniReview, AppError> {
    practice.finish_practice(&state, input, evaluations).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_counts(state: Shared<'_>) -> Result<DatabaseStatus, AppError> {
    state.puzzle_counts()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_puzzles(
    state: Shared<'_>,
    query: Option<PuzzleQuery>,
) -> Result<Vec<Puzzle>, AppError> {
    state.list_puzzles(query)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn daily_puzzle(state: Shared<'_>, date: String) -> Result<Option<Puzzle>, AppError> {
    state.daily_puzzle(date)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_puzzles(
    state: Shared<'_>,
    include_opponent: bool,
) -> Result<PuzzleGeneration, AppError> {
    state.generate_puzzles(include_opponent)
}

/// "Add to training" from the review: one move becomes a puzzle.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_training_puzzle(
    state: Shared<'_>,
    id: String,
    ply: u16,
) -> Result<TrainingAdd, AppError> {
    state.add_training_puzzle(&id, ply)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn record_puzzle_attempt(
    state: Shared<'_>,
    puzzle_id: String,
    solved: bool,
    mode: String,
) -> Result<AttemptOutcome, AppError> {
    state.record_puzzle_attempt(puzzle_id, solved, mode)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_stats(state: Shared<'_>) -> Result<PuzzleStats, AppError> {
    state.puzzle_stats()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_history(
    state: Shared<'_>,
    limit: Option<usize>,
) -> Result<Vec<AttemptRecord>, AppError> {
    state.puzzle_history(limit)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_theme_rates(state: Shared<'_>) -> Result<Vec<ThemeSolveRate>, AppError> {
    state.puzzle_theme_rates()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_puzzle_database(state: Shared<'_>) -> Result<usize, AppError> {
    state.remove_puzzle_database()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn lichess_puzzle_info(state: Shared<'_>) -> Result<LichessPuzzleInfo, AppError> {
    Ok(state.lichess_puzzle_info())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn download_puzzle_database(
    state: Shared<'_>,
    url: Option<String>,
) -> Result<PuzzleImportReport, AppError> {
    state.download_puzzle_database(url).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_download_status(state: Shared<'_>) -> Result<PuzzleDownloadStatus, AppError> {
    Ok(state.puzzle_download_status())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_puzzle_download(state: Shared<'_>) -> Result<bool, AppError> {
    Ok(state.cancel_puzzle_download())
}

/* ------------------------------------------------------------------ voice models */

type Voices<'a> = State<'a, Arc<crate::voice_models::VoiceModels>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn voice_models_status(
    voices: Voices<'_>,
) -> Result<crate::voice_models::VoiceModelsStatus, AppError> {
    Ok(voices.status())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn download_voice_model(
    voices: Voices<'_>,
    id: String,
) -> Result<crate::voice_models::VoiceModelsStatus, AppError> {
    voices.download(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_voice_download(voices: Voices<'_>) -> Result<bool, AppError> {
    Ok(voices.cancel())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_voice_model(voices: Voices<'_>, id: String) -> Result<u64, AppError> {
    voices.delete(&id)
}

/* ---------------------------------------------------------------------- updater */

type Updater<'a> = State<'a, Arc<crate::updater::AppUpdater>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_status(
    state: Shared<'_>,
    updater: Updater<'_>,
) -> Result<crate::updater::UpdaterStatus, AppError> {
    let settings = state.get_settings();
    Ok(updater.status(&settings))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_check_prerequisites(
    updater: Updater<'_>,
) -> Result<crate::updater::BranchPrerequisites, AppError> {
    Ok(updater.check_prerequisites().await)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_list_branches(
    state: Shared<'_>,
    updater: Updater<'_>,
) -> Result<Vec<crate::updater::RemoteBranch>, AppError> {
    let settings = state.get_settings();
    updater.list_branches(&settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_check(
    state: Shared<'_>,
    updater: Updater<'_>,
    mode: Option<crate::settings::UpdateMode>,
    branch: Option<String>,
) -> Result<crate::updater::UpdateCheckResult, AppError> {
    let settings = state.get_settings();
    updater.check(&settings, mode, branch).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_start(
    state: Shared<'_>,
    updater: Updater<'_>,
    mode: Option<crate::settings::UpdateMode>,
    branch: Option<String>,
) -> Result<crate::updater::UpdaterStatus, AppError> {
    let settings = state.get_settings();
    updater.inner().start(settings, mode, branch)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_cancel(updater: Updater<'_>) -> Result<bool, AppError> {
    Ok(updater.cancel())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn updater_install_and_restart(
    app: tauri::AppHandle,
    state: Shared<'_>,
    updater: Updater<'_>,
) -> Result<(), AppError> {
    let (installer_path, install_kind) = updater.prepare_install_launch()?;
    let _ = state.cancel_all_analysis();
    crate::updater::spawn_installer_and_detach(
        &installer_path,
        install_kind,
        std::process::id(),
    )?;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        app.exit(0);
    });
    Ok(())
}
