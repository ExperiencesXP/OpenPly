//! Cooperative pause gate with per-game let-through for prioritised analysis while paused.

use std::collections::BTreeSet;
use std::sync::Arc;

use tokio::sync::watch;

/// Whether the queue is held, and which games run all the same.
#[derive(Debug, Clone, Default)]
pub(super) struct Hold {
    paused: bool,
    let_through: BTreeSet<String>,
    /// The app is closing: no game starts any more.
    pub(super) closing: bool,
}

/// The queue's pause switch. While it is on, the worker starts no new game and the engine searches
/// no new position; a search already running finishes. A game the user prioritises during the pause
/// is let through, and the pause goes on for all the others.
#[derive(Debug, Clone)]
pub struct PauseGate(pub(super) Arc<watch::Sender<Hold>>);

impl Default for PauseGate {
    fn default() -> PauseGate {
        PauseGate(Arc::new(watch::channel(Hold::default()).0))
    }
}

impl PauseGate {
    /// Returns whether this changed anything.
    pub fn set(&self, paused: bool) -> bool {
        self.0.send_if_modified(|hold| {
            if hold.paused == paused {
                return false;
            }
            hold.paused = paused;
            hold.let_through.clear();
            true
        })
    }

    pub(super) fn close(&self) {
        self.0.send_modify(|hold| hold.closing = true);
    }

    pub(super) fn is_closing(&self) -> bool {
        self.0.borrow().closing
    }

    pub fn is_paused(&self) -> bool {
        self.0.borrow().paused
    }

    /// Run this game although the queue is paused. `false` when the queue is not paused.
    pub(super) fn let_through(&self, id: &str) -> bool {
        self.0.send_if_modified(|hold| {
            if hold.paused {
                hold.let_through.insert(id.to_string());
            }
            hold.paused
        })
    }

    /// The game is over: if it is queued again it waits like the others.
    pub(super) fn forget(&self, id: &str) {
        self.0.send_if_modified(|hold| hold.let_through.remove(id));
    }

    /// Whether the game was prioritised during the current pause.
    pub fn lets_through(&self, id: &str) -> bool {
        self.0.borrow().let_through.contains(id)
    }

    /// Whether the pause applies to this game.
    pub fn holds(&self, id: &str) -> bool {
        let hold = self.0.borrow();
        hold.paused && !hold.let_through.contains(id)
    }

    /// Resolves as soon as the game may run (at once when it already may).
    pub async fn wait_open_for(&self, id: &str) {
        let mut changes = self.0.subscribe();
        while self.holds(id) {
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[cfg(unix)]
    use super::super::AnalysisProgress;
    use super::super::tests::{FakeRunner, FixedSettings, Sink, harness, wait_for};
    #[cfg(unix)]
    use super::super::tests::{harness_with_pool, long_game};
    use super::super::{AnalysisPhase, AnalysisQueue, Worker, lock};
    use super::*;
    use crate::engine::EngineState;
    use crate::settings::AnalysisDepth::{Fast, Maximum};
    use crate::settings::Settings;
    use openply_core::archive::Archive;

    #[tokio::test]
    async fn the_worker_ends_when_the_queue_is_dropped_while_paused() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let (runner, log) = FakeRunner::new(None);
        let worker = Worker {
            archive: Arc::new(Mutex::new(archive)),
            runner: Box::new(runner),
            events: sink,
            settings: Arc::new(FixedSettings(Settings::default())),
            state,
            engine: Arc::new(EngineState::new()),
        };
        queue.request("held", Fast);
        queue.set_paused(true);
        drop(queue);
        tokio::time::timeout(Duration::from_secs(5), worker.run(jobs))
            .await
            .expect("the worker ends");
        assert_eq!(log.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_paused_queue_starts_nothing_until_it_is_resumed() {
        let harness = harness(Settings::default(), None);
        harness.queue.set_paused(true);
        assert!(harness.queue.snapshot().paused);
        harness.queue.request(&harness.id(), Fast);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(
            harness.log.calls.load(Ordering::SeqCst),
            0,
            "held while paused"
        );
        let snapshot = harness.queue.snapshot();
        assert_eq!(snapshot.queued_count, 1);
        assert!(snapshot.active.is_none());

        harness.queue.set_paused(false);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        assert!(!harness.queue.snapshot().paused);
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_prioritised_game_runs_while_the_queue_stays_paused() {
        let harness = harness(Settings::default(), None);
        harness.add_game("chesscom:b1");
        harness.queue.set_paused(true);
        let first = harness.id();
        harness.queue.request(&first, Fast);
        harness.queue.request("chesscom:b1", Fast);

        assert!(
            harness.queue.prioritise("chesscom:b1"),
            "moved to the front"
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            harness.log.calls.load(Ordering::SeqCst),
            0,
            "still held there"
        );

        assert!(harness.queue.run_next("chesscom:b1"));
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(lock(&harness.log.games).clone(), vec!["chesscom:b1"]);
        let snapshot = harness.queue.snapshot();
        assert!(snapshot.paused && snapshot.active.is_none());
        assert!(snapshot.let_through.is_empty());
        assert_eq!(snapshot.queued[0].id, first);

        // Asked for again, it waits like any other game.
        harness.queue.request("chesscom:b1", Maximum);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 1);
        harness.queue.set_paused(false);
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_pause_holds_every_game_again() {
        let gate = PauseGate::default();
        assert!(gate.set(true));
        assert!(gate.let_through("a"));
        assert!(!gate.set(true), "already paused: the choice stands");
        assert!(!gate.holds("a") && gate.holds("b"));
        gate.set(false);
        assert!(!gate.holds("b"));
        assert!(!gate.let_through("b"), "nothing to be let through");
        gate.set(true);
        assert!(gate.holds("a") && gate.holds("b"));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_held_halfway_does_not_block_the_prioritised_one() {
        for workers in [1, 2, 4] {
            let mut harness = harness_with_pool(workers);
            harness.add_game("chesscom:b1");
            harness.game = long_game();
            lock(&harness.archive).upsert_game(&harness.game).unwrap();
            let first = harness.id();
            // Alone, the first game borrows every engine of the pool.
            harness.queue.request(&first, Maximum);
            wait_for(AnalysisPhase::Running, &harness.sink).await;
            harness.queue.set_paused(true);
            harness.queue.request("chesscom:b1", Fast);
            assert!(harness.queue.run_next("chesscom:b1"));
            for _ in 0..600 {
                if lock(&harness.state).target_of("chesscom:b1").is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let snapshot = harness.queue.snapshot();
            assert!(snapshot.paused, "{workers} workers");
            assert_eq!(snapshot.queued_count, 0, "{workers} workers: it ran");
            assert_eq!(
                snapshot
                    .active_games
                    .iter()
                    .map(|entry| &entry.id)
                    .collect::<Vec<_>>(),
                [&first],
                "{workers} workers: the first game is still held"
            );

            // The held game can be let through as well.
            assert!(harness.queue.run_next(&first));
            assert!(!harness.queue.run_next(&first), "only once");
            harness.idle().await;
            assert!(harness.queue.snapshot().paused);
            let failed = |event: &AnalysisProgress| {
                matches!(
                    event.status,
                    AnalysisPhase::Failed | AnalysisPhase::Cancelled
                )
            };
            assert!(!harness.sink.events().iter().any(failed));
        }
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pausing_after_the_running_games_starts_no_other() {
        let harness = harness_with_pool(1);
        harness.add_game("chesscom:b1");
        let first = harness.id();
        harness.queue.request(&first, Fast);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        harness.queue.request("chesscom:b1", Fast);
        harness.queue.pause_after_running();
        assert_eq!(harness.queue.snapshot().let_through, [first.as_str()]);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let snapshot = harness.queue.snapshot();
        assert!(snapshot.paused && snapshot.active.is_none());
        assert_eq!(snapshot.queued[0].id, "chesscom:b1");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_cancelled_while_the_queue_is_paused_is_dropped_on_resume() {
        let harness = harness(Settings::default(), None);
        harness.queue.set_paused(true);
        harness.queue.request(&harness.id(), Fast);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(harness.queue.cancel(&harness.id()));
        harness.queue.set_paused(false);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
        harness.idle().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_worker_hands_its_pause_switch_to_the_engine() {
        let harness = harness(Settings::default(), None);
        // `run` attaches the gate when it starts; give the spawned task a moment.
        tokio::time::sleep(Duration::from_millis(30)).await;
        harness.queue.set_paused(true);
        assert!(harness.engine.is_paused());
        harness.queue.set_paused(false);
        assert!(!harness.engine.is_paused());
    }
}
