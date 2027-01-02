//! The `#[tauri::command]` layer: one wrapper per [`Backend`] method, `snake_case` argument names
//! so the TypeScript side passes exactly the field names the wire types use.
//!
//! No logic lives here. Every wrapper is `async` so it runs on Tauri's runtime instead of the main
//! thread, and the returned JSON is the `Backend` value's own serde shape.

use std::path::PathBuf;
use std::sync::Arc;

use openply_coach::{CoachLanguage, PositionReply};
use openply_core::archive::{
    AnalysisStudy, DecisionEntry, GameQuery, OwnerSide, ReviewBookmark, ReviewProgress,
    TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals,
};
use openply_core::{Game, GameAnalysis, GameId, LinkedAccount, Platform, PositionEval};
use openply_insights::{InsightsFilter, InsightsReport};
use openply_puzzles::generate::ShieldDrill;
use openply_puzzles::model::{Puzzle, PuzzleQuery};
use openply_puzzles::store::{
    AttemptOutcome, AttemptRecord, DatabaseStatus, PuzzleStats, ThemeSolveRate,
};
use openply_puzzles::woodpecker::{WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet};
use tauri::State;

use crate::bundle::ReviewBundle;
use crate::commands::{
    AccountGameCounts, AccountView, Backend, BatchReport, BranchGrade, EditablePgn,
    EngineComparison, EngineReport, GameListItem, ImportOutcome, LinkCheckReport, LinkHostReport,
    PgnEditOutcome, PositionValidation, RemoveGames, ReviewSeed, SyncOutcome,
};
use crate::error::AppError;
use crate::library_export::{
    LibraryPgnExportOptions, LibraryPgnExportProgress, LibraryPgnExportResult,
};
use crate::openings::{ArchiveExplorer, ExplorerDatabase, RemoteExplorer};
use crate::puzzles::{
    CauseTraining, LichessPuzzleInfo, PuzzleDownloadStatus, PuzzleGeneration, PuzzleImportReport,
    TrainingAdd,
};
use crate::queue::{QueueSnapshot, RequestOutcome};
use crate::review_tools::{
    AnnotatedPgnExport, CandidateExplanation, ExportPgnOptions, PositionLookupResult,
    ReviewTablebaseReport, ThreatReport,
};
use crate::sealed_live::SealedLiveWarning;
use crate::settings::{AnalysisDepth, Settings};

type Shared<'a> = State<'a, Arc<Backend>>;

/// Run synchronous work (SQLite, parsing, grading) on the blocking pool so it never stalls the
/// async workers the engine readers, the analysis queue and every other command share.
pub(crate) async fn blocking<S, T, F>(state: &Arc<S>, work: F) -> Result<T, AppError>
where
    S: Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(&S) -> Result<T, AppError> + Send + 'static,
{
    let state = Arc::clone(state);
    tauri::async_runtime::spawn_blocking(move || work(&state))
        .await
        .map_err(|error| AppError::Archive(error.to_string()))?
}

/// Settings as the webview sees them: secrets are never sent back, only whether one is saved.
/// An incoming `None` token already means "leave the stored token alone" (see `set_settings`), so
/// a page that echoes these settings back keeps the stored tokens.
#[derive(Debug, Clone, serde::Serialize)]
pub struct WebSettings {
    #[serde(flatten)]
    pub settings: Settings,
    pub has_update_github_token: bool,
    pub has_lichess_explorer_token: bool,
    pub has_lichess_sync_token: bool,
    pub has_coach_ai_api_key: bool,
    /// Whether saved keys and tokens are in the system keychain (false: in the local archive).
    pub secrets_in_keychain: bool,
}

impl From<Settings> for WebSettings {
    fn from(mut settings: Settings) -> WebSettings {
        let saved = |token: &Option<String>| token.as_deref().is_some_and(|t| !t.trim().is_empty());
        let has_update_github_token = saved(&settings.update_github_token);
        let has_lichess_explorer_token = saved(&settings.lichess_explorer_token);
        let has_lichess_sync_token = saved(&settings.lichess_sync_token);
        let has_coach_ai_api_key = saved(&settings.coach_ai_api_key);
        settings.update_github_token = None;
        settings.lichess_explorer_token = None;
        settings.lichess_sync_token = None;
        settings.coach_ai_api_key = None;
        WebSettings {
            settings,
            has_update_github_token,
            has_lichess_explorer_token,
            has_lichess_sync_token,
            has_coach_ai_api_key,
            secrets_in_keychain: crate::secrets::in_keychain(),
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_games(
    state: Shared<'_>,
    query: Option<GameQuery>,
) -> Result<Vec<GameListItem>, AppError> {
    blocking(state.inner(), move |backend| backend.list_games(query)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn count_games(state: Shared<'_>, query: GameQuery) -> Result<u64, AppError> {
    blocking(state.inner(), move |backend| backend.count_games(query)).await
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
    game_id: Option<String>,
) -> Result<Option<PositionEval>, AppError> {
    state.cloud_eval_fen(&fen, game_id.as_deref()).await
}

/// Record screenshot-derived positions before they are handed to Practice or a repertoire.
#[tauri::command(rename_all = "snake_case")]
pub async fn mark_local_only_positions(
    state: Shared<'_>,
    fens: Vec<String>,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.mark_local_only_positions(&fens)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn game_is_local_only(state: Shared<'_>, game_id: String) -> Result<bool, AppError> {
    blocking(state.inner(), move |backend| {
        backend.game_is_local_only(&game_id)
    })
    .await
}

/// Asked when a board is loaded, so that the moves played on it keep the restriction.
#[tauri::command(rename_all = "snake_case")]
pub async fn position_is_local_only(
    state: Shared<'_>,
    fen: String,
    game_id: Option<String>,
) -> Result<bool, AppError> {
    blocking(state.inner(), move |backend| {
        backend.position_is_local_only(game_id.as_deref(), &fen)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn review_threat(
    state: Shared<'_>,
    game_id: Option<String>,
    ply: Option<usize>,
    fen_before: String,
    fen_after: String,
    played_uci: Option<String>,
    depth: Option<u16>,
    language: Option<CoachLanguage>,
) -> Result<ThreatReport, AppError> {
    state
        .review_threat(
            game_id.as_deref(),
            ply,
            &fen_before,
            &fen_after,
            played_uci.as_deref(),
            depth,
            language.unwrap_or_default(),
        )
        .await
}

/// "Why not <move>?" in Review: engine-checked, deterministic, offline.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn explain_candidate_move(
    state: Shared<'_>,
    fen: String,
    played_uci: Option<String>,
    candidate_uci: String,
    depth: Option<u16>,
    game_id: Option<String>,
    ply: Option<usize>,
    language: Option<CoachLanguage>,
) -> Result<CandidateExplanation, AppError> {
    state
        .explain_candidate_move(
            &fen,
            played_uci.as_deref(),
            &candidate_uci,
            depth,
            game_id.as_deref(),
            ply,
            language.unwrap_or_default(),
        )
        .await
}

/// Opt-in conversational coach, grounded in OpenPly's engine and grading facts.
#[tauri::command(rename_all = "snake_case")]
pub async fn coach_ai_chat(
    state: Shared<'_>,
    request: crate::coach_ai::CoachChatRequest,
    progress: tauri::ipc::Channel<crate::coach_ai::CoachProgress>,
) -> Result<crate::coach_ai::CoachChatReply, AppError> {
    state
        .coach_ai_chat(request, |event| {
            let _ = progress.send(event);
        })
        .await
}

/// Discover the models a Coach AI server offers (Settings → Coach AI).
#[tauri::command(rename_all = "snake_case")]
pub async fn coach_ai_list_models(
    state: Shared<'_>,
    request: crate::coach_ai::ListModelsRequest,
) -> Result<crate::coach_ai::ModelList, AppError> {
    state.coach_ai_list_models(request).await
}

/// Test a Coach AI server and model (Settings → Coach AI).
#[tauri::command(rename_all = "snake_case")]
pub async fn coach_ai_test_connection(
    state: Shared<'_>,
    request: crate::coach_ai::TestConnectionRequest,
) -> Result<crate::coach_ai::ConnectionTest, AppError> {
    state.coach_ai_test_connection(request).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_tablebase(
    practice: PracticeShared<'_>,
    fen: String,
    game_id: Option<String>,
) -> Result<ReviewTablebaseReport, AppError> {
    practice.review_tablebase(&fen, game_id.as_deref()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn review_find_position(
    state: Shared<'_>,
    fen: String,
    current_game_id: Option<String>,
    limit: Option<usize>,
) -> Result<PositionLookupResult, AppError> {
    blocking(state.inner(), move |backend| {
        backend.review_find_position(&fen, current_game_id.as_deref(), limit)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_annotated_pgn(
    state: Shared<'_>,
    options: ExportPgnOptions,
    language: Option<CoachLanguage>,
) -> Result<AnnotatedPgnExport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.export_annotated_pgn(&options, language.unwrap_or_default())
    })
    .await
}

/// Where the Library batch export writes its file. `None` when the user cancels the dialog.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_pgn_export_path(
    window: tauri::WebviewWindow,
    default_name: String,
    title: String,
) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title(title)
        .set_file_name(default_name)
        .add_filter("PGN", &["pgn"])
        .save_file()
        .await
        .map(|file| file.path().to_string_lossy().into_owned())
}

/// Write the selected Library games as one PGN, streaming each game to disk as it is read.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn export_library_pgn(
    state: Shared<'_>,
    id: u64,
    ids: Vec<String>,
    options: LibraryPgnExportOptions,
    path: String,
    language: Option<CoachLanguage>,
    progress: tauri::ipc::Channel<LibraryPgnExportProgress>,
) -> Result<LibraryPgnExportResult, AppError> {
    blocking(state.inner(), move |backend| {
        backend.export_library_pgn(
            id,
            &ids,
            &options,
            std::path::Path::new(&path),
            language.unwrap_or_default(),
            |done, total| {
                let _ = progress.send(LibraryPgnExportProgress { done, total });
            },
        )
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_library_pgn_export(state: Shared<'_>, id: u64) {
    state.cancel_library_pgn_export(id);
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_game(state: Shared<'_>, id: String) -> Result<Game, AppError> {
    blocking(state.inner(), move |backend| backend.get_game(&id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_analysis(state: Shared<'_>, id: String) -> Result<GameAnalysis, AppError> {
    blocking(state.inner(), move |backend| backend.get_analysis(&id)).await
}

/// The library star. Rejects when the game is not in the archive, so the UI can revert the click.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_favourite(state: Shared<'_>, id: String, favourite: bool) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.set_favourite(&id, favourite)
    })
    .await
}

/// Explicitly mark White, Black, Both, or Neither as yourself for one game (or `None` to clear).
#[tauri::command(rename_all = "snake_case")]
pub async fn set_game_owner_override(
    state: Shared<'_>,
    id: String,
    side: Option<OwnerSide>,
) -> Result<OwnerSide, AppError> {
    blocking(state.inner(), move |backend| {
        backend.set_game_owner_override(&id, side)
    })
    .await
}

/// Saved review positions with their notes and named branches.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_review_bookmarks(state: Shared<'_>) -> Result<Vec<ReviewBookmark>, AppError> {
    blocking(state.inner(), move |backend| backend.review_bookmarks()).await
}

/// Replace the saved review positions (the UI edits the list as a whole).
#[tauri::command(rename_all = "snake_case")]
pub async fn save_review_bookmarks(
    state: Shared<'_>,
    items: Vec<ReviewBookmark>,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_review_bookmarks(&items)
    })
    .await
}

/// Persisted decision-journal entries (optionally filtered to one game), newest first.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_decision_journal(
    state: Shared<'_>,
    game_id: Option<String>,
) -> Result<Vec<DecisionEntry>, AppError> {
    blocking(state.inner(), move |backend| {
        backend.list_decision_journal(game_id.as_deref())
    })
    .await
}

/// Persist or update one decision-journal entry.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_decision_entry(state: Shared<'_>, entry: DecisionEntry) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_decision_entry(&entry)
    })
    .await
}

/// Delete one decision-journal entry by id.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_decision_entry(state: Shared<'_>, id: String) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.delete_decision_entry(&id)
    })
    .await
}

/// Store one finished Clock, Calculation or Blunder Shield drill. Safe to send again.
#[tauri::command(rename_all = "snake_case")]
pub async fn record_training_result(
    state: Shared<'_>,
    result: TrainingResult,
) -> Result<bool, AppError> {
    blocking(state.inner(), move |backend| {
        backend.record_training_result(&result)
    })
    .await
}

/// Carry over the totals the webview kept before results were stored in the archive.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_training_baseline(
    state: Shared<'_>,
    section: TrainingSection,
    baseline: TrainingBaseline,
) -> Result<bool, AppError> {
    blocking(state.inner(), move |backend| {
        backend.import_training_baseline(section, &baseline)
    })
    .await
}

/// What one Train section adds up to.
#[tauri::command(rename_all = "snake_case")]
pub async fn training_totals(
    state: Shared<'_>,
    section: TrainingSection,
) -> Result<TrainingTotals, AppError> {
    blocking(state.inner(), move |backend| {
        backend.training_totals(section)
    })
    .await
}

/// Persisted review session progress for one game.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_review_progress(
    state: Shared<'_>,
    game_id: String,
) -> Result<Option<ReviewProgress>, AppError> {
    blocking(state.inner(), move |backend| {
        backend.review_progress(&game_id)
    })
    .await
}

/// All persisted review session progress records.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_review_progress(state: Shared<'_>) -> Result<Vec<ReviewProgress>, AppError> {
    blocking(state.inner(), move |backend| backend.list_review_progress()).await
}

/// Save or update one game's review session progress.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_review_progress(
    state: Shared<'_>,
    progress: ReviewProgress,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_review_progress(&progress)
    })
    .await
}

/// Reset one game's persisted review progress back to unreviewed.
#[tauri::command(rename_all = "snake_case")]
pub async fn reset_review_progress(state: Shared<'_>, game_id: String) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.reset_review_progress(&game_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_analysis_studies(state: Shared<'_>) -> Result<Vec<AnalysisStudy>, AppError> {
    blocking(state.inner(), move |backend| backend.analysis_studies()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_analysis_study(state: Shared<'_>, study: AnalysisStudy) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_analysis_study(&study)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_analysis_study(state: Shared<'_>, id: String) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.delete_analysis_study(&id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn grade_branch_move(
    state: Shared<'_>,
    game_id: String,
    fen_before: String,
    uci: String,
    san: String,
    before: PositionEval,
    after: PositionEval,
    ply: Option<usize>,
    language: Option<CoachLanguage>,
) -> Result<BranchGrade, AppError> {
    let language = language.unwrap_or_default();
    blocking(state.inner(), move |backend| {
        backend.grade_branch_move(&game_id, fen_before, uci, san, before, after, ply, language)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_review_seed(
    state: Shared<'_>,
    id: String,
    owner_override: Option<OwnerSide>,
    language: Option<CoachLanguage>,
) -> Result<ReviewSeed, AppError> {
    let language = language.unwrap_or_default();
    blocking(state.inner(), move |backend| {
        backend.get_review_seed_in(&id, owner_override, language)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_bundle(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    id: String,
    owner_override: Option<OwnerSide>,
    language: Option<CoachLanguage>,
) -> Result<ReviewBundle, AppError> {
    let practice = Arc::clone(practice.inner());
    blocking(state.inner(), move |backend| {
        let mut bundle =
            backend.get_bundle_in(&id, owner_override, language.unwrap_or_default())?;
        bundle.repertoire_deviation = practice.review_deviation(&bundle.game);
        Ok(bundle)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_grading_status(
    state: Shared<'_>,
) -> Result<crate::commands::GradingStatus, AppError> {
    blocking(state.inner(), |backend| backend.grading_status()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn regrade_stale_games(
    state: Shared<'_>,
    limit: usize,
    exclude: Vec<(String, String)>,
) -> Result<crate::commands::RegradeReport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.regrade_stale_games(limit, &exclude)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dismiss_grading_notice(state: Shared<'_>) -> Result<(), AppError> {
    blocking(state.inner(), |backend| backend.dismiss_grading_notice()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_settings(state: Shared<'_>) -> Result<WebSettings, AppError> {
    Ok(state.get_settings().into())
}

/// `acknowledged_warning: true` is required to turn `link.sealed_live` on (see
/// [`crate::sealed_live`]); every other save ignores it.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_settings(
    state: Shared<'_>,
    settings: Settings,
    acknowledged_warning: Option<bool>,
) -> Result<WebSettings, AppError> {
    let stored = state
        .set_settings_from_webview(settings, acknowledged_warning)
        .await?;
    Ok(stored.into())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_sealed_live_warning(state: Shared<'_>) -> Result<SealedLiveWarning, AppError> {
    Ok(state.get_sealed_live_warning())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_editable_pgn(state: Shared<'_>, id: String) -> Result<EditablePgn, AppError> {
    blocking(state.inner(), move |backend| backend.get_editable_pgn(&id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_game_pgn(
    state: Shared<'_>,
    id: String,
    expected_pgn: String,
    pgn: String,
) -> Result<PgnEditOutcome, AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_game_pgn(&id, &expected_pgn, &pgn)
    })
    .await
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
    blocking(state.inner(), move |backend| {
        backend.import_pgn(&text, platform_hint)
    })
    .await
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
    blocking(state.inner(), move |backend| backend.list_account_views()).await
}

/// `minutes: None` turns automatic syncing of the account off.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_account_auto_sync(
    state: Shared<'_>,
    platform: Platform,
    username: String,
    minutes: Option<u32>,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.set_account_auto_sync(platform, &username, minutes)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn add_account(
    state: Shared<'_>,
    platform: Platform,
    username: String,
) -> Result<LinkedAccount, AppError> {
    blocking(state.inner(), move |backend| {
        backend.add_account(platform, &username)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_account_owner(
    state: Shared<'_>,
    platform: Platform,
    username: String,
    is_owner: bool,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        backend.set_account_owner(platform, &username, is_owner)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn account_game_counts(
    state: Shared<'_>,
    platform: Platform,
    username: String,
) -> Result<AccountGameCounts, AppError> {
    blocking(state.inner(), move |backend| {
        backend.account_game_counts(platform, &username)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_account(
    state: Shared<'_>,
    platform: Platform,
    username: String,
    games: RemoveGames,
) -> Result<Vec<GameId>, AppError> {
    blocking(state.inner(), move |backend| {
        backend.remove_account(platform, &username, games)
    })
    .await
}

/// `target` is how deep to go (`fast`, `deep`, `maximum`); without it the depth chosen in the
/// settings. A deepen action passes one explicitly.
#[tauri::command(rename_all = "snake_case")]
pub async fn request_analysis(
    state: Shared<'_>,
    id: String,
    target: Option<AnalysisDepth>,
) -> Result<RequestOutcome, AppError> {
    blocking(state.inner(), move |backend| {
        backend.request_analysis(&id, target)
    })
    .await
}

/// Move a waiting game to the front without interrupting the running game. `asked` is set
/// when the user pressed Prioritise, unset when a review was opened: the settings tell them apart.
#[tauri::command(rename_all = "snake_case")]
pub async fn prioritise_analysis(
    state: Shared<'_>,
    id: String,
    asked: Option<bool>,
    focus_ply: Option<usize>,
) -> Result<bool, AppError> {
    Ok(state.prioritise_analysis(&id, asked.unwrap_or(false), focus_ply))
}

/// Queue many games in one round trip; the queue still runs them one at a time.
#[tauri::command(rename_all = "snake_case")]
pub async fn request_analysis_batch(
    state: Shared<'_>,
    ids: Vec<String>,
    target: Option<AnalysisDepth>,
) -> Result<BatchReport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.request_analysis_batch(&ids, target)
    })
    .await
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

/// Tell continuous open-game deepening which game (if any) is open in Review.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_review_game(state: Shared<'_>, id: Option<String>) -> Result<(), AppError> {
    state.set_review_game(id);
    Ok(())
}

/// Current status of continuous open-game deepening.
#[tauri::command(rename_all = "snake_case")]
pub async fn continuous_status(
    state: Shared<'_>,
) -> Result<crate::continuous::ContinuousStatus, AppError> {
    Ok(state.continuous_status())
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

/// The coach's questions and answers about one position, from searches the board already has.
#[tauri::command(rename_all = "snake_case")]
pub async fn position_talk(
    state: Shared<'_>,
    eval: PositionEval,
    before: Option<PositionEval>,
    uci: Option<String>,
    language: Option<CoachLanguage>,
) -> Result<Vec<PositionReply>, AppError> {
    Ok(state.position_talk(
        &eval,
        before.as_ref(),
        uci.as_deref(),
        language.unwrap_or_default(),
    ))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn analyse_infinite(
    state: Shared<'_>,
    id: u32,
    fen: String,
    updates: tauri::ipc::Channel<Option<PositionEval>>,
) -> Result<(), AppError> {
    state
        .analyse_infinite(id, &fen, |ev| updates.send(ev).is_ok())
        .await
}

/// Tauri requires an async command that borrows state to return a `Result`; this one cannot fail.
#[tauri::command(rename_all = "snake_case")]
pub async fn stop_infinite(state: Shared<'_>, id: u32) -> Result<(), AppError> {
    state.stop_infinite(id);
    Ok(())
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
pub async fn engine_status(
    state: Shared<'_>,
    ready: State<'_, tokio::sync::watch::Receiver<bool>>,
) -> Result<EngineReport, AppError> {
    // Don't show the first-run installer while a saved engine is still being verified.
    // The sender also drops if a manual selection supersedes discovery.
    let _ = ready.inner().clone().wait_for(|done| *done).await;
    Ok(state.engine_status())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn stockfish_releases(
    state: Shared<'_>,
    check: bool,
) -> Result<Vec<crate::engine_install::Release>, AppError> {
    state.stockfish_releases(check).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn install_stockfish(
    state: Shared<'_>,
    version: String,
    build_id: String,
    progress: tauri::ipc::Channel<crate::engine_install::Progress>,
) -> Result<EngineReport, AppError> {
    state
        .install_stockfish(&version, &build_id, |event| {
            let _ = progress.send(event);
        })
        .await
}

struct DialogSpec {
    title: &'static str,
    filter: Option<(&'static str, &'static [&'static str])>,
}

const ENGINE_DIALOG: DialogSpec = DialogSpec {
    title: "Choose a trusted UCI engine",
    #[cfg(windows)]
    filter: Some(("Programs", &["exe"])),
    #[cfg(not(windows))]
    filter: None,
};

const COMPARE_ENGINE_DIALOG: DialogSpec = DialogSpec {
    title: "Choose a comparison UCI engine",
    #[cfg(windows)]
    filter: Some(("Programs", &["exe"])),
    #[cfg(not(windows))]
    filter: None,
};

const WATCHED_FOLDER_DIALOG: DialogSpec = DialogSpec {
    title: "Choose a PGN folder to watch",
    filter: None,
};

const UPDATE_BUILD_FOLDER_DIALOG: DialogSpec = DialogSpec {
    title: "Choose a build folder for updates",
    filter: None,
};

const SYZYGY_FOLDER_DIALOG: DialogSpec = DialogSpec {
    title: "Choose a local Syzygy tablebase folder",
    filter: None,
};

const BACKUP_FILE_DIALOG: DialogSpec = DialogSpec {
    title: "Save an OpenPly backup",
    filter: Some(("OpenPly backup", &["sqlite"])),
};

const RESTORE_FILE_DIALOG: DialogSpec = DialogSpec {
    title: "Restore an OpenPly backup",
    filter: Some(("OpenPly backup", &["sqlite"])),
};

fn file_dialog(window: &tauri::WebviewWindow, spec: DialogSpec) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(spec.title)
        .set_parent(window);
    match spec.filter {
        Some((name, extensions)) => dialog.add_filter(name, extensions),
        None => dialog,
    }
}

fn picked_path(picked: Option<rfd::FileHandle>) -> Option<PathBuf> {
    picked.map(|file| file.path().to_path_buf())
}

async fn pick_file_path(window: &tauri::WebviewWindow, spec: DialogSpec) -> Option<PathBuf> {
    picked_path(file_dialog(window, spec).pick_file().await)
}

async fn pick_folder_path(window: &tauri::WebviewWindow, spec: DialogSpec) -> Option<PathBuf> {
    picked_path(file_dialog(window, spec).pick_folder().await)
}

async fn save_file_path(
    window: &tauri::WebviewWindow,
    spec: DialogSpec,
    file_name: String,
) -> Option<PathBuf> {
    picked_path(
        file_dialog(window, spec)
            .set_file_name(file_name)
            .save_file()
            .await,
    )
}

fn path_string(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// Picking only fills the form. The normal settings checks still gate execution.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_engine_file(window: tauri::WebviewWindow) -> Option<String> {
    pick_file_path(&window, ENGINE_DIALOG)
        .await
        .map(path_string)
}

/// Picking only fills the comparison engine form. Saving still runs the engine safety checks.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_compare_engine_file(window: tauri::WebviewWindow) -> Option<String> {
    pick_file_path(&window, COMPARE_ENGINE_DIALOG)
        .await
        .map(path_string)
}

/// Picking only fills the watched-folder field. Watching starts only after saving.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_watched_pgn_folder(window: tauri::WebviewWindow) -> Option<String> {
    pick_folder_path(&window, WATCHED_FOLDER_DIALOG)
        .await
        .map(path_string)
}

/// Picking only fills the update build-folder field. Saving applies it.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_update_build_folder(window: tauri::WebviewWindow) -> Option<String> {
    pick_folder_path(&window, UPDATE_BUILD_FOLDER_DIALOG)
        .await
        .map(path_string)
}

/// Picking only fills the local Syzygy folder field. Saving checks and applies it.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_syzygy_folder(window: tauri::WebviewWindow) -> Option<String> {
    pick_folder_path(&window, SYZYGY_FOLDER_DIALOG)
        .await
        .map(path_string)
}

/// Save a copy of the archive where the user chooses. `None` when the dialog was cancelled.
#[tauri::command(rename_all = "snake_case")]
pub async fn backup_archive(
    window: tauri::WebviewWindow,
    state: Shared<'_>,
    include_preferences: Option<bool>,
    web_preferences: Option<serde_json::Value>,
) -> Result<Option<crate::archive_backup::BackupSaved>, AppError> {
    let Some(dest) = save_file_path(
        &window,
        BACKUP_FILE_DIALOG,
        openply_core::backup::backup_file_name(crate::now_ms()),
    )
    .await
    else {
        return Ok(None);
    };
    let include_preferences = include_preferences.unwrap_or(true);
    blocking(state.inner(), move |backend| {
        crate::archive_backup::write_backup_with(
            &backend.database_path,
            &dest,
            include_preferences,
            web_preferences.as_ref(),
        )
    })
    .await
    .map(Some)
}

/// Check a backup the user picks and stage it for the next start. `None` when cancelled.
#[tauri::command(rename_all = "snake_case")]
pub async fn stage_archive_restore(
    window: tauri::WebviewWindow,
    state: Shared<'_>,
) -> Result<Option<openply_core::backup::BackupInfo>, AppError> {
    let Some(source) = pick_file_path(&window, RESTORE_FILE_DIALOG).await else {
        return Ok(None);
    };
    blocking(state.inner(), move |backend| {
        crate::archive_backup::stage_restore(&backend.database_path, &source)
    })
    .await
    .map(Some)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_archive_restore(state: Shared<'_>) -> Result<(), AppError> {
    blocking(state.inner(), |backend| {
        crate::archive_backup::cancel_restore(&backend.database_path)
    })
    .await
}

/// Choose separately whether the staged restore uses the preferences in the backup.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_archive_restore_preferences(
    state: Shared<'_>,
    use_preferences: bool,
) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        crate::archive_backup::set_restore_preferences(&backend.database_path, use_preferences)
    })
    .await
}

/// Preferences stored in the webview that a restore brought back, consumed once at startup.
#[tauri::command(rename_all = "snake_case")]
pub async fn take_restored_web_preferences(
    state: Shared<'_>,
) -> Result<Option<serde_json::Value>, AppError> {
    blocking(state.inner(), |backend| {
        Ok(crate::archive_backup::take_restored_web_preferences(
            &backend.database_path,
        ))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn archive_backup_status(
    state: Shared<'_>,
) -> Result<crate::archive_backup::BackupStatus, AppError> {
    blocking(state.inner(), |backend| {
        Ok(crate::archive_backup::status(&backend.database_path))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dismiss_restore_result(state: Shared<'_>) -> Result<(), AppError> {
    blocking(state.inner(), |backend| {
        crate::archive_backup::dismiss_result(&backend.database_path)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dismiss_upgrade_notice(state: Shared<'_>) -> Result<(), AppError> {
    blocking(state.inner(), |backend| {
        crate::archive_backup::dismiss_upgrade_notice(&backend.database_path)
    })
    .await
}

/// Delete a copy of the archive that was kept before an upgrade.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_upgrade_copy(state: Shared<'_>, name: String) -> Result<(), AppError> {
    blocking(state.inner(), move |backend| {
        crate::archive_backup::delete_upgrade_copy(&backend.database_path, &name)
    })
    .await
}

/// Restart OpenPly, e.g. to apply a staged restore. Never returns.
#[tauri::command(rename_all = "snake_case")]
pub async fn restart_app(app: tauri::AppHandle) {
    tracing::info!("restarting at the user's request");
    app.restart();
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

/// Registers the Ply Link native-messaging host for one browser (`firefox`, `chrome`, `edge`,
/// `brave` or `chromium`; Firefox when omitted). Only ever reached from an explicit user action.
/// `extension_id` is a second Chromium extension to allow (an OpenSkak build), validated before anything is written.
#[tauri::command(rename_all = "snake_case")]
pub async fn install_link_host(
    state: Shared<'_>,
    browser: Option<String>,
    extension_id: Option<String>,
) -> Result<LinkHostReport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.install_link_host(browser.as_deref(), extension_id.as_deref())
    })
    .await
}

/// Removes one browser's registration (Firefox when omitted); the others are untouched.
#[tauri::command(rename_all = "snake_case")]
pub async fn uninstall_link_host(
    state: Shared<'_>,
    browser: Option<String>,
) -> Result<LinkHostReport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.uninstall_link_host(browser.as_deref())
    })
    .await
}

/// The registration that exists on disk right now (settings shows it without installing first).
#[tauri::command(rename_all = "snake_case")]
pub async fn link_host_status(state: Shared<'_>) -> Result<LinkHostReport, AppError> {
    Ok(state.link_host_status())
}

/// Starts the registered host as the browser would and reports what it answered. Blocking: the host
/// may take seconds to open a large archive.
#[tauri::command(rename_all = "snake_case")]
pub async fn check_link_host(
    state: Shared<'_>,
    browser: String,
) -> Result<LinkCheckReport, AppError> {
    blocking(state.inner(), move |backend| {
        backend.check_link_host(&browser)
    })
    .await
}

/// The insights report (claims, focus list, trend series) for the archive owner's games. Runs on
/// the blocking pool: a report over thousands of games is seconds of CPU, not an async wait.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_insights(
    state: Shared<'_>,
    webview: tauri::Webview,
    filter: Option<InsightsFilter>,
    progress: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<InsightsReport, AppError> {
    let progress = progress.map(|id| id.channel_on(webview));
    blocking(state.inner(), move |backend| {
        backend.insights_with_progress(filter, |done, total| {
            if let Some(channel) = &progress {
                let _ = channel.send([done, total]);
            }
        })
    })
    .await
}

// ---- Opening explorer ---------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub async fn lookup_openings(
    state: Shared<'_>,
    fens: Vec<String>,
) -> Result<Vec<Option<openply_core::Opening>>, AppError> {
    blocking(state.inner(), move |backend| {
        Ok(backend.lookup_openings(&fens))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn wikibooks_opening_description(
    state: Shared<'_>,
    moves: Vec<String>,
    fen: String,
    game_id: Option<String>,
) -> Result<Option<crate::wikibooks::WikibooksExcerpt>, AppError> {
    state
        .wikibooks_opening_description(&moves, &fen, game_id.as_deref())
        .await
}

/// A stored translation of the excerpt on the board. Never contacts the model.
#[tauri::command(rename_all = "snake_case")]
pub async fn cached_opening_translation(
    state: Shared<'_>,
    request: crate::opening_translation::TranslationRequest,
) -> Result<Option<crate::opening_translation::OpeningTranslation>, AppError> {
    blocking(state.inner(), move |backend| {
        crate::opening_translation::cached(backend, &request)
    })
    .await
}

/// The Translate button. `id` names the request for [`cancel_opening_translation`].
#[tauri::command(rename_all = "snake_case")]
pub async fn translate_opening(
    state: Shared<'_>,
    id: u64,
    request: crate::opening_translation::TranslationRequest,
) -> Result<crate::opening_translation::OpeningTranslation, AppError> {
    crate::opening_translation::translate(state.inner(), &state.translation, id, &request).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_opening_translation(state: Shared<'_>, id: u64) {
    state.translation.cancel(id);
}

#[tauri::command(rename_all = "snake_case")]
pub async fn archive_opening_explorer(
    state: Shared<'_>,
    fen: String,
) -> Result<ArchiveExplorer, AppError> {
    blocking(state.inner(), move |backend| {
        backend.archive_opening_explorer(&fen)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn opening_explorer(
    state: Shared<'_>,
    database: ExplorerDatabase,
    fen: String,
    game_id: Option<String>,
) -> Result<RemoteExplorer, AppError> {
    state
        .opening_explorer(database, &fen, game_id.as_deref())
        .await
}

// ---- Practice (append-only command surface) ---------------------------------------------------
use openply_core::Color;
use openply_practice::conversion::ConversionChallenge;
use openply_practice::lessons::{Goal, Lesson};
use openply_practice::maia::HumanMovePrediction;
use openply_practice::repertoire::{MoveStat, Repertoire, ReviewSchedule};
use openply_practice::session::{MiniReview, PracticeGameInput};
use openply_practice::store::{LessonProgress, PracticeOverview, ReviewItem};
use openply_practice::strength::MoveChoice;
use openply_practice::tablebase::{MoveJudgement, TablebaseMove, TablebaseResponse};

use crate::practice::{EngineOpponent, EngineStrength, PracticeBackend, PracticeCoachFeedback};

type PracticeShared<'a> = State<'a, Arc<PracticeBackend>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_lessons() -> Result<Vec<Lesson>, AppError> {
    Ok(PracticeBackend::lessons().to_vec())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_overview(state: PracticeShared<'_>) -> Result<PracticeOverview, AppError> {
    blocking(state.inner(), move |practice| practice.overview()).await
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
    blocking(state.inner(), move |practice| practice.tablebase_enabled()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_set_tablebase(
    state: PracticeShared<'_>,
    enabled: bool,
) -> Result<bool, AppError> {
    blocking(state.inner(), move |practice| {
        practice.set_tablebase_enabled(enabled)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_record_lesson(
    state: PracticeShared<'_>,
    lesson_id: String,
    succeeded: bool,
    plies: u16,
) -> Result<LessonProgress, AppError> {
    blocking(state.inner(), move |practice| {
        practice.record_lesson(&lesson_id, succeeded, plies)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_mine_repertoire(
    state: PracticeShared<'_>,
    name: String,
    color: Color,
    max_plies: u16,
) -> Result<Repertoire, AppError> {
    blocking(state.inner(), move |practice| {
        practice.mine_repertoire(&name, color, max_plies)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_import_repertoire(
    state: PracticeShared<'_>,
    name: String,
    color: Color,
    pgn: String,
    max_plies: u16,
) -> Result<Repertoire, AppError> {
    blocking(state.inner(), move |practice| {
        practice.import_repertoire(&name, color, &pgn, max_plies)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_repertoires(state: PracticeShared<'_>) -> Result<Vec<Repertoire>, AppError> {
    blocking(state.inner(), move |practice| practice.repertoires()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_rename_repertoire(
    state: PracticeShared<'_>,
    repertoire_id: String,
    name: String,
) -> Result<Repertoire, AppError> {
    blocking(state.inner(), move |practice| {
        practice.rename_repertoire(&repertoire_id, &name)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_delete_repertoire(
    state: PracticeShared<'_>,
    repertoire_id: String,
) -> Result<bool, AppError> {
    blocking(state.inner(), move |practice| {
        practice.delete_repertoire(&repertoire_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_add_repertoire_reply(
    state: PracticeShared<'_>,
    repertoire_id: String,
    fen_before: String,
    played_uci: String,
    reply_uci: String,
    deviation_ply: u16,
) -> Result<(), AppError> {
    blocking(state.inner(), move |practice| {
        practice.add_repertoire_reply(
            &repertoire_id,
            &fen_before,
            &played_uci,
            &reply_uci,
            deviation_ply,
        )
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_opening_stats(
    state: PracticeShared<'_>,
    repertoire_id: String,
    fen: String,
) -> Result<Vec<MoveStat>, AppError> {
    blocking(state.inner(), move |practice| {
        practice.opening_stats(&repertoire_id, &fen)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_review_move(
    state: PracticeShared<'_>,
    repertoire_id: String,
    fen: String,
    uci: String,
    correct: bool,
) -> Result<ReviewSchedule, AppError> {
    blocking(state.inner(), move |practice| {
        practice.review_move(&repertoire_id, &fen, &uci, correct)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_due_reviews(
    state: PracticeShared<'_>,
    repertoire_id: String,
) -> Result<Vec<ReviewItem>, AppError> {
    blocking(state.inner(), move |practice| {
        practice.due_reviews(&repertoire_id)
    })
    .await
}

/// Practice opponent on the shared engine: `opponent` when the player set its strength, else by
/// `rating`.
#[tauri::command(rename_all = "snake_case")]
pub async fn practice_choose_move(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    fen: String,
    rating: Option<u16>,
    seed: u64,
    opponent: Option<EngineOpponent>,
) -> Result<MoveChoice, AppError> {
    match opponent {
        Some(opponent) => practice.choose_opponent_move(&state, &fen, opponent).await,
        None => {
            practice
                .choose_engine_move(&state, &fen, rating, seed)
                .await
        }
    }
}

/// The strength limits the engine offers for a practice opponent.
#[tauri::command(rename_all = "snake_case")]
pub async fn practice_engine_strength(state: Shared<'_>) -> Result<EngineStrength, AppError> {
    let ranges = state.strength_ranges().await?;
    Ok(EngineStrength {
        elo: ranges.elo,
        skill: ranges.skill,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_from_game(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    game_id: String,
    ply: u16,
) -> Result<PracticeGameInput, AppError> {
    let backend = Arc::clone(state.inner());
    blocking(practice.inner(), move |practice| {
        practice.position_from_game(&backend, &game_id, ply)
    })
    .await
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
pub async fn practice_predict_human_moves(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    fen: String,
    target_elo: u16,
) -> Result<HumanMovePrediction, AppError> {
    practice.predict_human_moves(&state, &fen, target_elo).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_coach_move(
    state: Shared<'_>,
    practice: PracticeShared<'_>,
    fen_before: String,
    uci: String,
    user_color: Color,
    before_eval: Option<PositionEval>,
    language: Option<CoachLanguage>,
) -> Result<PracticeCoachFeedback, AppError> {
    practice
        .evaluate_coach_move(
            &state,
            &fen_before,
            &uci,
            user_color,
            before_eval,
            language.unwrap_or_default(),
        )
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn practice_conversion_challenges(
    practice: PracticeShared<'_>,
    limit: Option<usize>,
) -> Result<Vec<ConversionChallenge>, AppError> {
    blocking(practice.inner(), move |practice| {
        practice.conversion_challenges(limit)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_counts(state: Shared<'_>) -> Result<DatabaseStatus, AppError> {
    blocking(state.inner(), move |backend| backend.puzzle_counts()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_puzzles(
    state: Shared<'_>,
    query: Option<PuzzleQuery>,
) -> Result<Vec<Puzzle>, AppError> {
    blocking(state.inner(), move |backend| backend.list_puzzles(query)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn woodpecker_sets(state: Shared<'_>) -> Result<Vec<WoodpeckerSet>, AppError> {
    blocking(state.inner(), Backend::woodpecker_sets).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_woodpecker(
    state: Shared<'_>,
    options: WoodpeckerOptions,
) -> Result<WoodpeckerSet, AppError> {
    blocking(state.inner(), move |backend| {
        backend.create_woodpecker(options)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_woodpecker(
    state: Shared<'_>,
    progress: WoodpeckerProgress,
) -> Result<WoodpeckerSet, AppError> {
    blocking(state.inner(), move |backend| {
        backend.save_woodpecker(progress)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn rename_woodpecker(
    state: Shared<'_>,
    id: i64,
    name: String,
) -> Result<WoodpeckerSet, AppError> {
    blocking(state.inner(), move |backend| {
        backend.rename_woodpecker(id, &name)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_woodpecker(state: Shared<'_>, id: i64) -> Result<bool, AppError> {
    blocking(state.inner(), move |backend| backend.delete_woodpecker(id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn blunder_shield(
    state: Shared<'_>,
    limit: usize,
    language: Option<CoachLanguage>,
) -> Result<Vec<ShieldDrill>, AppError> {
    blocking(state.inner(), move |backend| {
        backend.blunder_shield(limit, language.unwrap_or_default())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn daily_puzzle(state: Shared<'_>, date: String) -> Result<Option<Puzzle>, AppError> {
    blocking(state.inner(), move |backend| backend.daily_puzzle(date)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_puzzles(
    state: Shared<'_>,
    include_opponent: bool,
) -> Result<PuzzleGeneration, AppError> {
    blocking(state.inner(), move |backend| {
        backend.generate_puzzles(include_opponent)
    })
    .await
}

/// "Train this" on a blunder-cause claim in Insights.
#[tauri::command(rename_all = "snake_case")]
pub async fn cause_training_puzzles(
    state: Shared<'_>,
    cause: String,
    game_ids: Vec<String>,
) -> Result<CauseTraining, AppError> {
    blocking(state.inner(), move |backend| {
        backend.cause_training(&cause, &game_ids)
    })
    .await
}

/// "Add to training" from the review: one move becomes a puzzle.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_training_puzzle(
    state: Shared<'_>,
    id: String,
    ply: u16,
) -> Result<TrainingAdd, AppError> {
    blocking(state.inner(), move |backend| {
        backend.add_training_puzzle(&id, ply)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn record_puzzle_attempt(
    state: Shared<'_>,
    puzzle_id: String,
    solved: bool,
    mode: String,
    rated: bool,
) -> Result<AttemptOutcome, AppError> {
    blocking(state.inner(), move |backend| {
        backend.record_puzzle_attempt(puzzle_id, solved, mode, rated)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_stats(state: Shared<'_>) -> Result<PuzzleStats, AppError> {
    blocking(state.inner(), move |backend| backend.puzzle_stats()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_history(
    state: Shared<'_>,
    limit: Option<usize>,
    rated_only: Option<bool>,
) -> Result<Vec<AttemptRecord>, AppError> {
    blocking(state.inner(), move |backend| {
        backend.puzzle_history(limit, rated_only)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn puzzle_theme_rates(state: Shared<'_>) -> Result<Vec<ThemeSolveRate>, AppError> {
    blocking(state.inner(), move |backend| backend.puzzle_theme_rates()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_puzzle_database(state: Shared<'_>) -> Result<usize, AppError> {
    blocking(state.inner(), move |backend| {
        backend.remove_puzzle_database()
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn lichess_puzzle_info(state: Shared<'_>) -> Result<LichessPuzzleInfo, AppError> {
    Ok(state.lichess_puzzle_info())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn download_puzzle_database(state: Shared<'_>) -> Result<PuzzleImportReport, AppError> {
    // Always the built-in Lichess URL: the webview cannot choose what the shell downloads.
    state.inner().download_puzzle_database().await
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

/* ------------------------------------------------------------------- maia models */

type MaiaShared<'a> = State<'a, Arc<crate::maia_models::MaiaModels>>;

#[tauri::command(rename_all = "snake_case")]
pub async fn maia_models_status(
    maia: MaiaShared<'_>,
) -> Result<crate::maia_models::MaiaModelsStatus, AppError> {
    Ok(maia.status())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn download_maia_model(
    maia: MaiaShared<'_>,
    id: String,
) -> Result<crate::maia_models::MaiaModelsStatus, AppError> {
    maia.download(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_maia_download(maia: MaiaShared<'_>) -> Result<bool, AppError> {
    Ok(maia.cancel())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_maia_model(maia: MaiaShared<'_>, id: String) -> Result<u64, AppError> {
    maia.delete(&id)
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
    // Re-hashes the staged installer: off the async workers.
    let (installer_path, install_kind) =
        blocking(updater.inner(), |updater| updater.prepare_install_launch()).await?;
    let _ = state.cancel_all_analysis();
    if let Err(error) = crate::updater::spawn_installer_and_detach(
        &installer_path,
        install_kind,
        std::process::id(),
    ) {
        updater.launch_failed(&error);
        return Err(error);
    }
    tauri::async_runtime::spawn(async move {
        // Exiting at once could end the process before this command's reply reaches the webview.
        // The update helper waits for the process to end, so the delay cannot race it.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        app.exit(0);
    });
    Ok(())
}

/* ------------------------------------------------------------------- deep links */

/// The links that arrived before the webview subscribed to `deep-link` (the one that launched the
/// app, typically). Called once the subscription is in place; later links arrive as events.
#[tauri::command(rename_all = "snake_case")]
pub async fn take_pending_deep_links(
    inbox: State<'_, Arc<crate::deeplink::DeepLinkInbox>>,
) -> Result<Vec<crate::deeplink::DeepLink>, AppError> {
    Ok(inbox.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_sent_to_the_webview_never_carry_tokens() {
        let settings = Settings {
            update_github_token: Some("ghp_secret".into()),
            lichess_explorer_token: Some("lip_secret".into()),
            lichess_sync_token: Some("lip_sync_secret".into()),
            coach_ai_api_key: Some("sk_secret".into()),
            ..Settings::default()
        };
        let web = WebSettings::from(settings);
        let json = serde_json::to_value(&web).unwrap();
        let text = json.to_string();
        assert!(
            !text.contains("ghp_secret")
                && !text.contains("lip_secret")
                && !text.contains("lip_sync_secret")
                && !text.contains("sk_secret"),
            "{text}"
        );
        assert_eq!(json["has_coach_ai_api_key"], true);
        assert!(json["coach_ai_api_key"].is_null());
        assert_eq!(json["has_update_github_token"], true);
        assert_eq!(json["has_lichess_explorer_token"], true);
        assert_eq!(json["has_lichess_sync_token"], true);
        assert!(json["update_github_token"].is_null());
        assert!(json["lichess_sync_token"].is_null());
        // The flattened shape keeps every ordinary field at the top level.
        assert_eq!(
            json["theme"],
            serde_json::to_value(web.settings.theme).unwrap()
        );

        let none = serde_json::to_value(WebSettings::from(Settings::default())).unwrap();
        assert_eq!(none["has_update_github_token"], false);
        assert_eq!(none["has_lichess_explorer_token"], false);
        assert_eq!(none["has_lichess_sync_token"], false);
    }
}
