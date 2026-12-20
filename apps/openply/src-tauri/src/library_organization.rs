use std::collections::BTreeMap;
use std::sync::Arc;

use openply_core::GameId;
use openply_core::archive::Archive;
use serde_json::Value;
use tauri::State;

use crate::commands::Backend;
use crate::error::AppError;

type Shared<'a> = State<'a, Arc<Backend>>;

fn with_archive<T>(
    state: &Backend,
    operation: impl FnOnce(&Archive) -> openply_core::Result<T>,
) -> Result<T, AppError> {
    let archive = state.archive();
    let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
    Ok(operation(&archive)?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_library_tags(state: Shared<'_>) -> Result<Vec<String>, AppError> {
    with_archive(&state, Archive::library_tags)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn edit_library_tag(
    state: Shared<'_>,
    ids: Vec<GameId>,
    tag: String,
    add: bool,
) -> Result<(), AppError> {
    with_archive(&state, |archive| archive.edit_library_tag(&ids, &tag, add))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_library_favourites(
    state: Shared<'_>,
    ids: Vec<GameId>,
    favourite: bool,
) -> Result<(), AppError> {
    with_archive(&state, |archive| archive.set_favourites(&ids, favourite))
}

/// Delete games from the archive, stopping any analysis of them first. Answers how many were
/// deleted.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_library_games(state: Shared<'_>, ids: Vec<GameId>) -> Result<usize, AppError> {
    for id in &ids {
        state.cancel_analysis(id.as_str());
    }
    with_archive(&state, |archive| archive.delete_games(&ids))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_library_collections(
    state: Shared<'_>,
) -> Result<BTreeMap<String, Value>, AppError> {
    with_archive(&state, Archive::library_collections)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_library_collection(
    state: Shared<'_>,
    name: String,
    filters: Option<Value>,
) -> Result<(), AppError> {
    with_archive(&state, |archive| {
        archive.save_library_collection(&name, filters.as_ref())
    })
}
