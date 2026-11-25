//! The `#[tauri::command]` layer: one wrapper per [`Backend`] method, `snake_case` argument names
//! so the TypeScript side passes exactly the field names the wire types use.
//!
//! No logic lives here. Every wrapper is `async` so it runs on Tauri's runtime instead of the main
//! thread, and the returned JSON is the `Backend` value's own serde shape.

use std::sync::Arc;

use openply_coach::{CoachNote, Span};
use openply_core::archive::GameQuery;
use openply_core::{Game, GameAnalysis, LinkedAccount, Platform, PositionEval};
use openply_insights::{InsightsFilter, InsightsReport};
use tauri::State;

use crate::bundle::ReviewBundle;
use crate::commands::{
    Backend, BatchReport, EngineReport, GameListItem, ImportOutcome, LinkHostReport, SyncOutcome,
};
use crate::error::AppError;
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

#[tauri::command(rename_all = "snake_case")]
pub async fn get_coach_notes(state: Shared<'_>, id: String) -> Result<Vec<CoachNote>, AppError> {
    state.get_coach_notes(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_summary_line(state: Shared<'_>, id: String) -> Result<Vec<Span>, AppError> {
    state.get_summary_line(&id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_bundle(state: Shared<'_>, id: String) -> Result<ReviewBundle, AppError> {
    state.get_bundle(&id)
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
pub async fn list_accounts(state: Shared<'_>) -> Result<Vec<LinkedAccount>, AppError> {
    state.list_accounts()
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

#[tauri::command(rename_all = "snake_case")]
pub async fn engine_status(state: Shared<'_>) -> Result<EngineReport, AppError> {
    Ok(state.engine_status())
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
