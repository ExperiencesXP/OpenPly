//! Background resumable worker for the sidecar position index.
//!
//! Runs on its own thread in small steps so indexing a 100,000-game archive never blocks app
//! startup, UI interactions, the analysis queue or `openply.sqlite` writers. Each step indexes a
//! small batch and commits its cursor to `<archive>.positions-index`, so closing the app mid-build
//! resumes cleanly on the next launch.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use openply_core::CoreError;
use openply_core::position_index::{DEFAULT_BATCH_SIZE, IndexSearch, IndexStatus, PositionIndex};

/// Brief pause between background backfill batches so interactive searches acquire the lock
/// immediately and disk I/O stays gentle.
const BATCH_PAUSE: Duration = Duration::from_millis(15);

/// Wait before trying failed updates again, such as on a full disk.
const RETRY_PAUSE: Duration = Duration::from_secs(30);

struct State {
    stop: bool,
    wake: bool,
    pending_ids: BTreeSet<String>,
    archive_dirty: bool,
    last_status: Option<IndexStatus>,
}

/// Shared handle owned by [`crate::commands::Backend`].
pub struct PositionIndexer {
    archive_path: PathBuf,
    index: Arc<Mutex<Option<PositionIndex>>>,
    signal: Arc<(Mutex<State>, Condvar)>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl PositionIndexer {
    /// Start the background position-index worker for `archive_path`.
    ///
    /// Returns immediately without waiting for indexing to complete.
    pub fn start(archive_path: &Path) -> Arc<Self> {
        let index = Arc::new(Mutex::new(None));
        let signal = Arc::new((
            Mutex::new(State {
                stop: false,
                wake: true,
                pending_ids: BTreeSet::new(),
                archive_dirty: true,
                last_status: None,
            }),
            Condvar::new(),
        ));

        let worker_path = archive_path.to_path_buf();
        let worker_index = Arc::clone(&index);
        let worker_signal = Arc::clone(&signal);
        let handle = std::thread::Builder::new()
            .name("position-index".to_string())
            .spawn(move || run_worker(&worker_path, &worker_index, &worker_signal))
            .map_err(|error| tracing::warn!(%error, "could not start the position index worker"))
            .ok();

        Arc::new(Self {
            archive_path: archive_path.to_path_buf(),
            index,
            signal,
            worker: Mutex::new(handle),
        })
    }

    /// Queue specific edited, inserted or deleted game IDs for immediate index sync.
    pub fn notify_changed(&self, ids: impl IntoIterator<Item = String>) {
        let (lock, cvar) = &*self.signal;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = false;
        for id in ids {
            if !id.is_empty() {
                st.pending_ids.insert(id);
                added = true;
            }
        }
        if added {
            st.wake = true;
            cvar.notify_one();
        }
    }

    /// Wake the background worker after bulk archive imports or syncs.
    pub fn notify_archive_changed(&self) {
        let (lock, cvar) = &*self.signal;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.archive_dirty = true;
        st.wake = true;
        cvar.notify_one();
    }

    /// Search the position index for `fen`, applying any pending in-app mutations first so recent
    /// edits or deletions are immediately reflected.
    pub fn search(
        &self,
        fen: &str,
        current_game_id: Option<&str>,
        limit: usize,
    ) -> Result<IndexSearch, CoreError> {
        let pending = self.take_pending_ids();
        let mut guard = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let idx = match ensure_open(&self.archive_path, &mut guard) {
            Ok(idx) => idx,
            Err(error) => {
                self.restore_pending_ids(pending);
                return Err(error);
            }
        };
        if !pending.is_empty()
            && let Err(error) = idx.sync_game_ids(&pending)
        {
            self.restore_pending_ids(pending);
            return Err(error);
        }
        let result = idx.search(fen, current_game_id, limit)?;
        if !result.status.complete {
            self.notify_archive_changed();
        }
        Ok(result)
    }

    /// Latest known indexing status without blocking on a full scan.
    pub fn status(&self) -> Result<IndexStatus, CoreError> {
        let mut guard = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let idx = ensure_open(&self.archive_path, &mut guard)?;
        idx.status()
    }

    /// Signal the background worker to stop and wait for it to finish its current step cleanly.
    pub fn shutdown(&self) {
        {
            let (lock, cvar) = &*self.signal;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
        // Close the SQLite handles so the sidecar WAL checkpoints and Windows temp dirs clean up.
        let mut guard = self.index.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    fn take_pending_ids(&self) -> Vec<String> {
        let (lock, _) = &*self.signal;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut st.pending_ids).into_iter().collect()
    }

    fn restore_pending_ids(&self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let (lock, cvar) = &*self.signal;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            st.pending_ids.insert(id);
        }
        st.wake = true;
        cvar.notify_one();
    }
}

impl Drop for PositionIndexer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn ensure_open<'a>(
    archive_path: &Path,
    slot: &'a mut Option<PositionIndex>,
) -> Result<&'a mut PositionIndex, CoreError> {
    if slot.is_none() {
        *slot = Some(PositionIndex::open(archive_path)?);
    }
    Ok(slot.as_mut().expect("just opened"))
}

fn run_worker(
    archive_path: &Path,
    index: &Mutex<Option<PositionIndex>>,
    signal: &(Mutex<State>, Condvar),
) {
    let (lock, cvar) = signal;
    loop {
        let pending = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !st.stop && !st.wake && st.pending_ids.is_empty() && !st.archive_dirty {
                st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.stop {
                return;
            }
            st.wake = false;
            let pending: Vec<String> = std::mem::take(&mut st.pending_ids).into_iter().collect();
            st.archive_dirty = false;
            pending
        };

        let mut more_work = false;
        let mut failed = false;
        {
            let mut guard = index.lock().unwrap_or_else(|e| e.into_inner());
            match ensure_open(archive_path, &mut guard) {
                Ok(idx) => {
                    if !pending.is_empty()
                        && let Err(error) = idx.sync_game_ids(&pending)
                    {
                        tracing::warn!(%error, "position index sync of changed games failed");
                        failed = true;
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        for id in pending {
                            st.pending_ids.insert(id);
                        }
                    }
                    if !failed {
                        match idx.step(DEFAULT_BATCH_SIZE) {
                            Ok(status) => {
                                more_work = !status.complete;
                                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                                st.last_status = Some(status);
                            }
                            Err(error) => {
                                tracing::warn!(%error, "position index background step failed");
                            }
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "could not open position index sidecar");
                    failed = true;
                    if !pending.is_empty() {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        for id in pending {
                            st.pending_ids.insert(id);
                        }
                    }
                }
            }
        }

        if failed {
            // The ids stay queued, so without a pause this loop would spin until the cause is gone.
            let st = lock.lock().unwrap_or_else(|e| e.into_inner());
            let (mut st, _) = cvar
                .wait_timeout_while(st, RETRY_PAUSE, |st| !st.stop)
                .unwrap_or_else(|e| e.into_inner());
            st.archive_dirty = true;
        } else if more_work {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            if st.stop {
                return;
            }
            let (next_st, _) = cvar
                .wait_timeout(st, BATCH_PAUSE)
                .unwrap_or_else(|e| e.into_inner());
            st = next_st;
            if st.stop {
                return;
            }
            st.archive_dirty = true;
            st.wake = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_failing_index_pauses_between_attempts_and_still_stops_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        drop(openply_core::archive::Archive::open(&archive).unwrap());
        // A folder in place of the index file, so it can be neither opened nor recreated.
        let blocked = openply_core::position_index::sidecar_path(&archive);
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(blocked.join("keep"), b"x").unwrap();

        let indexer = PositionIndexer::start(&archive);
        indexer.notify_changed(["chesscom:1".to_string()]);
        // The worker takes the ids, fails and puts them back. While it pauses they stay queued.
        std::thread::sleep(Duration::from_millis(300));
        for _ in 0..50 {
            assert_eq!(indexer.signal.0.lock().unwrap().pending_ids.len(), 1);
            std::thread::sleep(Duration::from_millis(2));
        }
        let started = Instant::now();
        indexer.shutdown();
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
