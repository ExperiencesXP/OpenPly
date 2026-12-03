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
use crate::queue::{AnalysisProgress, EventSink, QueueSnapshot};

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

/// Forwards every event to `inner` and mirrors queue changes into the archive.
pub struct QueuePublisher {
    inner: Arc<dyn EventSink>,
    sender: Mutex<Sender<QueueMarker>>,
}

impl QueuePublisher {
    /// Starts the writer thread and clears any marker a previous run left behind.
    pub fn start(inner: Arc<dyn EventSink>, archive: Arc<Mutex<Archive>>) -> QueuePublisher {
        let (sender, receiver) = channel();
        let _ = sender.send(QueueMarker {
            updated_at: crate::now_ms(),
            ..QueueMarker::default()
        });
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
}

fn write_markers(receiver: &Receiver<QueueMarker>, archive: &Mutex<Archive>) {
    while let Ok(mut marker) = receiver.recv() {
        // Keep only the newest of whatever piled up while the last write ran.
        while let Ok(newer) = receiver.try_recv() {
            marker = newer;
        }
        let guard = archive.lock().unwrap_or_else(|error| error.into_inner());
        if let Err(error) = guard.set_setting(SETTING_ANALYSIS_QUEUE, &marker.to_setting()) {
            tracing::warn!(%error, "could not publish the analysis queue to the Link host");
        }
    }
}

impl EventSink for QueuePublisher {
    fn analysis_progress(&self, progress: &AnalysisProgress) {
        self.inner.analysis_progress(progress);
    }

    fn queue_changed(&self, snapshot: &QueueSnapshot) {
        if let Ok(sender) = self.sender.lock() {
            let _ = sender.send(marker_for(snapshot, crate::now_ms()));
        }
        self.inner.queue_changed(snapshot);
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
}
