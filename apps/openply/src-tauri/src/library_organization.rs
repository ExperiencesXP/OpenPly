use std::collections::BTreeMap;
use std::sync::Arc;

use openply_core::GameId;
use openply_core::archive::Archive;
use serde_json::Value;
use tauri::State;

use crate::commands::Backend;
use crate::error::AppError;
use crate::ipc::blocking;

type Shared<'a> = State<'a, Arc<Backend>>;

/// Run `operation` against the archive on the blocking pool, like the commands in `ipc.rs`. A
/// bulk edit over a large selection, or waiting for the archive while the analysis worker holds
/// it, then never parks one of the async workers that other commands and events share.
async fn with_archive<T, F>(state: &Arc<Backend>, operation: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce(&Archive) -> openply_core::Result<T> + Send + 'static,
{
    blocking(state, move |backend| {
        let archive = backend.archive();
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        Ok(operation(&archive)?)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_library_tags(state: Shared<'_>) -> Result<Vec<String>, AppError> {
    with_archive(state.inner(), Archive::library_tags).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn edit_library_tag(
    state: Shared<'_>,
    ids: Vec<GameId>,
    tag: String,
    add: bool,
) -> Result<(), AppError> {
    with_archive(state.inner(), move |archive| {
        archive.edit_library_tag(&ids, &tag, add)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_library_favourites(
    state: Shared<'_>,
    ids: Vec<GameId>,
    favourite: bool,
) -> Result<(), AppError> {
    with_archive(state.inner(), move |archive| {
        archive.set_favourites(&ids, favourite)
    })
    .await
}

/// Delete games from the archive, stopping any analysis of them first. Answers how many were
/// deleted.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_library_games(state: Shared<'_>, ids: Vec<GameId>) -> Result<usize, AppError> {
    for id in &ids {
        state.cancel_analysis(id.as_str());
    }
    blocking(state.inner(), move |backend| {
        backend.delete_with_insights(&ids)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_library_collections(
    state: Shared<'_>,
) -> Result<BTreeMap<String, Value>, AppError> {
    with_archive(state.inner(), Archive::library_collections).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_library_collection(
    state: Shared<'_>,
    name: String,
    filters: Option<Value>,
) -> Result<(), AppError> {
    with_archive(state.inner(), move |archive| {
        archive.save_library_collection(&name, filters.as_ref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::*;

    /// While another thread holds the archive (as the analysis worker does), a library command
    /// waits on the blocking pool: the task that awaits it is free to run other work meanwhile.
    #[test]
    fn library_commands_wait_for_the_archive_off_the_async_worker() {
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(crate::commands::tests::test_backend(dir.path()));
        let archive = backend.archive();
        let (held, release) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _guard = archive.lock().unwrap();
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        release.recv().unwrap();

        let other_work_ran = AtomicBool::new(false);
        let (tags, ran_first) = tauri::async_runtime::block_on(async {
            tokio::join!(
                async {
                    let tags = with_archive(&backend, Archive::library_tags).await;
                    (tags, other_work_ran.load(Ordering::SeqCst))
                },
                async {
                    // Let the command be polled first, whichever order `join!` starts in.
                    tokio::task::yield_now().await;
                    other_work_ran.store(true, Ordering::SeqCst);
                },
            )
            .0
        });
        holder.join().unwrap();
        assert!(tags.unwrap().is_empty());
        assert!(
            ran_first,
            "the command held the task until the archive was free"
        );
    }
}
