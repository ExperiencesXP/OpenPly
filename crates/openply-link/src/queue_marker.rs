//! The analysis-queue marker: how the Link host learns which games the desktop app is analysing.
//!
//! The app and the host are separate processes that share one archive (SQLite, WAL). The app's
//! analysis queue lives in the app's memory, so on every queue change the app writes a small
//! snapshot of game ids into the archive's settings table under [`SETTING_ANALYSIS_QUEUE`]; the
//! host reads it to answer `game.status` with `queued`.
//!
//! The marker is advisory. A crashed app cannot clear it, so a marker older than
//! [`MARKER_MAX_AGE_MS`] is ignored; the app also writes an empty marker when it starts. Every
//! queue change (a game started, finished, added or cancelled) refreshes `updatedAt`, so a busy
//! queue never looks stale.

use serde::{Deserialize, Serialize};

/// Archive setting key the app writes and the host reads.
pub const SETTING_ANALYSIS_QUEUE: &str = "link.analysis_queue";
/// A marker not refreshed for this long is treated as absent (the app probably exited).
pub const MARKER_MAX_AGE_MS: i64 = 2 * 60 * 60 * 1000;

/// Archive ids (primary game ids) the app is analysing or about to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueMarker {
    /// Unix milliseconds of the queue change this snapshot describes.
    pub updated_at: i64,
    /// Games being analysed right now.
    #[serde(default)]
    pub active: Vec<String>,
    /// Games waiting, in run order (the app caps this list; see its `QueueSnapshot`).
    #[serde(default)]
    pub queued: Vec<String>,
}

impl QueueMarker {
    /// Reads the marker from the setting's JSON; `None` when absent, unreadable or stale.
    pub fn from_setting(value: Option<serde_json::Value>, now_ms: i64) -> Option<QueueMarker> {
        let marker: QueueMarker = serde_json::from_value(value?).ok()?;
        marker.is_fresh(now_ms).then_some(marker)
    }

    pub fn is_fresh(&self, now_ms: i64) -> bool {
        now_ms.saturating_sub(self.updated_at) <= MARKER_MAX_AGE_MS
    }

    /// `Some(true)` while the game runs, `Some(false)` while it waits, `None` when not queued.
    pub fn position(&self, game_id: &str) -> Option<bool> {
        if self.active.iter().any(|id| id == game_id) {
            Some(true)
        } else if self.queued.iter().any(|id| id == game_id) {
            Some(false)
        } else {
            None
        }
    }

    pub fn to_setting(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_fresh_marker_tells_running_from_waiting() {
        let value = json!({"updatedAt": 1_000, "active": ["a"], "queued": ["b", "c"]});
        let marker = QueueMarker::from_setting(Some(value), 2_000).unwrap();
        assert_eq!(marker.position("a"), Some(true));
        assert_eq!(marker.position("c"), Some(false));
        assert_eq!(marker.position("z"), None);
    }

    #[test]
    fn a_stale_or_unreadable_marker_is_ignored() {
        let value = json!({"updatedAt": 0, "active": ["a"], "queued": []});
        assert!(QueueMarker::from_setting(Some(value), MARKER_MAX_AGE_MS + 1).is_none());
        assert!(QueueMarker::from_setting(Some(json!("nonsense")), 0).is_none());
        assert!(QueueMarker::from_setting(None, 0).is_none());
    }

    #[test]
    fn round_trips_through_the_setting_json() {
        let marker = QueueMarker {
            updated_at: 5,
            active: vec!["x".into()],
            queued: vec!["y".into()],
        };
        assert_eq!(
            QueueMarker::from_setting(Some(marker.to_setting()), 5),
            Some(marker)
        );
    }
}
