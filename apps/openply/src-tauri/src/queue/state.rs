//! Queue bookkeeping ([`QueueState`]), command handle ([`AnalysisQueue`]) and buffered
//! job channel ([`Jobs`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use openply_core::{Game, GameId, PositionEval};
use tokio::sync::{mpsc, watch};

use super::pause::PauseGate;
use super::{
    AnalysisPhase, AnalysisProgress, BatchItem, BatchOutcome, EventSink, GameFingerprint,
    QueueEntry, QueueSnapshot, RequestOutcome, ResumeJob, ResumeState, SNAPSHOT_LIST_CAP, Size,
    count_evaluated, game_fingerprint, lock,
};
use crate::settings::AnalysisDepth;

pub(super) struct Job {
    pub(super) id: GameId,
    pub(super) cancel: watch::Receiver<bool>,
}

/// The receiving end of the queue, owned by the worker task. Buffering lets the worker honour a
/// changed pending order instead of being stuck with the channel's original arrival order.
pub struct Jobs {
    /// For the worker to queue a game again.
    pub(super) sender: mpsc::WeakUnboundedSender<Job>,
    receiver: mpsc::UnboundedReceiver<Job>,
    buffered: Vec<Job>,
}

impl Jobs {
    pub(super) async fn next(&mut self, state: &Arc<Mutex<QueueState>>) -> Option<Job> {
        if self.buffered.is_empty() {
            self.buffered.push(self.receiver.recv().await?);
        }
        while let Ok(job) = self.receiver.try_recv() {
            self.buffered.push(job);
        }
        let preferred = lock(state)
            .pending
            .first()
            .map(|id| id.as_str().to_string());
        let index = preferred
            .and_then(|id| self.buffered.iter().position(|job| job.id.as_str() == id))
            .unwrap_or(0);
        Some(self.buffered.remove(index))
    }

    pub(super) fn put_back(&mut self, job: Job) {
        self.buffered.insert(0, job);
    }

    /// The job of one particular game, when it has arrived.
    pub(super) fn take(&mut self, id: &str) -> Option<Job> {
        while let Ok(job) = self.receiver.try_recv() {
            self.buffered.push(job);
        }
        let index = self.buffered.iter().position(|job| job.id.as_str() == id)?;
        Some(self.buffered.remove(index))
    }

    /// Wait for one more job without starting it. `false` once no more can come.
    pub(super) async fn receive(&mut self) -> bool {
        match self.receiver.recv().await {
            Some(job) => {
                self.buffered.push(job);
                true
            }
            None => false,
        }
    }
}

/// Weight of a new measurement in the per-position time average.
const PACE_WEIGHT: f64 = 0.3;

/// The running average with one more sample folded in.
fn blend(previous: Option<f64>, sample_ms: f64) -> f64 {
    match previous {
        Some(previous) => previous + (sample_ms - previous) * PACE_WEIGHT,
        None => sample_ms,
    }
}

#[derive(Debug, Clone)]
struct LiveGameEvals {
    fingerprint: GameFingerprint,
    positions: Vec<Option<PositionEval>>,
}

/// Queue bookkeeping, shared by the queue handle and the worker.
#[derive(Debug, Default)]
pub struct QueueState {
    pending: Vec<GameId>,
    active: Vec<String>,
    /// Target and size of every game that is queued or running.
    entries: BTreeMap<String, QueueEntry>,
    /// Whether each queued/running game runs progressive passes (`true` for single interactive
    /// requests and prioritised games; `false` for background batch jobs, which jump directly to
    /// their target pass to avoid redundant shallower searches, grading, and writes).
    progressive: BTreeMap<String, bool>,
    /// Original stored `first_rung` before batch direct-target adjustment, restored if prioritised.
    base_rung: BTreeMap<String, usize>,
    cancels: BTreeMap<String, watch::Sender<bool>>,
    statuses: BTreeMap<String, AnalysisPhase>,
    pub(super) pause: PauseGate,
    rung_ms: [Option<f64>; 3],
    workers: usize,
    live_evals: BTreeMap<String, LiveGameEvals>,
    pub(super) focus_senders: BTreeMap<String, watch::Sender<Option<usize>>>,
    pub(super) pending_focus: BTreeMap<String, usize>,
    /// Games requested again while their cancelled run was still winding down. They are queued
    /// when that run has let go of its slot.
    pub(super) again: BTreeMap<String, Again>,
    /// What was left to do when the app began to close, less what still finished since.
    left_open: Option<ResumeState>,
    pub(super) local_cache: Arc<crate::local_cache::LocalEvalCache>,
    /// Monotonic counter bumped on every queue activity or pause change so background tasks
    /// (such as continuous deepening) can yield or resume immediately.
    activity: watch::Sender<u64>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Again {
    pub(super) target: AnalysisDepth,
    pub(super) size: Size,
    pub(super) progressive: bool,
}

impl QueueState {
    pub fn status(&self, id: &str) -> Option<AnalysisPhase> {
        self.statuses.get(id).copied()
    }

    /// Drop the result of a finished job after its analysis was invalidated.
    pub(crate) fn forget_status(&mut self, id: &str) {
        debug_assert!(self.target_of(id).is_none() && !self.is_active(id));
        self.statuses.remove(id);
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn active(&self) -> Option<&str> {
        self.active.first().map(String::as_str)
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.active.iter().any(|active| active == id)
    }

    pub fn paused(&self) -> bool {
        self.pause.is_paused()
    }

    /// True when no game is running, none is queued, and the queue is not paused.
    pub fn is_idle_unpaused(&self) -> bool {
        self.active.is_empty() && self.pending.is_empty() && !self.pause.is_paused()
    }

    pub fn subscribe_activity(&self) -> watch::Receiver<u64> {
        self.activity.subscribe()
    }

    pub(super) fn bump_activity(&self) {
        self.activity.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The target a queued or running game was requested with.
    pub fn target_of(&self, id: &str) -> Option<AnalysisDepth> {
        self.entries.get(id).map(|entry| entry.target)
    }

    /// The next waiting game to run although the queue is paused, while fewer than `limit` do.
    pub(super) fn next_let_through(&self, limit: usize) -> Option<String> {
        let running = self
            .active
            .iter()
            .filter(|id| self.pause.lets_through(id))
            .count();
        if running >= limit {
            return None;
        }
        self.pending
            .iter()
            .map(GameId::as_str)
            .find(|id| self.pause.lets_through(id))
            .map(str::to_string)
    }

    pub(super) fn any_let_through(&self) -> bool {
        self.active
            .iter()
            .map(String::as_str)
            .chain(self.pending.iter().map(GameId::as_str))
            .any(|id| self.pause.lets_through(id))
    }

    /// Whether another game competes for the engines with the one just started: any other game,
    /// or only the ones let through while the queue is paused.
    pub(super) fn has_company(&self, id: &str) -> bool {
        let paused = self.paused();
        self.active
            .iter()
            .map(String::as_str)
            .chain(self.pending.iter().map(GameId::as_str))
            .any(|other| other != id && (!paused || self.pause.lets_through(other)))
    }

    pub(super) fn is_progressive(&self, id: &str) -> bool {
        self.progressive.get(id).copied().unwrap_or(true)
    }

    pub(super) fn set_workers(&mut self, workers: usize) {
        self.workers = workers.max(1);
    }

    /// Everything still to do, uncapped: running games first, then the waiting ones in order. A
    /// game already told to stop is left out, unless it was requested again.
    pub fn resume_state(&self) -> ResumeState {
        if let Some(left_open) = &self.left_open {
            return left_open.clone();
        }
        let again = self.again.iter().map(|(id, again)| ResumeJob {
            id: id.clone(),
            target: again.target,
            progressive: again.progressive,
        });
        let jobs = self
            .active
            .iter()
            .map(String::as_str)
            .chain(self.pending.iter().map(GameId::as_str))
            .filter(|id| self.status(id) != Some(AnalysisPhase::Cancelled))
            .filter_map(|id| {
                self.entries.get(id).map(|entry| ResumeJob {
                    id: id.to_string(),
                    target: entry.target,
                    progressive: self.is_progressive(id),
                })
            })
            .chain(again)
            .collect();
        ResumeState {
            paused: self.paused(),
            jobs,
        }
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        let entry = |id: &str| self.entries.get(id).cloned();
        let active_games: Vec<QueueEntry> = self
            .active
            .iter()
            .filter_map(|id| entry(id.as_str()))
            .collect();
        QueueSnapshot {
            paused: self.paused(),
            active: active_games.first().cloned(),
            active_games,
            queued: self
                .pending
                .iter()
                .take(SNAPSHOT_LIST_CAP)
                .filter_map(|id| entry(id.as_str()))
                .collect(),
            queued_count: self.pending.len(),
            let_through: self
                .active
                .iter()
                .map(String::as_str)
                .chain(self.pending.iter().map(GameId::as_str))
                .filter(|id| self.pause.lets_through(id))
                .map(str::to_string)
                .collect(),
            ms_per_position: self
                .rung_ms
                .map(|ms| ms.map(|ms| ms.round().max(1.0) as u32)),
            workers: self.workers.max(1),
        }
    }

    pub(super) fn set_status(&mut self, id: &str, status: AnalysisPhase) {
        self.statuses.insert(id.to_string(), status);
    }

    pub(super) fn begin(&mut self, id: &str) {
        self.pending.retain(|pending| pending.as_str() != id);
        if !self.is_active(id) {
            self.active.push(id.to_string());
        }
        self.set_status(id, AnalysisPhase::Running);
        self.bump_activity();
    }

    pub(super) fn finish(&mut self, id: &str, status: AnalysisPhase) {
        self.active.retain(|active| active != id);
        self.cancels.remove(id);
        self.entries.remove(id);
        self.progressive.remove(id);
        self.base_rung.remove(id);
        self.focus_senders.remove(id);
        self.pending_focus.remove(id);
        self.live_evals.remove(id);
        self.pause.forget(id);
        self.set_status(id, status);
        if status != AnalysisPhase::Cancelled
            && let Some(left_open) = &mut self.left_open
        {
            left_open.jobs.retain(|job| job.id != id);
        }
        self.bump_activity();
    }

    /// Stop the given games, whether they run or wait, and return the event to send for each one
    /// stopped. Games that are not in the queue, or were already told to stop, are skipped.
    fn cancel_games<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Vec<AnalysisProgress> {
        let mut events = Vec::new();
        for id in ids {
            let active = self.is_active(id);
            let queued = !active && self.entries.contains_key(id);
            let requested_again = self.again.remove(id);
            if !queued && !active && requested_again.is_none() {
                continue;
            }
            if active
                && self.status(id) == Some(AnalysisPhase::Cancelled)
                && requested_again.is_none()
            {
                // Already told to stop; the worker is still winding the search down.
                continue;
            }
            let target = requested_again
                .map(|again| again.target)
                .or_else(|| self.target_of(id));
            if let Some(cancel) = self.cancels.remove(id) {
                let _ = cancel.send(true);
            }
            self.focus_senders.remove(id);
            self.pending_focus.remove(id);
            self.live_evals.remove(id);
            if active {
                // The worker notices the watch channel and reports the final status itself.
                self.set_status(id, AnalysisPhase::Cancelled);
            } else {
                self.finish(id, AnalysisPhase::Cancelled);
            }
            let mut event = AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Cancelled);
            if let Some(target) = target {
                event = event.targeted(target);
            }
            events.push(event);
        }
        // `finish` dropped the entries of the stopped games: one pass takes them all out.
        if !events.is_empty() {
            let entries = &self.entries;
            self.pending.retain(|id| entries.contains_key(id.as_str()));
            self.bump_activity();
        }
        events
    }

    pub(crate) fn clear_live_evals(&mut self, id: &str) {
        self.live_evals.remove(id);
    }

    pub(super) fn set_live_evals(
        &mut self,
        id: &str,
        fingerprint: GameFingerprint,
        positions: Vec<Option<PositionEval>>,
    ) -> usize {
        let count = count_evaluated(&positions);
        self.live_evals.insert(
            id.to_string(),
            LiveGameEvals {
                fingerprint,
                positions,
            },
        );
        count
    }

    pub(super) fn update_live_eval(
        &mut self,
        id: &str,
        fingerprint: &GameFingerprint,
        index: usize,
        eval: PositionEval,
    ) -> Option<usize> {
        if eval.lines.is_empty() {
            return None;
        }
        let live = self.live_evals.get_mut(id)?;
        if &live.fingerprint != fingerprint || index >= live.positions.len() {
            return None;
        }
        let replace = live.positions[index]
            .as_ref()
            .is_none_or(|existing| eval.depth >= existing.depth);
        if replace {
            live.positions[index] = Some(eval);
        }
        Some(count_evaluated(&live.positions))
    }

    pub(crate) fn live_evals_for(&self, game: &Game) -> Option<Vec<Option<PositionEval>>> {
        let fingerprint = game_fingerprint(game);
        let live = std::iter::once(game.id.as_str())
            .chain(game.alternate_ids.iter().map(String::as_str))
            .find_map(|id| self.live_evals.get(id))?;
        (live.fingerprint == fingerprint).then(|| live.positions.clone())
    }

    /// Tell a running job's engine to stop without marking the game cancelled.
    pub(super) fn stop(&self, id: &str) {
        if let Some(cancel) = self.cancels.get(id) {
            let _ = cancel.send(true);
        }
    }

    /// A fresh cancel channel for a job that starts over. `None` when the user cancelled it.
    pub(super) fn restart(&mut self, id: &str) -> Option<watch::Receiver<bool>> {
        if self.status(id) == Some(AnalysisPhase::Cancelled) || self.pause.is_closing() {
            return None;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.cancels.insert(id.to_string(), cancel_tx);
        self.set_status(id, AnalysisPhase::Running);
        Some(cancel_rx)
    }

    /// See [`AnalysisQueue::close`].
    pub(super) fn close(&mut self) {
        if self.pause.is_closing() {
            return;
        }
        self.left_open = Some(self.resume_state());
        self.pause.close();
        for id in &self.active {
            self.stop(id);
        }
        self.bump_activity();
    }

    pub(super) fn set_plan(&mut self, id: &str, positions: usize, first_rung: usize) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.positions = positions;
            entry.first_rung = first_rung;
        }
    }

    pub(super) fn record_rung(&mut self, rung: usize, sample_ms: f64) {
        if let Some(slot) = self.rung_ms.get_mut(rung) {
            *slot = Some(blend(*slot, sample_ms));
        }
    }
}

/// The handle the commands use.
pub struct AnalysisQueue {
    pub(super) jobs: mpsc::UnboundedSender<Job>,
    pub(super) state: Arc<Mutex<QueueState>>,
    pub(super) events: Arc<dyn EventSink>,
}

impl AnalysisQueue {
    /// Create the queue and the channel its worker drains.
    pub fn new(events: Arc<dyn EventSink>) -> (AnalysisQueue, Jobs, Arc<Mutex<QueueState>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let sender = tx.downgrade();
        let state = Arc::new(Mutex::new(QueueState::default()));
        (
            AnalysisQueue {
                jobs: tx,
                state: state.clone(),
                events,
            },
            Jobs {
                sender,
                receiver: rx,
                buffered: Vec::new(),
            },
            state,
        )
    }

    pub fn state(&self) -> Arc<Mutex<QueueState>> {
        self.state.clone()
    }

    pub(crate) fn local_cache(&self) -> Arc<crate::local_cache::LocalEvalCache> {
        lock(&self.state).local_cache.clone()
    }

    pub(crate) fn live_evals_for(&self, game: &Game) -> Option<Vec<Option<PositionEval>>> {
        lock(&self.state).live_evals_for(game)
    }

    #[cfg(test)]
    pub(crate) fn set_live_evals_for_test(
        &self,
        game: &Game,
        positions: Vec<Option<PositionEval>>,
    ) {
        lock(&self.state).set_live_evals(game.id.as_str(), game_fingerprint(game), positions);
    }

    #[cfg(test)]
    pub(crate) fn pending_focus_for_test(&self, id: &str) -> Option<usize> {
        lock(&self.state).pending_focus.get(id).copied()
    }

    /// Update live Pass-0 `focus_ply` for an active or queued job. Returns `true` when an
    /// active job's focus watch channel accepted a new target.
    pub fn set_focus(&self, id: &str, focus_ply: Option<usize>) -> bool {
        let Some(ply) = focus_ply else {
            return false;
        };
        let mut state = lock(&self.state);
        if state.target_of(id).is_some() || state.is_active(id) {
            state.pending_focus.insert(id.to_string(), ply);
        }
        if let Some(tx) = state.focus_senders.get(id) {
            let changed = *tx.borrow() != Some(ply);
            let _ = tx.send(Some(ply));
            return changed;
        }
        false
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        lock(&self.state).snapshot()
    }

    fn notify(&self) {
        let (snapshot, resume) = {
            let state = lock(&self.state);
            (state.snapshot(), state.resume_state())
        };
        self.events.queue_changed(&snapshot);
        self.events.queue_resume(&resume);
    }

    /// Re-queue what a previous run left outstanding ([`ResumeState`]), in its order, and restore
    /// its paused state. Games already in the queue are not queued twice. Returns how many games
    /// were queued.
    pub fn restore(&self, saved: &ResumeState) -> usize {
        let mut to_dispatch: Vec<Job> = Vec::with_capacity(saved.jobs.len());
        {
            let mut state = lock(&self.state);
            if saved.paused {
                state.pause.set(true);
            }
            for job in &saved.jobs {
                if let EnqueueResult::Queued(cancel_rx) = enqueue_locked(
                    &mut state,
                    &job.id,
                    job.target,
                    Size::default(),
                    job.progressive,
                ) {
                    to_dispatch.push(Job {
                        id: GameId(job.id.clone()),
                        cancel: cancel_rx,
                    });
                }
            }
        }
        let queued = to_dispatch.len();
        for job in &to_dispatch {
            if let Some(target) = lock(&self.state).target_of(job.id.as_str()) {
                self.events.analysis_progress(
                    &AnalysisProgress::new(job.id.as_str(), 0, 0, 0, AnalysisPhase::Queued)
                        .targeted(target),
                );
            }
        }
        self.notify();
        for job in to_dispatch {
            let _ = self.jobs.send(job);
        }
        queued
    }

    /// Queue a game to `target` depth. A game that is queued or running is not queued twice; a
    /// game that is still waiting is raised to a deeper target when asked for one.
    pub fn request(&self, id: &str, target: AnalysisDepth) -> RequestOutcome {
        self.request_sized(id, target, Size::default())
    }

    /// [`AnalysisQueue::request`] with what the caller knows about the game's size.
    pub fn request_sized(&self, id: &str, target: AnalysisDepth, size: Size) -> RequestOutcome {
        let outcome = self.enqueue(id, target, size, true);
        self.notify();
        outcome
    }

    /// Queue many games in one go (one queue event, however many games). Batch jobs jump directly
    /// to `target` depth (skipping intermediate preview passes) and can run concurrently across
    /// the engine pool; prioritising a waiting game restores progressive passes for immediate UI
    /// feedback.
    pub fn request_batch(&self, items: &[BatchItem], target: AnalysisDepth) -> BatchOutcome {
        let mut outcome = BatchOutcome::default();
        let mut to_dispatch: Vec<Job> = Vec::with_capacity(items.len());
        let mut queued_events: Vec<AnalysisProgress> = Vec::with_capacity(items.len());

        {
            let mut state = lock(&self.state);
            for item in items {
                match enqueue_locked(&mut state, &item.id, target, item.size, false) {
                    EnqueueResult::Queued(cancel_rx) => {
                        outcome.queued += 1;
                        queued_events.push(
                            AnalysisProgress::new(&item.id, 0, 0, 0, AnalysisPhase::Queued)
                                .targeted(target),
                        );
                        to_dispatch.push(Job {
                            id: GameId(item.id.clone()),
                            cancel: cancel_rx,
                        });
                    }
                    EnqueueResult::AfterCancel => {
                        outcome.queued += 1;
                        queued_events.push(
                            AnalysisProgress::new(&item.id, 0, 0, 0, AnalysisPhase::Queued)
                                .targeted(target),
                        );
                    }
                    EnqueueResult::AlreadyQueued => outcome.already_queued += 1,
                    EnqueueResult::AlreadyRunning => outcome.already_running += 1,
                }
            }
        }

        for event in &queued_events {
            self.events.analysis_progress(event);
        }
        // Announce the full batch snapshot before releasing jobs to workers so both the UI and
        // worker concurrency selection see the complete batch immediately.
        self.notify();
        for job in to_dispatch {
            let _ = self.jobs.send(job);
        }
        outcome
    }

    fn enqueue(
        &self,
        id: &str,
        target: AnalysisDepth,
        size: Size,
        progressive: bool,
    ) -> RequestOutcome {
        let result = {
            let mut state = lock(&self.state);
            enqueue_locked(&mut state, id, target, size, progressive)
        };
        match result {
            EnqueueResult::Queued(cancel_rx) => {
                self.events.analysis_progress(
                    &AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Queued).targeted(target),
                );
                let _ = self.jobs.send(Job {
                    id: GameId(id.to_string()),
                    cancel: cancel_rx,
                });
                RequestOutcome::Queued
            }
            EnqueueResult::AfterCancel => {
                self.events.analysis_progress(
                    &AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Queued).targeted(target),
                );
                RequestOutcome::Queued
            }
            EnqueueResult::AlreadyQueued => RequestOutcome::AlreadyQueued,
            EnqueueResult::AlreadyRunning => RequestOutcome::AlreadyRunning,
        }
    }

    /// Move a waiting game to the front of the pending queue. Running games are never cancelled or
    /// paused; the prioritised game is simply the next one a worker selects (and uses progressive
    /// passes so an opened review shows a fast pass immediately).
    pub fn prioritise(&self, id: &str) -> bool {
        let waiting = {
            let mut state = lock(&self.state);
            let Some(index) = state
                .pending
                .iter()
                .position(|pending| pending.as_str() == id)
            else {
                return false;
            };
            if index > 0 {
                let job = state.pending.remove(index);
                state.pending.insert(0, job);
            }
            state.progressive.insert(id.to_string(), true);
            if let Some(base) = state.base_rung.get(id).copied()
                && let Some(entry) = state.entries.get_mut(id)
            {
                entry.first_rung = base;
            }
            true
        };
        if waiting {
            self.notify();
        }
        waiting
    }

    /// [`AnalysisQueue::prioritise`] as the user's explicit wish: while the queue is paused the
    /// game runs now, whether it was waiting or held halfway, and the rest stays paused. `false`
    /// when there was nothing to change.
    pub fn run_next(&self, id: &str) -> bool {
        let released = {
            let state = lock(&self.state);
            state.target_of(id).is_some()
                && state.status(id) != Some(AnalysisPhase::Cancelled)
                && !state.pause.lets_through(id)
                && state.pause.let_through(id)
        };
        // Announces the change itself when the game was still waiting.
        let moved = self.prioritise(id);
        if released && !moved {
            self.notify();
        }
        released || moved
    }

    /// Stop a queued or running game. `false` when it was not in the queue at all.
    pub fn cancel(&self, id: &str) -> bool {
        let events = lock(&self.state).cancel_games([id]);
        self.report_cancelled(&events) > 0
    }

    /// Stop every running game and drop every queued one. Returns how many games were stopped.
    pub fn cancel_all(&self) -> usize {
        let events = {
            let mut state = lock(&self.state);
            let ids: Vec<String> = state
                .active
                .iter()
                .cloned()
                .chain(state.pending.iter().map(|id| id.as_str().to_string()))
                .collect();
            state.cancel_games(ids.iter().map(String::as_str))
        };
        self.report_cancelled(&events)
    }

    /// [`AnalysisQueue::cancel`] for many games: one queue event, however many games. Returns how
    /// many were stopped.
    pub fn cancel_batch(&self, ids: &[GameId]) -> usize {
        let events = lock(&self.state).cancel_games(ids.iter().map(GameId::as_str));
        self.report_cancelled(&events)
    }

    /// Announce the games [`QueueState::cancel_games`] stopped, then the queue without them.
    fn report_cancelled(&self, events: &[AnalysisProgress]) -> usize {
        for event in events {
            self.events.analysis_progress(event);
        }
        if !events.is_empty() {
            self.notify();
        }
        events.len()
    }

    /// Hold the queue (`true`) or let it run again (`false`). Pausing never loses work: games in
    /// progress resume where they stopped.
    pub fn set_paused(&self, paused: bool) {
        let state = lock(&self.state);
        state.pause.set(paused);
        state.bump_activity();
        drop(state);
        self.notify();
    }

    /// Pause once the games already running are done.
    pub fn pause_after_running(&self) {
        {
            let state = lock(&self.state);
            if state.pause.set(true) {
                for id in &state.active {
                    state.pause.let_through(id);
                }
            }
            state.bump_activity();
        }
        self.notify();
    }

    /// The app is closing: start no other game and stop the running ones. Their finished passes
    /// are stored, and all of them stay in the state the next start resumes from.
    pub fn close(&self) {
        lock(&self.state).close();
        self.notify();
    }
}

pub(super) enum EnqueueResult {
    Queued(watch::Receiver<bool>),
    /// Queued as soon as the game's cancelled run has ended (see [`QueueState::again`]).
    AfterCancel,
    AlreadyQueued,
    AlreadyRunning,
}

pub(super) fn enqueue_locked(
    state: &mut QueueState,
    id: &str,
    target: AnalysisDepth,
    size: Size,
    progressive: bool,
) -> EnqueueResult {
    if state.is_active(id) {
        if state.status(id) != Some(AnalysisPhase::Cancelled) {
            return EnqueueResult::AlreadyRunning;
        }
        if let Some(again) = state.again.get_mut(id) {
            again.target = again.target.max(target);
            again.progressive |= progressive;
            return EnqueueResult::AlreadyQueued;
        }
        let again = Again {
            target,
            size,
            progressive,
        };
        state.again.insert(id.to_string(), again);
        return EnqueueResult::AfterCancel;
    }
    // Not running, so an entry means waiting. A scan of `pending` would make a batch quadratic.
    if state.entries.contains_key(id) {
        let was_progressive = state.is_progressive(id);
        let upgraded_progressive = progressive && !was_progressive;
        let base = state.base_rung.get(id).copied().unwrap_or(0);
        if let Some(entry) = state.entries.get_mut(id) {
            entry.target = entry.target.max(target);
            if upgraded_progressive {
                entry.first_rung = base;
            } else if !was_progressive {
                entry.first_rung = entry.first_rung.max(entry.target.rungs().saturating_sub(1));
            }
        }
        if upgraded_progressive {
            state.progressive.insert(id.to_string(), true);
        }
        return EnqueueResult::AlreadyQueued;
    }
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let effective_first_rung = if progressive {
        size.first_rung
    } else {
        size.first_rung.max(target.rungs().saturating_sub(1))
    };
    state.pending.push(GameId(id.to_string()));
    state.entries.insert(
        id.to_string(),
        QueueEntry {
            id: id.to_string(),
            target,
            positions: size.positions,
            first_rung: effective_first_rung,
        },
    );
    state.progressive.insert(id.to_string(), progressive);
    state.base_rung.insert(id.to_string(), size.first_rung);
    state.cancels.insert(id.to_string(), cancel_tx);
    state.set_status(id, AnalysisPhase::Queued);
    state.bump_activity();
    EnqueueResult::Queued(cancel_rx)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::super::tests::{
        Sink, depths_of, harness, items, pass_events, resume_job, wait_for, wait_for_n,
    };
    use super::*;
    use crate::settings::AnalysisDepth::{Deep, Fast, Maximum};
    use crate::settings::Settings;
    use openply_engine::process::SearchLimit;

    #[test]
    fn every_queue_change_saves_the_outstanding_work_without_cancelled_games() {
        let sink = Arc::new(Sink::default());
        let (queue, _jobs, _state) = AnalysisQueue::new(sink.clone());
        queue.request("single", AnalysisDepth::Fast);
        queue.request_batch(
            &[
                BatchItem {
                    id: "batch-1".to_string(),
                    size: Size::default(),
                },
                BatchItem {
                    id: "batch-2".to_string(),
                    size: Size::default(),
                },
            ],
            AnalysisDepth::Maximum,
        );
        queue.cancel("batch-1");
        queue.set_paused(true);

        let saved = lock(&sink.resumes).last().cloned().expect("saved");
        assert_eq!(
            saved,
            ResumeState {
                paused: true,
                jobs: vec![
                    resume_job("single", AnalysisDepth::Fast, true),
                    resume_job("batch-2", AnalysisDepth::Maximum, false),
                ],
            }
        );
        assert_eq!(lock(&sink.resumes).len(), lock(&sink.snapshots).len());
    }

    #[test]
    fn restore_requeues_saved_work_in_order_once() {
        let sink = Arc::new(Sink::default());
        let (queue, _jobs, state) = AnalysisQueue::new(sink.clone());
        let saved = ResumeState {
            paused: true,
            jobs: vec![
                resume_job("a", AnalysisDepth::Deep, true),
                resume_job("b", AnalysisDepth::Maximum, false),
            ],
        };
        assert_eq!(queue.restore(&saved), 2);
        assert_eq!(
            queue.restore(&saved),
            0,
            "already queued games are not queued twice"
        );

        let snapshot = queue.snapshot();
        assert!(snapshot.paused);
        let queued: Vec<(String, AnalysisDepth)> = snapshot
            .queued
            .iter()
            .map(|entry| (entry.id.clone(), entry.target))
            .collect();
        assert_eq!(
            queued,
            [
                ("a".to_string(), AnalysisDepth::Deep),
                ("b".to_string(), AnalysisDepth::Maximum)
            ]
        );
        assert_eq!(lock(&state).resume_state(), saved);
        assert!(
            sink.events()
                .iter()
                .any(|event| event.game_id == "b" && event.status == AnalysisPhase::Queued)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_request_for_the_same_game_is_not_queued_twice() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(1)));
        let id = harness.id();
        assert_eq!(harness.queue.request(&id, Maximum), RequestOutcome::Queued);
        let second = harness.queue.request(&id, Maximum);
        assert!(
            matches!(
                second,
                RequestOutcome::AlreadyQueued | RequestOutcome::AlreadyRunning
            ),
            "{second:?}"
        );
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_still_waiting_is_raised_to_a_deeper_target() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        harness.queue.set_paused(true);
        assert_eq!(harness.queue.request(&id, Fast), RequestOutcome::Queued);
        assert_eq!(
            harness.queue.request(&id, Maximum),
            RequestOutcome::AlreadyQueued
        );
        assert_eq!(
            harness.queue.request(&id, Deep),
            RequestOutcome::AlreadyQueued
        );
        assert_eq!(
            lock(&harness.state).target_of(&id),
            Some(Maximum),
            "a shallower repeat never lowers the target"
        );
        harness.queue.set_paused(false);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        let events = harness.sink.events();
        assert_eq!(depths_of(&pass_events(&events)), vec![12, 18, 24]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_requested_again_while_it_is_being_cancelled_runs_again() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(200)));
        let id = harness.id();
        harness.queue.request(&id, Fast);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert!(harness.queue.cancel(&id));
        assert_eq!(harness.queue.request(&id, Fast), RequestOutcome::Queued);
        assert_eq!(
            harness.queue.request(&id, Deep),
            RequestOutcome::AlreadyQueued
        );
        assert_eq!(
            lock(&harness.state).resume_state().jobs,
            [resume_job(&id, Deep, true)],
            "it is not lost when the app closes now"
        );
        for _ in 0..1000 {
            if lock(&harness.state).status(&id) == Some(AnalysisPhase::Complete) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 2);
        assert_eq!(depths_of(&pass_events(&harness.sink.events())), [12, 18]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_cancel_takes_the_repeated_request_back() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(100)));
        let id = harness.id();
        harness.queue.request(&id, Fast);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert!(harness.queue.cancel(&id));
        harness.queue.request(&id, Fast);
        assert!(harness.queue.cancel(&id));
        assert!(!harness.queue.cancel(&id), "nothing left to cancel");
        harness.idle().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 1);
        assert_eq!(lock(&harness.state).pending(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_a_queued_game_drops_it_before_the_engine_sees_it() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(2)));
        let first = harness.id();
        harness.queue.request(&first, Maximum);
        // A second, unknown game would fail if it ever ran.
        let second = "chesscom:second".to_string();
        assert_eq!(
            harness.queue.request(&second, Maximum),
            RequestOutcome::Queued
        );
        assert!(harness.queue.cancel(&second));
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        let events = harness.sink.events();
        assert!(
            !events
                .iter()
                .any(|event| event.game_id == second && event.status == AnalysisPhase::Failed),
            "the dropped job never reached the worker"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_something_that_was_never_queued_is_false() {
        let harness = harness(Settings::default(), None);
        assert!(!harness.queue.cancel("chesscom:nope"));
        assert!(harness.sink.events().is_empty());
        assert_eq!(lock(&harness.state).pending(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_queues_every_game_once_and_runs_them_one_at_a_time_in_order() {
        let harness = harness(Settings::default(), None);
        for id in ["chesscom:b1", "chesscom:b2"] {
            harness.add_game(id);
        }
        let first = harness.id();
        let ids = [first.as_str(), "chesscom:b1", "chesscom:b2", "chesscom:b1"];
        let outcome = harness.queue.request_batch(&items(&ids), Deep);
        assert_eq!(
            outcome,
            BatchOutcome {
                queued: 3,
                already_queued: 1,
                already_running: 0
            }
        );
        wait_for_n(AnalysisPhase::Complete, 3, &harness.sink).await;
        harness.idle().await;
        assert_eq!(
            lock(&harness.log.games).clone(),
            vec![first, "chesscom:b1".to_string(), "chesscom:b2".to_string()]
        );
        // One queue event for the whole batch request, not one per game.
        let snapshots = harness.sink.snapshots();
        assert_eq!(snapshots[0].queued_count, 3, "{snapshots:?}");
        assert_eq!(snapshots[0].queued.len(), 3);
        let last = snapshots.last().unwrap();
        assert_eq!((last.queued_count, last.active.is_none()), (0, true));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancel_all_stops_the_running_game_and_clears_the_queue() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(3)));
        for id in ["chesscom:b1", "chesscom:b2"] {
            harness.add_game(id);
        }
        let first = harness.id();
        harness
            .queue
            .request_batch(&items(&[&first, "chesscom:b1", "chesscom:b2"]), Maximum);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert_eq!(harness.queue.cancel_all(), 3);
        assert_eq!(harness.queue.cancel_all(), 0, "nothing left to cancel");
        harness.idle().await;

        let snapshot = harness.queue.snapshot();
        assert_eq!(snapshot.queued_count, 0);
        assert!(snapshot.active.is_none());
        let events = harness.sink.events();
        let cancelled = events
            .iter()
            .filter(|event| event.status == AnalysisPhase::Cancelled)
            .count();
        assert!(cancelled >= 3, "{events:?}");
        assert_eq!(
            harness.log.calls.load(Ordering::SeqCst),
            1,
            "the queued games never reached the engine"
        );
    }

    /// One batch leaves the same queue and sends the same events, in the same order, as cancelling
    /// the games one by one: only the queue events in between are gone.
    #[test]
    fn cancelling_a_batch_matches_cancelling_one_by_one() {
        let run = |batch: bool| {
            let sink = Arc::new(Sink::default());
            let (queue, _jobs, state) = AnalysisQueue::new(sink.clone());
            queue.request_batch(&items(&["a", "b", "c", "d", "e", "f"]), Deep);
            // "a" runs, "b" was cancelled while running and asked for again.
            lock(&state).begin("a");
            lock(&state).begin("b");
            queue.cancel("b");
            queue.request("b", Maximum);
            let snapshots = lock(&sink.snapshots).len();
            let ids = ["d", "a", "unknown", "b", "d", "e", "a"].map(|id| GameId(id.to_string()));
            let stopped = if batch {
                let stopped = queue.cancel_batch(&ids);
                assert_eq!(lock(&sink.snapshots).len(), snapshots + 1);
                assert_eq!(queue.cancel_batch(&ids), 0, "nothing left to stop");
                assert_eq!(lock(&sink.snapshots).len(), snapshots + 1);
                stopped
            } else {
                ids.iter().filter(|id| queue.cancel(id.as_str())).count()
            };
            assert_eq!(stopped, 4);
            let last = lock(&sink.snapshots).last().cloned().unwrap();
            assert_eq!(
                last,
                queue.snapshot(),
                "the last queue event is the final state"
            );
            let statuses = ["a", "b", "c", "d", "e", "f"].map(|id| lock(&state).status(id));
            let resume = lock(&sink.resumes).last().cloned().unwrap();
            (sink.events(), last, resume, statuses)
        };
        assert_eq!(run(true), run(false));
    }

    #[test]
    fn a_batch_never_queues_a_waiting_game_twice() {
        let (queue, _jobs, _state) = AnalysisQueue::new(Arc::new(Sink::default()));
        let first = queue.request_batch(&items(&["a", "b", "a"]), Fast);
        assert_eq!((first.queued, first.already_queued), (2, 1));
        assert!(queue.cancel("a"));
        let second = queue.request_batch(&items(&["b", "a"]), Deep);
        assert_eq!((second.queued, second.already_queued), (1, 1));
        let queued: Vec<_> = queue
            .snapshot()
            .queued
            .into_iter()
            .map(|entry| (entry.id, entry.target))
            .collect();
        assert_eq!(queued, [("b".to_string(), Deep), ("a".to_string(), Deep)]);
    }

    /// Cancelling a queued game and asking for it again must run it once, not twice.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_cancelled_while_queued_and_requested_again_runs_once() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(3)));
        harness.add_game("chesscom:b1");
        let first = harness.id();
        harness.queue.request(&first, Fast);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        harness.queue.request("chesscom:b1", Fast);
        assert!(harness.queue.cancel("chesscom:b1"));
        assert_eq!(
            harness.queue.request("chesscom:b1", Fast),
            RequestOutcome::Queued
        );
        harness.idle().await;
        let games = lock(&harness.log.games).clone();
        assert_eq!(
            games
                .iter()
                .filter(|id| id.as_str() == "chesscom:b1")
                .count(),
            1,
            "{games:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prioritising_a_waiting_game_runs_it_next() {
        let harness = harness(Settings::default(), None);
        harness.queue.set_paused(true);
        let first = harness.id();
        for id in [first.as_str(), "chesscom:b1", "chesscom:b2"] {
            if id != first {
                harness.add_game(id);
            }
            harness.queue.request(id, Fast);
        }

        assert!(harness.queue.prioritise("chesscom:b2"));
        assert_eq!(
            harness
                .queue
                .snapshot()
                .queued
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            vec!["chesscom:b2", first.as_str(), "chesscom:b1"]
        );

        harness.queue.set_paused(false);
        wait_for_n(AnalysisPhase::Complete, 3, &harness.sink).await;
        harness.idle().await;
        assert_eq!(
            lock(&harness.log.games).clone(),
            vec!["chesscom:b2".to_string(), first, "chesscom:b1".to_string()]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prioritising_does_not_interrupt_the_running_game() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(3)));
        for id in ["chesscom:b1", "chesscom:b2"] {
            harness.add_game(id);
        }
        let first = harness.id();
        harness.queue.request(&first, Maximum);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        harness.queue.request("chesscom:b1", Fast);
        harness.queue.request("chesscom:b2", Fast);

        assert!(harness.queue.prioritise("chesscom:b2"));
        let snapshot = harness.queue.snapshot();
        assert_eq!(snapshot.active.map(|entry| entry.id), Some(first.clone()));
        assert_eq!(snapshot.queued[0].id, "chesscom:b2");

        wait_for_n(AnalysisPhase::Complete, 3, &harness.sink).await;
        harness.idle().await;
        let games = lock(&harness.log.games).clone();
        assert_eq!(games[0], first, "the active game was never interrupted");
        assert_eq!(games[1], "chesscom:b2");
        assert_eq!(games[2], "chesscom:b1");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prioritising_nothing_or_a_cancelled_game_changes_nothing() {
        let harness = harness(Settings::default(), None);
        assert!(!harness.queue.run_next("chesscom:missing"));
        harness.queue.set_paused(true);
        assert!(!harness.queue.run_next("chesscom:missing"));
        harness.queue.request(&harness.id(), Fast);
        harness.queue.cancel(&harness.id());
        assert!(!harness.queue.run_next(&harness.id()));
        assert!(harness.queue.snapshot().let_through.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_snapshot_lists_what_is_queued_with_its_target() {
        let harness = harness(Settings::default(), None);
        harness.queue.set_paused(true);
        harness.queue.request_sized(
            "chesscom:x",
            Maximum,
            Size {
                positions: 80,
                first_rung: 1,
            },
        );
        let snapshot = harness.queue.snapshot();
        assert_eq!(
            snapshot.queued,
            vec![QueueEntry {
                id: "chesscom:x".into(),
                target: Maximum,
                positions: 80,
                first_rung: 1
            }]
        );
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["queuedCount"], 1);
        assert_eq!(json["paused"], true);
        assert_eq!(json["queued"][0]["firstRung"], 1);
        assert_eq!(json["msPerPosition"], serde_json::json!([null, null, null]));
    }

    #[test]
    fn the_per_position_average_follows_new_samples() {
        assert_eq!(blend(None, 40.0), 40.0);
        let next = blend(Some(40.0), 100.0);
        assert!((next - 58.0).abs() < 1e-9, "{next}");
        let mut state = QueueState::default();
        state.record_rung(1, 50.0);
        state.record_rung(1, 50.0);
        state.record_rung(7, 50.0);
        assert_eq!(
            state.snapshot().ms_per_position,
            [None, Some(50), None],
            "an unknown rung is ignored"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn batch_requests_skip_intermediate_passes_unless_prioritised() {
        let harness = harness(Settings::default(), None);
        harness.add_game("chesscom:b1");
        harness.queue.set_paused(true);

        let first = harness.id();
        harness
            .queue
            .request_batch(&items(&[&first, "chesscom:b1"]), Deep);
        // Prioritising b1 moves it first and restores progressive passes for immediate UI feedback.
        assert!(harness.queue.prioritise("chesscom:b1"));
        let snapshot = harness.queue.snapshot();
        assert_eq!(snapshot.queued[0].id, "chesscom:b1");
        assert_eq!(snapshot.queued[0].first_rung, 0);
        assert_eq!(snapshot.queued[1].id, first);
        assert_eq!(snapshot.queued[1].first_rung, 1);

        harness.queue.set_paused(false);
        wait_for_n(AnalysisPhase::Complete, 2, &harness.sink).await;
        harness.idle().await;

        let passes = lock(&harness.log.passes).clone();
        assert_eq!(passes.len(), 2);
        assert_eq!(
            passes[0].len(),
            2,
            "prioritised game runs progressive fast+deep passes: {passes:?}"
        );
        assert_eq!(
            passes[1].len(),
            1,
            "background batch game jumps directly to depth 18: {passes:?}"
        );
        assert_eq!(passes[1][0].limit, SearchLimit::Depth(18));
    }
}
