//! The analysis queue: one worker task, one engine process, progressive passes.
//!
//! A request carries a game id and a **target depth** (fast, deep or maximum). The worker loads the
//! game and any stored evals, works out which rungs of the pass ladder the stored evals do not yet
//! cover, and runs only those, up to the target and never past it
//! (`openply_engine::analyze::analyse_game`). After **each** pass it grades the game with
//! `openply_analysis::grade_game` and stores the evals and the analysis, so the UI can refine its
//! review while deeper passes finish. Every step emits `analysis-progress`
//! `{gameId, pass, total, depth, status, target, passes}`; every change to the queue itself emits
//! `analysis-queue` with a [`QueueSnapshot`].
//!
//! Cancellation is cooperative: the watch channel `analyse_game` already honours. A job cancelled
//! while it waited is recognised by its own cancel channel, so cancelling and re-requesting a game
//! can never run it twice. Pausing holds the worker between games and the engine between positions.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use openply_analysis::{GradeOptions, grade_game};
use openply_core::archive::Archive;
use openply_core::{Game, GameEvals, GameId, PositionEval};
use openply_engine::EngineError;
use openply_engine::analyze::{Pass, Progress, first_missing_pass, game_positions};
use openply_engine::process::SearchLimit;
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::engine::EngineState;
use crate::settings::{AnalysisDepth, Settings};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where a queued game is in its analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisPhase {
    Queued,
    Running,
    /// A pass is stored; deeper passes (up to the target) are still coming.
    Partial,
    /// The target depth is reached.
    Complete,
    Cancelled,
    Failed,
}

/// The `analysis-progress` event payload. `gameId` is camelCase because the UI's event type is;
/// `total` is the number of positions in the game (moves + 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisProgress {
    pub game_id: String,
    /// Rung of the pass ladder (0 fast, 1 deep, 2 maximum), not the position in this run's plan.
    pub pass: usize,
    /// Position index inside the pass (position progress only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    pub total: usize,
    pub depth: u16,
    pub status: AnalysisPhase,
    /// How deep this request goes. `Complete` means this target was reached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<AnalysisDepth>,
    /// Rungs of the ladder up to the target (`pass + 1` of `passes`); absent when unknown.
    #[serde(skip_serializing_if = "is_zero")]
    pub passes: usize,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

impl AnalysisProgress {
    fn new(game_id: &str, pass: usize, total: usize, depth: u16, status: AnalysisPhase) -> Self {
        AnalysisProgress {
            game_id: game_id.to_string(),
            pass,
            index: None,
            total,
            depth,
            status,
            target: None,
            passes: 0,
        }
    }

    fn targeted(mut self, target: AnalysisDepth) -> Self {
        self.target = Some(target);
        self.passes = target.rungs();
        self
    }
}

/// One game in the queue, as the queue panel shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub id: String,
    pub target: AnalysisDepth,
    /// Positions in the game (moves + 1); 0 when the request did not say.
    pub positions: usize,
    /// First rung of the ladder this request still has to run (0 = from the fast pass).
    pub first_rung: usize,
}

/// The `analysis-queue` event payload and the `analysis_queue` command's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub paused: bool,
    pub active: Option<QueueEntry>,
    /// Waiting games in the order they will run (capped; see `queued_count`).
    pub queued: Vec<QueueEntry>,
    pub queued_count: usize,
    /// Measured milliseconds per searched position at each rung of the ladder; `None` until the
    /// rung has been timed in this session. The UI turns these into an ETA.
    pub ms_per_position: [Option<u32>; 3],
}

/// Most queued entries a snapshot lists; the count is always exact.
const SNAPSHOT_LIST_CAP: usize = 2000;

/// Where progress events go. The app forwards them to the webview; tests collect them.
pub trait EventSink: Send + Sync {
    fn analysis_progress(&self, progress: &AnalysisProgress);

    /// The queue itself changed (games added, started, finished, cancelled; paused or resumed).
    /// The default sink ignores it.
    fn queue_changed(&self, _snapshot: &QueueSnapshot) {}

    /// Running counts while `sync_account` stores batches. The default sink ignores them: only the
    /// desktop webview subscribes to `sync-progress`.
    fn sync_progress(&self, _progress: &crate::commands::SyncProgress) {}
}

/// The settings the worker reads for every job (accuracy method, turning points, pass depths).
pub trait SettingsSource: Send + Sync {
    fn settings(&self) -> Settings;
}

/// Everything `analyse_game` needs, in one borrow-friendly struct.
pub struct AnalyseRequest<'a> {
    pub game: &'a Game,
    pub passes: &'a [Pass],
    /// Already-analysed positions, e.g. from the sealed live store or an earlier pass.
    pub seed: &'a [PositionEval],
    pub engine_path: Option<&'a Path>,
}

/// Runs one game's passes. Real implementation: [`crate::engine::EngineRunner`].
pub trait Runner: Send {
    fn analyse<'a>(
        &'a mut self,
        request: AnalyseRequest<'a>,
        progress: mpsc::UnboundedSender<Progress>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<GameEvals, EngineError>>;
}

/// Answer to `request_analysis`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestOutcome {
    Queued,
    AlreadyQueued,
    AlreadyRunning,
}

/// What the caller knows about a game's size, so the queue panel can estimate the time left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Size {
    pub positions: usize,
    pub first_rung: usize,
}

/// One game of a batch request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchItem {
    pub id: String,
    pub size: Size,
}

/// Answer to `request_analysis_batch`: how many games went where.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct BatchOutcome {
    pub queued: usize,
    pub already_queued: usize,
    pub already_running: usize,
}

struct Job {
    id: GameId,
    cancel: watch::Receiver<bool>,
}

/// The receiving end of the queue, owned by the worker task. Buffering lets the worker honour a
/// changed pending order instead of being stuck with the channel's original arrival order.
pub struct Jobs {
    receiver: mpsc::UnboundedReceiver<Job>,
    buffered: Vec<Job>,
}

impl Jobs {
    async fn next(&mut self, state: &Arc<Mutex<QueueState>>) -> Option<Job> {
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
}

/// The queue's pause switch. While it is on, the worker starts no new game and the engine searches
/// no new position; a search already running finishes.
#[derive(Debug, Clone)]
pub struct PauseGate(Arc<watch::Sender<bool>>);

impl Default for PauseGate {
    fn default() -> PauseGate {
        PauseGate(Arc::new(watch::channel(false).0))
    }
}

impl PauseGate {
    pub fn set(&self, paused: bool) {
        self.0.send_replace(paused);
    }

    pub fn is_paused(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves as soon as the gate is open (at once when it already is).
    pub async fn wait_resumed(&self) {
        let mut receiver = self.0.subscribe();
        while *receiver.borrow_and_update() {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Weight of a new measurement in the per-position time average.
const PACE_WEIGHT: f64 = 0.3;
/// A position that took less than this was reused from the seed, not searched: not a measurement.
const MIN_SEARCH_MS: f64 = 4.0;

/// The running average with one more sample folded in.
fn blend(previous: Option<f64>, sample_ms: f64) -> f64 {
    match previous {
        Some(previous) => previous + (sample_ms - previous) * PACE_WEIGHT,
        None => sample_ms,
    }
}

/// Queue bookkeeping, shared by the queue handle and the worker.
#[derive(Debug, Default)]
pub struct QueueState {
    pending: Vec<GameId>,
    active: Option<String>,
    /// Target and size of every game that is queued or running.
    entries: BTreeMap<String, QueueEntry>,
    cancels: BTreeMap<String, watch::Sender<bool>>,
    statuses: BTreeMap<String, AnalysisPhase>,
    pause: PauseGate,
    rung_ms: [Option<f64>; 3],
}

impl QueueState {
    pub fn status(&self, id: &str) -> Option<AnalysisPhase> {
        self.statuses.get(id).copied()
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    pub fn paused(&self) -> bool {
        self.pause.is_paused()
    }

    /// The target a queued or running game was requested with.
    pub fn target_of(&self, id: &str) -> Option<AnalysisDepth> {
        self.entries.get(id).map(|entry| entry.target)
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        let entry = |id: &str| self.entries.get(id).cloned();
        QueueSnapshot {
            paused: self.paused(),
            active: self.active.as_deref().and_then(entry),
            queued: self
                .pending
                .iter()
                .take(SNAPSHOT_LIST_CAP)
                .filter_map(|id| entry(id.as_str()))
                .collect(),
            queued_count: self.pending.len(),
            ms_per_position: self
                .rung_ms
                .map(|ms| ms.map(|ms| ms.round().max(1.0) as u32)),
        }
    }

    fn set_status(&mut self, id: &str, status: AnalysisPhase) {
        self.statuses.insert(id.to_string(), status);
    }

    fn begin(&mut self, id: &str) {
        self.pending.retain(|pending| pending.as_str() != id);
        self.active = Some(id.to_string());
        self.set_status(id, AnalysisPhase::Running);
    }

    fn finish(&mut self, id: &str, status: AnalysisPhase) {
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
        self.cancels.remove(id);
        self.entries.remove(id);
        self.set_status(id, status);
    }

    fn set_plan(&mut self, id: &str, positions: usize, first_rung: usize) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.positions = positions;
            entry.first_rung = first_rung;
        }
    }

    fn record_rung(&mut self, rung: usize, sample_ms: f64) {
        if let Some(slot) = self.rung_ms.get_mut(rung) {
            *slot = Some(blend(*slot, sample_ms));
        }
    }
}

/// The handle the commands use.
pub struct AnalysisQueue {
    jobs: mpsc::UnboundedSender<Job>,
    state: Arc<Mutex<QueueState>>,
    events: Arc<dyn EventSink>,
}

impl AnalysisQueue {
    /// Create the queue and the channel its worker drains.
    pub fn new(events: Arc<dyn EventSink>) -> (AnalysisQueue, Jobs, Arc<Mutex<QueueState>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let state = Arc::new(Mutex::new(QueueState::default()));
        (
            AnalysisQueue {
                jobs: tx,
                state: state.clone(),
                events,
            },
            Jobs {
                receiver: rx,
                buffered: Vec::new(),
            },
            state,
        )
    }

    pub fn state(&self) -> Arc<Mutex<QueueState>> {
        self.state.clone()
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        lock(&self.state).snapshot()
    }

    fn notify(&self) {
        self.events.queue_changed(&self.snapshot());
    }

    /// Queue a game to `target` depth. A game that is queued or running is not queued twice; a
    /// game that is still waiting is raised to a deeper target when asked for one.
    pub fn request(&self, id: &str, target: AnalysisDepth) -> RequestOutcome {
        self.request_sized(id, target, Size::default())
    }

    /// [`AnalysisQueue::request`] with what the caller knows about the game's size.
    pub fn request_sized(&self, id: &str, target: AnalysisDepth, size: Size) -> RequestOutcome {
        let outcome = self.enqueue(id, target, size);
        self.notify();
        outcome
    }

    /// Queue many games in one go (one queue event, however many games). The queue still runs one
    /// game at a time, in the order given.
    pub fn request_batch(&self, items: &[BatchItem], target: AnalysisDepth) -> BatchOutcome {
        let mut outcome = BatchOutcome::default();
        for item in items {
            match self.enqueue(&item.id, target, item.size) {
                RequestOutcome::Queued => outcome.queued += 1,
                RequestOutcome::AlreadyQueued => outcome.already_queued += 1,
                RequestOutcome::AlreadyRunning => outcome.already_running += 1,
            }
        }
        self.notify();
        outcome
    }

    fn enqueue(&self, id: &str, target: AnalysisDepth, size: Size) -> RequestOutcome {
        let mut state = lock(&self.state);
        if state.active.as_deref() == Some(id) {
            return RequestOutcome::AlreadyRunning;
        }
        if state.pending.iter().any(|pending| pending.as_str() == id) {
            if let Some(entry) = state.entries.get_mut(id) {
                entry.target = entry.target.max(target);
            }
            return RequestOutcome::AlreadyQueued;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        state.pending.push(GameId(id.to_string()));
        state.entries.insert(
            id.to_string(),
            QueueEntry {
                id: id.to_string(),
                target,
                positions: size.positions,
                first_rung: size.first_rung,
            },
        );
        state.cancels.insert(id.to_string(), cancel_tx);
        state.set_status(id, AnalysisPhase::Queued);
        drop(state);

        self.events.analysis_progress(
            &AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Queued).targeted(target),
        );
        let _ = self.jobs.send(Job {
            id: GameId(id.to_string()),
            cancel: cancel_rx,
        });
        RequestOutcome::Queued
    }

    /// Move a waiting game to the front of the pending queue. The running game is never cancelled
    /// or paused; the prioritised game is simply the next one the worker selects.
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
            true
        };
        if waiting {
            self.notify();
        }
        waiting
    }

    /// Stop a queued or running game. `false` when it was not in the queue at all.
    pub fn cancel(&self, id: &str) -> bool {
        let cancelled = self.cancel_one(id);
        if cancelled {
            self.notify();
        }
        cancelled
    }

    /// Stop the running game and drop every queued one. Returns how many games were stopped.
    pub fn cancel_all(&self) -> usize {
        let ids: Vec<String> = {
            let state = lock(&self.state);
            state
                .active
                .iter()
                .cloned()
                .chain(state.pending.iter().map(|id| id.as_str().to_string()))
                .collect()
        };
        let stopped = ids.iter().filter(|id| self.cancel_one(id)).count();
        if stopped > 0 {
            self.notify();
        }
        stopped
    }

    /// Hold the queue (`true`) or let it run again (`false`). Pausing never loses work: the game in
    /// progress resumes where it stopped.
    pub fn set_paused(&self, paused: bool) {
        lock(&self.state).pause.set(paused);
        self.notify();
    }

    fn cancel_one(&self, id: &str) -> bool {
        let mut state = lock(&self.state);
        let queued = state.pending.iter().any(|pending| pending.as_str() == id);
        let active = state.active.as_deref() == Some(id);
        if !queued && !active {
            return false;
        }
        if active && state.status(id) == Some(AnalysisPhase::Cancelled) {
            // Already told to stop; the worker is still winding the search down.
            return false;
        }
        let target = state.target_of(id);
        if let Some(cancel) = state.cancels.remove(id) {
            let _ = cancel.send(true);
        }
        state.pending.retain(|pending| pending.as_str() != id);
        if active {
            // The worker notices the watch channel and reports the final status itself.
            state.set_status(id, AnalysisPhase::Cancelled);
        } else {
            state.finish(id, AnalysisPhase::Cancelled);
        }
        drop(state);
        let mut event = AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Cancelled);
        if let Some(target) = target {
            event = event.targeted(target);
        }
        self.events.analysis_progress(&event);
        true
    }
}

/// The worker: one task, one engine, jobs in arrival order.
pub struct Worker {
    pub archive: Arc<Mutex<Archive>>,
    pub runner: Box<dyn Runner>,
    pub events: Arc<dyn EventSink>,
    pub settings: Arc<dyn SettingsSource>,
    pub state: Arc<Mutex<QueueState>>,
    pub engine: Arc<EngineState>,
}

/// The borrow-checker-friendly view of the worker for one job.
struct Context<'a> {
    archive: &'a Arc<Mutex<Archive>>,
    events: &'a Arc<dyn EventSink>,
    settings: &'a Arc<dyn SettingsSource>,
    state: &'a Arc<Mutex<QueueState>>,
    engine: &'a Arc<EngineState>,
}

impl Context<'_> {
    fn emit(&self, progress: AnalysisProgress) {
        self.events.analysis_progress(&progress);
    }

    /// Tell the UI the queue changed.
    fn notify(&self) {
        let snapshot = lock(self.state).snapshot();
        self.events.queue_changed(&snapshot);
    }

    /// Record the job's final status and free its slot (drops its cancel sender).
    fn status(&self, id: &str, status: AnalysisPhase) {
        lock(self.state).finish(id, status);
        self.notify();
    }

    /// Record a status reported while the job is still running (after each pass). Must not
    /// finish the job: that would drop the cancel sender, which the engine reads as a
    /// cancellation, so every deeper pass would stop. A pass can already be `Complete` (every
    /// position at depth >= 18) while a deeper pass is still queued.
    fn mark(&self, id: &str, status: AnalysisPhase) {
        lock(self.state).set_status(id, status);
    }
}

impl Worker {
    /// Drain the queue until every request has been handled.
    pub async fn run(mut self, jobs: Jobs) {
        let mut jobs = jobs;
        let shared_state = self.state.clone();
        let gate = lock(&self.state).pause.clone();
        self.engine.attach_pause(gate.clone());
        loop {
            // Select only after the gate opens: a job prioritised while the queue is paused must be
            // the one the worker takes next, not the request that happened to arrive first.
            gate.wait_resumed().await;
            let Some(job) = jobs.next(&shared_state).await else {
                break;
            };
            let Worker {
                archive,
                runner,
                events,
                settings,
                state,
                engine,
            } = &mut self;
            let context = Context {
                archive,
                events,
                settings,
                state,
                engine,
            };
            handle_job(&context, runner.as_mut(), job).await;
        }
    }
}

/// Everything the progress handler needs to know about the run in flight.
struct Run<'a> {
    game: &'a Game,
    settings: &'a Settings,
    /// The ladder up to the target.
    ladder: &'a [Pass],
    /// Rungs of the ladder the stored evals already cover and this run skips.
    offset: usize,
    /// Passes this run actually executes.
    plan_len: usize,
    total: usize,
    target: AnalysisDepth,
}

impl Run<'_> {
    /// Depth of the rung `pass` (relative to this run's plan) stands for.
    fn depth_of(&self, pass: usize) -> u16 {
        pass_depth(self.ladder.get(self.offset + pass))
    }

    fn event(&self, pass: usize, status: AnalysisPhase, depth: u16) -> AnalysisProgress {
        AnalysisProgress {
            game_id: self.game.id.as_str().to_string(),
            pass: self.offset + pass,
            index: None,
            total: self.total,
            depth,
            status,
            target: Some(self.target),
            passes: self.target.rungs(),
        }
    }
}

/// Times positions between progress events.
#[derive(Default)]
struct Pace {
    last: Option<Instant>,
}

async fn handle_job(context: &Context<'_>, runner: &mut dyn Runner, job: Job) {
    let id = job.id.as_str().to_string();
    let settings = context.settings.settings();
    let target = {
        let mut state = lock(context.state);
        // Cancelled while it waited (and possibly requested again since, which queued a fresh job).
        if *job.cancel.borrow() {
            return;
        }
        let target = state.target_of(&id).unwrap_or(settings.analysis_depth);
        state.begin(&id);
        target
    };

    let loaded = {
        let archive = lock(context.archive);
        archive.get_game(&job.id)
    };
    let game = match loaded {
        Ok(Some(game)) => game,
        Ok(None) => {
            report_failure(context, &id, &format!("game not found: {id}"), Some(target));
            return;
        }
        Err(error) => {
            report_failure(
                context,
                &id,
                &format!("archive error: {error}"),
                Some(target),
            );
            return;
        }
    };

    let total = game.moves.len() + 1;
    let seed = {
        let stored = {
            let archive = lock(context.archive);
            archive
                .get_evals(&game.id, None)
                .ok()
                .flatten()
                .map(|stored| stored.positions)
                .unwrap_or_default()
        };
        // Opt-in: positions Lichess already analysed become seeds, so the local passes skip them.
        // Lichess's own server analysis in an imported PGN seeds first and costs nothing.
        let server = if settings.cloud_import_evals_enabled() {
            openply_import::server_evals::server_evals(
                &game,
                openply_import::server_evals::SERVER_ANALYSIS_DEPTH,
            )
        } else {
            Vec::new()
        };
        let stored = crate::cloud::merge_seed(stored, server);
        let cloud = crate::cloud::seed_for_game(context.archive, &game, &settings).await;
        crate::cloud::merge_seed(stored, cloud)
    };
    let engine_path = context.engine.chosen();

    // Only the rungs the stored evals do not cover yet, and never past the target.
    let ladder = settings.passes_to(target);
    let first = match game_positions(&game) {
        Ok(fens) => first_missing_pass(&fens, &ladder, &seed),
        Err(error) => {
            report_failure(context, &id, &error.to_string(), Some(target));
            return;
        }
    };
    let plan: Vec<Pass> = ladder[first.min(ladder.len())..].to_vec();
    lock(context.state).set_plan(&id, total, first.min(ladder.len()));

    if plan.is_empty() {
        let seed_depth = seed
            .iter()
            .filter(|position| !position.lines.is_empty())
            .map(|position| position.depth)
            .min()
            .unwrap_or(0);
        let stored = lock(context.archive)
            .get_analysis(&game.id, None)
            .ok()
            .flatten()
            .filter(|stored| stored.depth >= seed_depth);
        if let Some(stored) = stored {
            // Already at least as deep as asked: nothing to search, nothing to store.
            tracing::info!(game = %id, depth = stored.depth, "analysis already at the target");
            context.status(&id, AnalysisPhase::Complete);
            context.emit(
                AnalysisProgress::new(
                    &id,
                    ladder.len().saturating_sub(1),
                    total,
                    stored.depth,
                    AnalysisPhase::Complete,
                )
                .targeted(target),
            );
            return;
        }
    }

    context.notify();
    context
        .emit(AnalysisProgress::new(&id, first, total, 0, AnalysisPhase::Running).targeted(target));

    let run = Run {
        game: &game,
        settings: &settings,
        ladder: &ladder,
        offset: first.min(ladder.len()),
        plan_len: plan.len(),
        total,
        target,
    };
    let mut pace = Pace::default();

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<Progress>();
    let request = AnalyseRequest {
        game: &game,
        passes: &plan,
        seed: &seed,
        engine_path: engine_path.as_deref(),
    };
    let analyse = runner.analyse(request, progress_tx, job.cancel);
    tokio::pin!(analyse);

    let mut drained = false;
    let outcome = loop {
        tokio::select! {
            message = progress_rx.recv(), if !drained => {
                match message {
                    Some(progress) => on_progress(context, &run, &mut pace, progress),
                    // The runner dropped its sender: stop polling it and wait for the result.
                    None => drained = true,
                }
            }
            result = &mut analyse => break result,
        }
    };

    // Anything the runner sent before returning is still queued: grade it in order.
    while let Ok(progress) = progress_rx.try_recv() {
        on_progress(context, &run, &mut pace, progress);
    }

    match outcome {
        Ok(evals) => {
            if plan.is_empty() {
                // Nothing left to search (the seed already covers the target) but nothing stored
                // yet either: store whatever the runner produced.
                let depth = stored_depth(&evals);
                if let Err(error) = store_pass(context, &game, &settings, &evals, depth) {
                    report_failure(context, &id, &error, Some(target));
                    return;
                }
                context.status(&id, AnalysisPhase::Complete);
                context.emit(
                    AnalysisProgress::new(
                        &id,
                        ladder.len().saturating_sub(1),
                        total,
                        depth,
                        AnalysisPhase::Complete,
                    )
                    .targeted(target),
                );
            } else {
                // Each pass already announced its status (`mark`); now free the slot with the
                // last one so the queue moves on.
                let last = lock(context.state)
                    .status(&id)
                    .filter(|status| {
                        matches!(status, AnalysisPhase::Partial | AnalysisPhase::Complete)
                    })
                    .unwrap_or(AnalysisPhase::Complete);
                context.status(&id, last);
            }
            tracing::info!(game = %id, passes = plan.len(), ?target, "analysis finished");
        }
        Err(EngineError::Cancelled) => {
            tracing::info!(game = %id, "analysis cancelled");
            context.status(&id, AnalysisPhase::Cancelled);
            context.emit(
                AnalysisProgress::new(&id, 0, total, 0, AnalysisPhase::Cancelled).targeted(target),
            );
        }
        Err(error) => report_failure(context, &id, &error.to_string(), Some(target)),
    }
}

fn on_progress(context: &Context<'_>, run: &Run<'_>, pace: &mut Pace, progress: Progress) {
    let id = run.game.id.as_str().to_string();
    match progress {
        Progress::Position { pass, index, .. } => {
            let now = Instant::now();
            if let Some(last) = pace.last.replace(now)
                && index > 0
            {
                let ms = now.duration_since(last).as_secs_f64() * 1000.0;
                if ms >= MIN_SEARCH_MS {
                    lock(context.state).record_rung(run.offset + pass, ms);
                }
            }
            let mut event = run.event(pass, AnalysisPhase::Running, run.depth_of(pass));
            event.index = Some(index);
            context.emit(event);
        }
        Progress::PassDone { pass, evals } => {
            pace.last = None;
            let depth = stored_depth(&evals);
            match store_pass(context, run.game, run.settings, &evals, depth) {
                Ok(()) => {
                    let complete = pass + 1 >= run.plan_len;
                    let status = if complete {
                        AnalysisPhase::Complete
                    } else {
                        AnalysisPhase::Partial
                    };
                    context.mark(&id, status);
                    context.emit(run.event(pass, status, depth));
                }
                Err(error) => report_failure(context, &id, &error, Some(run.target)),
            }
        }
    }
}

/// Grade one pass and store it.
fn store_pass(
    context: &Context<'_>,
    game: &Game,
    settings: &Settings,
    evals: &GameEvals,
    depth: u16,
) -> Result<(), String> {
    let options = GradeOptions {
        accuracy_method: settings.accuracy_method,
        turning_points: settings.turning_point_layer,
    };
    let analysis = grade_game(
        game,
        evals,
        &crate::commands::grade_context(game),
        &options,
        crate::now_ms(),
    )
    .map_err(|error| format!("grading failed at depth {depth}: {error}"))?;
    let archive = lock(context.archive);
    archive
        .put_evals(evals)
        .and_then(|()| archive.put_analysis(&analysis))
        .map_err(|error| format!("could not store the analysis: {error}"))
}

fn report_failure(context: &Context<'_>, id: &str, message: &str, target: Option<AnalysisDepth>) {
    tracing::warn!(game = %id, error = %message, "analysis failed");
    context.status(id, AnalysisPhase::Failed);
    let mut event = AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Failed);
    if let Some(target) = target {
        event = event.targeted(target);
    }
    context.emit(event);
}

/// Guaranteed depth of a pass's evals: the shallowest analysed position. Terminal positions carry no
/// line and therefore no depth, so they do not drag the figure down (the grader counts the same way).
fn stored_depth(evals: &GameEvals) -> u16 {
    evals
        .positions
        .iter()
        .filter(|position| !position.lines.is_empty())
        .map(|position| position.depth)
        .min()
        .unwrap_or(0)
}

/// Depth a pass asked for.
fn pass_depth(pass: Option<&Pass>) -> u16 {
    match pass.map(|pass| pass.limit) {
        Some(SearchLimit::Depth(depth)) => depth,
        Some(SearchLimit::MoveTimeMs(_) | SearchLimit::Nodes(_)) | None => 0,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EngineState;
    use crate::settings::EngineDepths;
    use crate::testing;
    use openply_core::{Line, Score};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Collects the events the worker would send to the webview.
    #[derive(Default)]
    struct Sink {
        events: Mutex<Vec<AnalysisProgress>>,
        snapshots: Mutex<Vec<QueueSnapshot>>,
    }

    impl Sink {
        fn events(&self) -> Vec<AnalysisProgress> {
            lock(&self.events).clone()
        }

        fn snapshots(&self) -> Vec<QueueSnapshot> {
            lock(&self.snapshots).clone()
        }
    }

    impl EventSink for Sink {
        fn analysis_progress(&self, progress: &AnalysisProgress) {
            lock(&self.events).push(progress.clone());
        }

        fn queue_changed(&self, snapshot: &QueueSnapshot) {
            lock(&self.snapshots).push(snapshot.clone());
        }
    }

    struct FixedSettings(Settings);

    impl SettingsSource for FixedSettings {
        fn settings(&self) -> Settings {
            self.0.clone()
        }
    }

    /// What the fake runner was asked to do, one entry per game it ran.
    #[derive(Default)]
    struct RunLog {
        calls: AtomicUsize,
        passes: Mutex<Vec<Vec<Pass>>>,
        seeds: Mutex<Vec<usize>>,
        games: Mutex<Vec<String>>,
    }

    /// Emits one `Position` per position and a `PassDone` per pass, at the depths the request's
    /// plan asks for - the real ladder's events without an engine. `delay` gives a test a window
    /// to cancel mid-run.
    struct FakeRunner {
        delay: Option<Duration>,
        log: Arc<RunLog>,
    }

    impl FakeRunner {
        fn new(delay: Option<Duration>) -> (FakeRunner, Arc<RunLog>) {
            let log = Arc::new(RunLog::default());
            (
                FakeRunner {
                    delay,
                    log: log.clone(),
                },
                log,
            )
        }
    }

    impl Runner for FakeRunner {
        fn analyse<'a>(
            &'a mut self,
            request: AnalyseRequest<'a>,
            progress: mpsc::UnboundedSender<Progress>,
            cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async move {
                self.log.calls.fetch_add(1, Ordering::SeqCst);
                lock(&self.log.passes).push(request.passes.to_vec());
                lock(&self.log.seeds).push(request.seed.len());
                lock(&self.log.games).push(request.game.id.as_str().to_string());
                let total = request.game.moves.len() + 1;
                let mut evals = if request.passes.is_empty() {
                    // The real engine returns the seed unchanged when there is no pass left to run.
                    GameEvals {
                        game_id: request.game.id.clone(),
                        profile: testing::profile(),
                        positions: request.seed.to_vec(),
                    }
                } else {
                    deep_evals(request.game, 0)
                };
                for (pass_index, pass) in request.passes.iter().enumerate() {
                    let depth = pass_depth(Some(pass));
                    for index in 0..total {
                        // Mirror the real engine: `analyse_game` treats a closed cancel channel
                        // (its sender dropped) exactly like a cancel request.
                        if *cancel.borrow() || cancel.has_changed().is_err() {
                            return Err(EngineError::Cancelled);
                        }
                        let _ = progress.send(Progress::Position {
                            pass: pass_index,
                            index,
                            total,
                        });
                        if let Some(delay) = self.delay {
                            tokio::time::sleep(delay).await;
                        }
                    }
                    evals = deep_evals(request.game, depth);
                    let _ = progress.send(Progress::PassDone {
                        pass: pass_index,
                        evals: evals.clone(),
                    });
                }
                Ok(evals)
            })
        }
    }

    /// The fixture game's evals, with every position at `depth`.
    fn deep_evals(game: &Game, depth: u16) -> GameEvals {
        let fens = game_positions(game).expect("legal fixture");
        let positions = fens
            .iter()
            .enumerate()
            .map(|(index, fen)| {
                let terminal = index + 1 == fens.len();
                let lines = if terminal {
                    Vec::new()
                } else {
                    let uci = game.moves[index].uci.clone();
                    vec![Line {
                        uci: uci.clone(),
                        score: Score::Cp(25),
                        pv: vec![uci],
                        depth,
                        nodes: None,
                    }]
                };
                PositionEval {
                    fen: fen.clone(),
                    depth: if terminal { 0 } else { depth },
                    lines,
                    source: None,
                }
            })
            .collect();
        GameEvals {
            game_id: game.id.clone(),
            profile: testing::profile(),
            positions,
        }
    }

    struct Harness {
        _dir: tempfile::TempDir,
        archive: Arc<Mutex<Archive>>,
        queue: AnalysisQueue,
        state: Arc<Mutex<QueueState>>,
        sink: Arc<Sink>,
        log: Arc<RunLog>,
        engine: Arc<EngineState>,
        game: Game,
    }

    /// The fixture game with no analysis stored: every rung of the ladder is missing.
    fn harness(settings: Settings, delay: Option<Duration>) -> Harness {
        build(settings, delay, false)
    }

    /// The fixture game with its depth-12 evals and analysis already stored.
    fn harness_analysed(settings: Settings, delay: Option<Duration>) -> Harness {
        build(settings, delay, true)
    }

    fn build(settings: Settings, delay: Option<Duration>, analysed: bool) -> Harness {
        let (dir, archive, game) = if analysed {
            let (dir, archive, game, _analysis) = testing::archive_with_analysis();
            (dir, archive, game)
        } else {
            let dir = tempfile::tempdir().expect("temp dir");
            let archive = Archive::open(&dir.path().join("openply.sqlite")).expect("archive");
            let game = testing::game();
            archive.upsert_game(&game).expect("store game");
            (dir, archive, game)
        };
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let (runner, log) = FakeRunner::new(delay);
        let engine = Arc::new(EngineState::new());
        let worker = Worker {
            archive: archive.clone(),
            runner: Box::new(runner),
            events: sink.clone(),
            settings: Arc::new(FixedSettings(settings)),
            state: state.clone(),
            engine: engine.clone(),
        };
        tokio::spawn(worker.run(jobs));
        Harness {
            _dir: dir,
            archive,
            queue,
            state,
            sink,
            log,
            engine,
            game,
        }
    }

    impl Harness {
        fn id(&self) -> String {
            self.game.id.as_str().to_string()
        }

        /// Store a copy of the fixture game under another id (no analysis).
        fn add_game(&self, id: &str) {
            let mut copy = self.game.clone();
            copy.id = GameId(id.to_string());
            copy.alternate_ids = Vec::new();
            copy.external_id = None;
            copy.url = None;
            lock(&self.archive).upsert_game(&copy).expect("store copy");
        }

        async fn idle(&self) {
            for _ in 0..400 {
                {
                    let state = lock(&self.state);
                    if state.active().is_none() && state.pending() == 0 {
                        return;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!(
                "the queue never went idle: {:?}",
                lock(&self.state).snapshot()
            );
        }
    }

    async fn wait_for(status: AnalysisPhase, sink: &Sink) -> Vec<AnalysisProgress> {
        wait_for_n(status, 1, sink).await
    }

    async fn wait_for_n(status: AnalysisPhase, n: usize, sink: &Sink) -> Vec<AnalysisProgress> {
        for _ in 0..500 {
            let events = sink.events();
            if events.iter().filter(|event| event.status == status).count() >= n {
                return events;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no {status:?} event #{n}; saw {:?}", sink.events());
    }

    /// Pass-done events only: they carry the stored depth.
    fn pass_events(events: &[AnalysisProgress]) -> Vec<&AnalysisProgress> {
        events
            .iter()
            .filter(|event| {
                matches!(
                    event.status,
                    AnalysisPhase::Partial | AnalysisPhase::Complete
                ) && event.index.is_none()
            })
            .collect()
    }

    fn depths_of(events: &[&AnalysisProgress]) -> Vec<u16> {
        events.iter().map(|event| event.depth).collect()
    }

    use AnalysisDepth::{Deep, Fast, Maximum};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_pass_is_graded_stored_and_announced() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        assert_eq!(harness.queue.request(&id, Maximum), RequestOutcome::Queued);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;

        let events = harness.sink.events();
        let passes = pass_events(&events);
        assert_eq!(
            passes.iter().map(|event| event.pass).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(
            passes.iter().map(|event| event.status).collect::<Vec<_>>(),
            vec![
                AnalysisPhase::Partial,
                AnalysisPhase::Partial,
                AnalysisPhase::Complete
            ]
        );
        assert_eq!(
            depths_of(&passes),
            vec![12, 18, 24],
            "each pass reports the depth it reached"
        );

        // The stored analysis is the deepest pass's, and it is complete.
        {
            let archive = lock(&harness.archive);
            let stored = archive
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .expect("analysis stored");
            assert_eq!(stored.status, openply_core::AnalysisStatus::Complete);
            assert_eq!(stored.depth, 24);
            assert!(archive.get_evals(&harness.game.id, None).unwrap().is_some());
            assert_eq!(
                harness.log.calls.load(Ordering::SeqCst),
                1,
                "one run per game"
            );
        }
        harness.idle().await;
        assert_eq!(lock(&harness.state).active(), None);
    }

    /// The bug: every request went to the maximum depth whatever the user had chosen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_default_deep_target_stops_at_depth_18() {
        let harness = harness(Settings::default(), None);
        harness.queue.request(&harness.id(), Deep);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;

        let events = harness.sink.events();
        let passes = pass_events(&events);
        assert_eq!(depths_of(&passes), vec![12, 18]);
        assert_eq!(passes[0].status, AnalysisPhase::Partial);
        assert_eq!(
            passes[1].status,
            AnalysisPhase::Complete,
            "complete means the target was reached"
        );
        assert!(events.iter().all(|event| event.depth <= 18), "{events:?}");
        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("stored");
        assert_eq!(stored.depth, 18);
        assert_eq!(
            lock(&harness.log.passes)[0].len(),
            2,
            "two passes asked of the runner"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fast_target_runs_only_the_fast_pass() {
        let harness = harness(Settings::default(), None);
        harness.queue.request(&harness.id(), Fast);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        let events = harness.sink.events();
        let passes = pass_events(&events);
        assert_eq!(depths_of(&passes), vec![12]);
        assert_eq!(passes[0].status, AnalysisPhase::Complete);
        assert_eq!(lock(&harness.log.passes)[0].len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn events_carry_the_target_and_the_pass_count() {
        let harness = harness(Settings::default(), None);
        harness.queue.request(&harness.id(), Deep);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        let events = harness.sink.events();
        assert!(
            events
                .iter()
                .all(|event| event.target == Some(Deep) && event.passes == 2),
            "{events:?}"
        );
        let json = serde_json::to_value(events.last().unwrap()).unwrap();
        assert_eq!(json["target"], "deep");
        assert_eq!(json["passes"], 2);
    }

    /// A later deepen request reuses what is stored and runs only the missing rung.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_deepen_request_runs_only_the_missing_passes_on_the_stored_evals() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        harness.queue.request(&id, Deep);
        wait_for_n(AnalysisPhase::Complete, 1, &harness.sink).await;
        harness.idle().await;

        assert_eq!(harness.queue.request(&id, Maximum), RequestOutcome::Queued);
        wait_for_n(AnalysisPhase::Complete, 2, &harness.sink).await;
        harness.idle().await;

        let passes = lock(&harness.log.passes).clone();
        assert_eq!(passes.len(), 2);
        assert_eq!(
            passes[1].len(),
            1,
            "only the depth-24 pass is left to run: {passes:?}"
        );
        assert_eq!(passes[1][0].limit, SearchLimit::Depth(24));
        assert_eq!(
            lock(&harness.log.seeds)[1],
            harness.game.moves.len() + 1,
            "the stored evals seed the deepen run"
        );

        let events = harness.sink.events();
        let second: Vec<&AnalysisProgress> = pass_events(&events).into_iter().skip(2).collect();
        assert_eq!(depths_of(&second), vec![24]);
        assert_eq!(second[0].pass, 2, "the pass is the rung of the ladder");
        assert_eq!(second[0].status, AnalysisPhase::Complete);
        assert_eq!(
            lock(&harness.archive)
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .unwrap()
                .depth,
            24
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deeper_cloud_seeds_replace_a_shallower_stored_analysis() {
        let harness = harness_analysed(Settings::default(), None);
        let mut cloud = deep_evals(&harness.game, 60);
        for position in &mut cloud.positions {
            position.source = Some(openply_core::Backend::Cloud);
        }
        lock(&harness.archive).put_evals(&cloud).unwrap();

        harness.queue.request(&harness.id(), Deep);
        let events = wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;

        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("the cloud-seeded analysis is stored");
        assert_eq!(stored.depth, 60, "the stale depth-12 grades are replaced");
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 1);
        assert!(
            lock(&harness.log.passes)[0].is_empty(),
            "no local search pass"
        );
        assert!(
            events
                .iter()
                .any(|event| { event.status == AnalysisPhase::Complete && event.depth == 60 })
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn asking_for_less_than_is_stored_does_no_engine_work() {
        // The fixture is stored at depth 12; a fast request is already satisfied.
        let harness = harness_analysed(Settings::default(), None);
        harness.queue.request(&harness.id(), Fast);
        let events = wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
        let done = events
            .iter()
            .find(|event| event.status == AnalysisPhase::Complete)
            .unwrap();
        assert_eq!(done.depth, 12, "reports the stored depth");
        assert_eq!(done.target, Some(Fast));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stored_fast_pass_deepens_from_the_deep_rung() {
        let harness = harness_analysed(Settings::default(), None);
        harness.queue.request(&harness.id(), Deep);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        let passes = lock(&harness.log.passes).clone();
        assert_eq!(passes.len(), 1);
        assert_eq!(passes[0].len(), 1);
        assert_eq!(passes[0][0].limit, SearchLimit::Depth(18));
        let events = harness.sink.events();
        assert_eq!(
            pass_events(&events)
                .iter()
                .map(|e| e.pass)
                .collect::<Vec<_>>(),
            vec![1]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn progress_events_carry_the_game_and_the_position_index() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        harness.queue.request(&id, Maximum);
        let events = wait_for(AnalysisPhase::Complete, &harness.sink).await;
        let positions: Vec<&AnalysisProgress> = events
            .iter()
            .filter(|event| event.status == AnalysisPhase::Running && event.index.is_some())
            .collect();
        assert_eq!(positions.len(), (harness.game.moves.len() + 1) * 3);
        assert_eq!(positions[0].total, harness.game.moves.len() + 1);
        assert_eq!(positions[0].game_id, id);

        let json = serde_json::to_value(positions[0]).unwrap();
        assert_eq!(json["gameId"], id.as_str(), "the UI's field is camelCase");
        assert_eq!(json["status"], "running");
        assert_eq!(json["depth"], 12);
        assert!(json.get("index").is_some());
        assert!(json.get("pass").is_some());
        assert!(json.get("total").is_some());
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
    async fn cancelling_a_running_game_reports_cancelled_and_frees_the_queue() {
        let harness = harness_analysed(Settings::default(), Some(Duration::from_millis(3)));
        let id = harness.id();
        harness.queue.request(&id, Maximum);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert!(harness.queue.cancel(&id));
        wait_for(AnalysisPhase::Cancelled, &harness.sink).await;
        harness.idle().await;
        assert_eq!(lock(&harness.state).active(), None);
        let events = harness.sink.events();
        assert_eq!(
            events.last().map(|event| event.status),
            Some(AnalysisPhase::Cancelled),
            "the worker's own report closes the run: {events:?}"
        );

        // A cancelled run never reaches the deepest pass.
        let archive = lock(&harness.archive);
        let stored = archive
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("the early pass is still stored");
        assert!(stored.depth < 24, "stored depth {}", stored.depth);
        assert_eq!(stored.status, openply_core::AnalysisStatus::Partial);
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
    async fn a_game_missing_from_the_archive_fails_without_running_the_engine() {
        let harness = harness(Settings::default(), None);
        harness.queue.request("chesscom:missing", Maximum);
        let events = wait_for(AnalysisPhase::Failed, &harness.sink).await;
        assert!(
            events
                .iter()
                .any(|event| event.status == AnalysisPhase::Failed)
        );
        assert_eq!(
            harness.log.calls.load(Ordering::SeqCst),
            0,
            "no engine work for a missing game"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_pass_depths_come_from_the_settings() {
        let settings = Settings {
            engine_depths: Some(EngineDepths {
                fast: 6,
                deep: 10,
                maximum: 14,
            }),
            ..Settings::default()
        };
        let harness = harness(settings, None);
        harness.queue.request(&harness.id(), Maximum);
        let events = wait_for(AnalysisPhase::Complete, &harness.sink).await;
        assert_eq!(depths_of(&pass_events(&events)), vec![6, 10, 14]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_complete_pass_before_the_last_does_not_cancel_the_deeper_ones() {
        // Depths 18 / 20 / 24: the second pass already makes the analysis Complete (every
        // position >= 18). Reporting that status must not end the job, or the deepest pass is
        // cancelled - the bug that stopped every real analysis after its first pass.
        let settings = Settings {
            engine_depths: Some(EngineDepths {
                fast: 18,
                deep: 20,
                maximum: 24,
            }),
            ..Settings::default()
        };
        let harness = harness(settings, None);
        harness.queue.request(&harness.id(), Maximum);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        let events = harness.sink.events();
        assert!(
            !events
                .iter()
                .any(|event| event.status == AnalysisPhase::Cancelled),
            "{events:?}"
        );
        assert_eq!(depths_of(&pass_events(&events)), vec![18, 20, 24]);
        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("analysis stored");
        assert_eq!(stored.depth, 24);
    }

    /// The real engine through the real runner: every pass of the ladder must run. The fake
    /// runner cannot catch a cancel channel that closes early, because only `analyse_game`
    /// reacts to it; this test is the guard for that. Skipped without a local Stockfish.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_real_engine_runs_every_pass_of_the_ladder() {
        let Some(path) = std::env::var_os("OPENPLY_TEST_STOCKFISH") else {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            return;
        };
        let _serial = crate::engine::REAL_ENGINE_LOCK.lock().await;
        let (_dir, archive, game, _analysis) = testing::archive_with_analysis();
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let engine = Arc::new(EngineState::new());
        engine.choose(Some(std::path::PathBuf::from(path)));
        let settings = Settings {
            // Above the fixture's stored depth (12): seeded positions that are already deep
            // enough skip the search, and only a real search notices a closed cancel channel.
            engine_depths: Some(EngineDepths {
                fast: 14,
                deep: 15,
                maximum: 16,
            }),
            ..Settings::default()
        };
        let worker = Worker {
            archive: archive.clone(),
            runner: Box::new(crate::engine::EngineRunner::new(engine.clone(), 2, 32)),
            events: sink.clone(),
            settings: Arc::new(FixedSettings(settings)),
            state: state.clone(),
            engine,
        };
        tokio::spawn(worker.run(jobs));
        queue.request(game.id.as_str(), Maximum);
        for _ in 0..6000 {
            if lock(&state).active().is_none()
                && lock(&state).pending() == 0
                && !sink.events().is_empty()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let events = sink.events();
        assert!(
            !events.iter().any(|event| matches!(
                event.status,
                AnalysisPhase::Cancelled | AnalysisPhase::Failed
            )),
            "{events:?}"
        );
        // One pass-done event per rung, the last one Complete. (The reported depth is the stored
        // minimum, which the fixture's deeper seed evals raise, so assert on the passes.)
        let passes: Vec<(usize, AnalysisPhase)> = pass_events(&events)
            .iter()
            .map(|event| (event.pass, event.status))
            .collect();
        assert_eq!(
            passes.iter().map(|(pass, _)| *pass).collect::<Vec<_>>(),
            vec![0, 1, 2],
            "{events:?}"
        );
        assert_eq!(
            passes.last().map(|(_, status)| *status),
            Some(AnalysisPhase::Complete)
        );
        assert_eq!(lock(&state).active(), None);
    }

    // ---- batch, cancel all, pause ----------------------------------------------------------

    fn items(ids: &[&str]) -> Vec<BatchItem> {
        ids.iter()
            .map(|id| BatchItem {
                id: (*id).to_string(),
                size: Size::default(),
            })
            .collect()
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
}
