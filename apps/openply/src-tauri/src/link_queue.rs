//! Publishes the analysis queue to the Link host.
//!
//! The browser extension shows "analysis queued" next to a game. Only this process knows its
//! queue, and the Link host is a separate process, so every queue change is written into the
//! shared archive as an [`openply_link::queue_marker::QueueMarker`]. The write happens on a
//! dedicated thread: the queue calls [`EventSink::queue_changed`] from wherever it is, possibly
//! while something else holds the archive lock, and it must never wait on that lock. Bursts are
//! coalesced: only the newest snapshot is written.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use openply_core::archive::Archive;
use openply_link::queue_marker::{QueueMarker, SETTING_ANALYSIS_QUEUE};

use crate::commands::SyncProgress;
use crate::queue::{AnalysisProgress, EventSink, QueueSnapshot, ResumeState, SETTING_QUEUE_RESUME};

/// The marker a snapshot becomes.
pub fn marker_for(snapshot: &QueueSnapshot, now_ms: i64) -> QueueMarker {
    let mut active: Vec<String> = snapshot
        .active_games
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    if let Some(entry) = &snapshot.active
        && !active.contains(&entry.id)
    {
        active.insert(0, entry.id.clone());
    }
    QueueMarker {
        updated_at: now_ms,
        active,
        queued: snapshot
            .queued
            .iter()
            .map(|entry| entry.id.clone())
            .collect(),
    }
}

/// What the writer thread stores.
enum Write {
    Marker(QueueMarker),
    Resume(ResumeState),
    /// Answered once everything sent before it is stored.
    Flush(tokio::sync::oneshot::Sender<()>),
}

/// Forwards every event to `inner` and mirrors queue changes into the archive: the marker the
/// Link host reads, and the outstanding work the next start re-queues.
pub struct QueuePublisher {
    inner: Arc<dyn EventSink>,
    sender: Mutex<Sender<Write>>,
}

impl QueuePublisher {
    /// Starts the writer thread and clears any marker a previous run left behind.
    pub fn start(inner: Arc<dyn EventSink>, archive: Arc<Mutex<Archive>>) -> QueuePublisher {
        let (sender, receiver) = channel();
        let _ = sender.send(Write::Marker(QueueMarker {
            updated_at: crate::now_ms(),
            ..QueueMarker::default()
        }));
        std::thread::Builder::new()
            .name("link-queue-marker".to_string())
            .spawn(move || write_markers(&receiver, &archive))
            .map_err(|error| tracing::warn!(%error, "could not start the queue marker writer"))
            .ok();
        QueuePublisher {
            inner,
            sender: Mutex::new(sender),
        }
    }

    /// Resolves once everything published so far is in the archive.
    pub fn flush(&self) -> impl Future<Output = ()> + Send + 'static {
        let (done, stored) = tokio::sync::oneshot::channel();
        if let Ok(sender) = self.sender.lock() {
            let _ = sender.send(Write::Flush(done));
        }
        async move {
            let _ = stored.await;
        }
    }
}

fn write_markers(receiver: &Receiver<Write>, archive: &Mutex<Archive>) {
    while let Ok(first) = receiver.recv() {
        // Keep only the newest of each kind of whatever piled up while the last write ran.
        let mut marker = None;
        let mut resume = None;
        let mut flushed = Vec::new();
        for write in std::iter::once(first).chain(std::iter::from_fn(|| receiver.try_recv().ok())) {
            match write {
                Write::Marker(newer) => marker = Some(newer),
                Write::Resume(newer) => resume = Some(newer),
                Write::Flush(done) => flushed.push(done),
            }
        }
        let guard = archive.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(marker) = marker
            && let Err(error) = guard.set_setting(SETTING_ANALYSIS_QUEUE, &marker.to_setting())
        {
            tracing::warn!(%error, "could not publish the analysis queue to the Link host");
        }
        if let Some(resume) = resume {
            let saved = serde_json::to_value(&resume)
                .map_err(|error| error.to_string())
                .and_then(|value| {
                    guard
                        .set_setting(SETTING_QUEUE_RESUME, &value)
                        .map_err(|error| error.to_string())
                });
            if let Err(error) = saved {
                tracing::warn!(%error, "could not save the analysis queue for the next start");
            }
        }
        drop(guard);
        for done in flushed {
            let _ = done.send(());
        }
    }
}

/// The outstanding work a previous run saved, if any and readable.
pub fn saved_resume_state(archive: &Archive) -> ResumeState {
    archive
        .get_setting(SETTING_QUEUE_RESUME)
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

impl EventSink for QueuePublisher {
    fn analysis_progress(&self, progress: &AnalysisProgress) {
        self.inner.analysis_progress(progress);
    }

    fn queue_changed(&self, snapshot: &QueueSnapshot) {
        if let Ok(sender) = self.sender.lock() {
            let _ = sender.send(Write::Marker(marker_for(snapshot, crate::now_ms())));
        }
        self.inner.queue_changed(snapshot);
    }

    fn queue_resume(&self, state: &ResumeState) {
        if let Ok(sender) = self.sender.lock() {
            let _ = sender.send(Write::Resume(state.clone()));
        }
        self.inner.queue_resume(state);
    }

    fn sync_progress(&self, progress: &SyncProgress) {
        self.inner.sync_progress(progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::QueueEntry;
    use crate::settings::AnalysisDepth;
    use std::time::{Duration, Instant};

    fn entry(id: &str) -> QueueEntry {
        QueueEntry {
            id: id.to_string(),
            target: AnalysisDepth::Deep,
            positions: 0,
            first_rung: 0,
        }
    }

    struct Silent;
    impl EventSink for Silent {
        fn analysis_progress(&self, _progress: &AnalysisProgress) {}
    }

    fn snapshot(active: &[&str], queued: &[&str]) -> QueueSnapshot {
        QueueSnapshot {
            paused: false,
            active: active.first().map(|id| entry(id)),
            active_games: active.iter().map(|id| entry(id)).collect(),
            queued: queued.iter().map(|id| entry(id)).collect(),
            queued_count: queued.len(),
            let_through: Vec::new(),
            ms_per_position: [None; 3],
            workers: 1,
        }
    }

    #[test]
    fn a_snapshot_becomes_running_and_waiting_ids() {
        let marker = marker_for(&snapshot(&["a", "b"], &["c"]), 7);
        assert_eq!(marker.active, ["a", "b"]);
        assert_eq!(marker.queued, ["c"]);
        assert_eq!(marker.updated_at, 7);
    }

    fn read_marker(archive: &Mutex<Archive>) -> Option<QueueMarker> {
        let value = archive
            .lock()
            .unwrap()
            .get_setting(SETTING_ANALYSIS_QUEUE)
            .unwrap();
        value.and_then(|value| serde_json::from_value(value).ok())
    }

    fn wait_for(archive: &Mutex<Archive>, done: impl Fn(&QueueMarker) -> bool) -> QueueMarker {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(marker) = read_marker(archive)
                && done(&marker)
            {
                return marker;
            }
            assert!(Instant::now() < deadline, "the marker was never written");
            std::thread::yield_now();
        }
    }

    #[test]
    fn queue_changes_reach_the_archive_and_start_clears_old_ones() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("a.sqlite")).unwrap(),
        ));
        archive
            .lock()
            .unwrap()
            .set_setting(
                SETTING_ANALYSIS_QUEUE,
                &serde_json::json!({"updatedAt": 1, "active": ["left-over"], "queued": []}),
            )
            .unwrap();

        let publisher = QueuePublisher::start(Arc::new(Silent), Arc::clone(&archive));
        wait_for(&archive, |marker| marker.active.is_empty());

        publisher.queue_changed(&snapshot(&["chesscom:1"], &["chesscom:2"]));
        let marker = wait_for(&archive, |marker| !marker.active.is_empty());
        assert_eq!(marker.active, ["chesscom:1"]);
        assert_eq!(marker.queued, ["chesscom:2"]);
    }

    #[test]
    fn the_outstanding_queue_is_saved_and_read_back() {
        use crate::queue::ResumeJob;
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("a.sqlite")).unwrap(),
        ));
        assert_eq!(
            saved_resume_state(&archive.lock().unwrap()),
            ResumeState::default()
        );
        let publisher = QueuePublisher::start(Arc::new(Silent), Arc::clone(&archive));
        let state = ResumeState {
            paused: true,
            jobs: vec![ResumeJob {
                id: "chesscom:1".to_string(),
                target: AnalysisDepth::Maximum,
                progressive: false,
            }],
        };
        publisher.queue_resume(&state);
        let deadline = Instant::now() + Duration::from_secs(5);
        while saved_resume_state(&archive.lock().unwrap()) != state {
            assert!(Instant::now() < deadline, "the queue was never saved");
            std::thread::yield_now();
        }
    }
}
