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

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub use openply_analysis::recheck::BOUNDARY_RECHECK_EXTRA_DEPTH;
use openply_analysis::recheck::recheck_indices;
use openply_analysis::{GradeOptions, grade_game};
use openply_core::archive::Archive;
use openply_core::{Game, GameEvals, GameId, PositionEval};
use openply_engine::EngineError;
use openply_engine::analyze::{
    AnalysisOrderConfig, Pass, PassOrder, Progress, first_missing_pass, game_positions,
};
use openply_engine::options::eval_fingerprint_of;
use openply_engine::process::SearchLimit;
use serde::{Deserialize, Serialize};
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
    /// Every game running concurrently (first element matches `active`).
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub active_games: Vec<QueueEntry>,
    /// Waiting games in the order they will run (capped; see `queued_count`).
    pub queued: Vec<QueueEntry>,
    pub queued_count: usize,
    /// Games the user prioritised while the queue was paused: they run all the same.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub let_through: Vec<String>,
    /// Measured milliseconds per searched position at each rung of the ladder; `None` until the
    /// rung has been timed in this session. The UI turns these into an ETA.
    pub ms_per_position: [Option<u32>; 3],
    /// Configured concurrent engine worker count when greater than 1.
    #[serde(skip_serializing_if = "is_one_or_zero", default)]
    pub workers: usize,
}

fn is_one_or_zero(value: &usize) -> bool {
    *value <= 1
}

/// Archive setting the outstanding queue is saved under between runs.
pub const SETTING_QUEUE_RESUME: &str = "analysis.queue_resume";

/// One outstanding request, as saved for the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeJob {
    pub id: String,
    pub target: AnalysisDepth,
    /// Whether the game runs progressive passes (a single request) or jumps to its target (a
    /// batch job).
    pub progressive: bool,
}

/// What the queue still has to do: running games first, then waiting games in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeState {
    pub paused: bool,
    pub jobs: Vec<ResumeJob>,
}

/// Most queued entries a snapshot lists; the count is always exact.
const SNAPSHOT_LIST_CAP: usize = 2000;

/// The `analysis-partial` event payload emitted after seed hydration and throttled Pass-0 batches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnalysisPartial {
    pub game_id: String,
    pub evaluated: usize,
    pub total: usize,
}

/// Where progress events go. The app forwards them to the webview; tests collect them.
pub trait EventSink: Send + Sync {
    fn analysis_progress(&self, progress: &AnalysisProgress);

    /// Partial Pass-0 evaluations became available for `partial.game_id`.
    /// The default sink ignores it.
    fn analysis_partial(&self, _partial: &AnalysisPartial) {}

    /// The queue itself changed (games added, started, finished, cancelled; paused or resumed).
    /// The default sink ignores it.
    fn queue_changed(&self, _snapshot: &QueueSnapshot) {}

    /// Everything the queue still has to do, after every queue change, so the next start can
    /// pick it up again ([`AnalysisQueue::restore`]). The default sink ignores it.
    fn queue_resume(&self, _state: &ResumeState) {}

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
    /// Already-analysed positions, e.g. from the sealed live store, local cache, or an earlier pass.
    pub seed: &'a [PositionEval],
    pub engine_path: Option<&'a Path>,
    /// Maximum pool workers this single game may borrow concurrently (1 during multi-game mass
    /// analysis; up to pool concurrency for a single game with idle workers).
    pub max_engines: usize,
    /// Pass-level position ordering and optional live focus watch channel.
    pub order: AnalysisOrderConfig,
}

/// Positions to re-search for the boundary re-check (see [`Runner::recheck`]).
pub struct RecheckRequest<'a> {
    pub game_id: &'a str,
    pub fens: &'a [String],
    pub depth: u16,
    pub multipv: u16,
    pub max_engines: usize,
    pub engine_path: Option<&'a Path>,
}

/// Runs one game's passes. Real implementation: [`crate::engine::EngineRunner`].
pub trait Runner: Send + Sync {
    fn analyse<'a>(
        &'a self,
        request: AnalyseRequest<'a>,
        progress: mpsc::UnboundedSender<Progress>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<GameEvals, EngineError>>;

    /// Maximum games this runner executes concurrently. Defaults to 1 so single-worker test
    /// doubles keep strictly serial behaviour.
    fn concurrency(&self) -> usize {
        1
    }

    /// The boundary re-check: search each of `fens` at a fixed `depth` with the engine's hash
    /// cleared before every one, sending each finished index on `progress`. A runner that does not
    /// override it re-checks nothing (test doubles), and the queue keeps the stored grades.
    fn recheck<'a>(
        &'a self,
        _request: RecheckRequest<'a>,
        _progress: mpsc::UnboundedSender<usize>,
        _cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<Vec<PositionEval>, EngineError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Stable `(id:version:weights_hash)` fingerprint for the configured engine binary, when known
    /// or lazily probed, so the queue can consult [`crate::local_cache::LocalEvalCache`].
    fn profile_key<'a>(&'a self, _engine_path: Option<&'a Path>) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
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
    /// For the worker to queue a game again.
    sender: mpsc::WeakUnboundedSender<Job>,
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

    fn put_back(&mut self, job: Job) {
        self.buffered.insert(0, job);
    }

    /// The job of one particular game, when it has arrived.
    fn take(&mut self, id: &str) -> Option<Job> {
        while let Ok(job) = self.receiver.try_recv() {
            self.buffered.push(job);
        }
        let index = self.buffered.iter().position(|job| job.id.as_str() == id)?;
        Some(self.buffered.remove(index))
    }

    /// Wait for one more job without starting it. `false` once no more can come.
    async fn receive(&mut self) -> bool {
        match self.receiver.recv().await {
            Some(job) => {
                self.buffered.push(job);
                true
            }
            None => false,
        }
    }
}

/// Whether the queue is held, and which games run all the same.
#[derive(Debug, Clone, Default)]
struct Hold {
    paused: bool,
    let_through: BTreeSet<String>,
    /// The app is closing: no game starts any more.
    closing: bool,
}

/// The queue's pause switch. While it is on, the worker starts no new game and the engine searches
/// no new position; a search already running finishes. A game the user prioritises during the pause
/// is let through, and the pause goes on for all the others.
#[derive(Debug, Clone)]
pub struct PauseGate(Arc<watch::Sender<Hold>>);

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

    fn close(&self) {
        self.0.send_modify(|hold| hold.closing = true);
    }

    fn is_closing(&self) -> bool {
        self.0.borrow().closing
    }

    pub fn is_paused(&self) -> bool {
        self.0.borrow().paused
    }

    /// Run this game although the queue is paused. `false` when the queue is not paused.
    fn let_through(&self, id: &str) -> bool {
        self.0.send_if_modified(|hold| {
            if hold.paused {
                hold.let_through.insert(id.to_string());
            }
            hold.paused
        })
    }

    /// The game is over: if it is queued again it waits like the others.
    fn forget(&self, id: &str) {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GameFingerprint {
    initial_fen: String,
    move_ucis: Vec<String>,
}

pub(crate) fn game_fingerprint(game: &Game) -> GameFingerprint {
    let initial = game.initial_fen.trim();
    GameFingerprint {
        initial_fen: if initial.is_empty() {
            openply_core::START_FEN.to_string()
        } else {
            initial.to_string()
        },
        move_ucis: game.moves.iter().map(|m| m.uci.clone()).collect(),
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
    pause: PauseGate,
    rung_ms: [Option<f64>; 3],
    workers: usize,
    live_evals: BTreeMap<String, LiveGameEvals>,
    focus_senders: BTreeMap<String, watch::Sender<Option<usize>>>,
    pending_focus: BTreeMap<String, usize>,
    /// Games requested again while their cancelled run was still winding down. They are queued
    /// when that run has let go of its slot.
    again: BTreeMap<String, Again>,
    /// What was left to do when the app began to close, less what still finished since.
    left_open: Option<ResumeState>,
    local_cache: Arc<crate::local_cache::LocalEvalCache>,
}

#[derive(Debug, Clone, Copy)]
struct Again {
    target: AnalysisDepth,
    size: Size,
    progressive: bool,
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

    /// The target a queued or running game was requested with.
    pub fn target_of(&self, id: &str) -> Option<AnalysisDepth> {
        self.entries.get(id).map(|entry| entry.target)
    }

    /// The next waiting game to run although the queue is paused, while fewer than `limit` do.
    fn next_let_through(&self, limit: usize) -> Option<String> {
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

    fn any_let_through(&self) -> bool {
        self.active
            .iter()
            .map(String::as_str)
            .chain(self.pending.iter().map(GameId::as_str))
            .any(|id| self.pause.lets_through(id))
    }

    /// Whether another game competes for the engines with the one just started: any other game,
    /// or only the ones let through while the queue is paused.
    fn has_company(&self, id: &str) -> bool {
        let paused = self.paused();
        self.active
            .iter()
            .map(String::as_str)
            .chain(self.pending.iter().map(GameId::as_str))
            .any(|other| other != id && (!paused || self.pause.lets_through(other)))
    }

    fn is_progressive(&self, id: &str) -> bool {
        self.progressive.get(id).copied().unwrap_or(true)
    }

    fn set_workers(&mut self, workers: usize) {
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

    fn set_status(&mut self, id: &str, status: AnalysisPhase) {
        self.statuses.insert(id.to_string(), status);
    }

    fn begin(&mut self, id: &str) {
        self.pending.retain(|pending| pending.as_str() != id);
        if !self.is_active(id) {
            self.active.push(id.to_string());
        }
        self.set_status(id, AnalysisPhase::Running);
    }

    fn finish(&mut self, id: &str, status: AnalysisPhase) {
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
    }

    pub(crate) fn clear_live_evals(&mut self, id: &str) {
        self.live_evals.remove(id);
    }

    fn set_live_evals(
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

    fn update_live_eval(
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
    fn stop(&self, id: &str) {
        if let Some(cancel) = self.cancels.get(id) {
            let _ = cancel.send(true);
        }
    }

    /// A fresh cancel channel for a job that starts over. `None` when the user cancelled it.
    fn restart(&mut self, id: &str) -> Option<watch::Receiver<bool>> {
        if self.status(id) == Some(AnalysisPhase::Cancelled) || self.pause.is_closing() {
            return None;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.cancels.insert(id.to_string(), cancel_tx);
        self.set_status(id, AnalysisPhase::Running);
        Some(cancel_rx)
    }

    /// See [`AnalysisQueue::close`].
    fn close(&mut self) {
        if self.pause.is_closing() {
            return;
        }
        self.left_open = Some(self.resume_state());
        self.pause.close();
        for id in &self.active {
            self.stop(id);
        }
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
        let cancelled = self.cancel_one(id);
        if cancelled {
            self.notify();
        }
        cancelled
    }

    /// Stop every running game and drop every queued one. Returns how many games were stopped.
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

    /// Hold the queue (`true`) or let it run again (`false`). Pausing never loses work: games in
    /// progress resume where they stopped.
    pub fn set_paused(&self, paused: bool) {
        lock(&self.state).pause.set(paused);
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
        }
        self.notify();
    }

    /// The app is closing: start no other game and stop the running ones. Their finished passes
    /// are stored, and all of them stay in the state the next start resumes from.
    pub fn close(&self) {
        lock(&self.state).close();
        self.notify();
    }

    fn cancel_one(&self, id: &str) -> bool {
        let mut state = lock(&self.state);
        let queued = state.pending.iter().any(|pending| pending.as_str() == id);
        let active = state.is_active(id);
        let requested_again = state.again.remove(id);
        if !queued && !active && requested_again.is_none() {
            return false;
        }
        if active && state.status(id) == Some(AnalysisPhase::Cancelled) && requested_again.is_none()
        {
            // Already told to stop; the worker is still winding the search down.
            return false;
        }
        let target = requested_again
            .map(|again| again.target)
            .or_else(|| state.target_of(id));
        if let Some(cancel) = state.cancels.remove(id) {
            let _ = cancel.send(true);
        }
        state.focus_senders.remove(id);
        state.pending_focus.remove(id);
        state.live_evals.remove(id);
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

enum EnqueueResult {
    Queued(watch::Receiver<bool>),
    /// Queued as soon as the game's cancelled run has ended (see [`QueueState::again`]).
    AfterCancel,
    AlreadyQueued,
    AlreadyRunning,
}

fn enqueue_locked(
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
    if state.pending.iter().any(|pending| pending.as_str() == id) {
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
    EnqueueResult::Queued(cancel_rx)
}

/// The worker dispatcher: drains the queue across up to `runner.concurrency()` concurrent games,
/// sharing a two-tier local position cache across all games.
pub struct Worker {
    pub archive: Arc<Mutex<Archive>>,
    pub runner: Box<dyn Runner>,
    pub events: Arc<dyn EventSink>,
    pub settings: Arc<dyn SettingsSource>,
    pub state: Arc<Mutex<QueueState>>,
    pub engine: Arc<EngineState>,
}

/// Owned per-job context shared across concurrent worker tasks.
#[derive(Clone)]
struct Context {
    archive: Arc<Mutex<Archive>>,
    events: Arc<dyn EventSink>,
    settings: Arc<dyn SettingsSource>,
    state: Arc<Mutex<QueueState>>,
    engine: Arc<EngineState>,
    local_cache: Arc<crate::local_cache::LocalEvalCache>,
    /// Weak, so that the worker still ends when the queue is dropped.
    jobs: mpsc::WeakUnboundedSender<Job>,
}

impl Context {
    fn emit(&self, progress: AnalysisProgress) {
        self.events.analysis_progress(&progress);
    }

    /// Tell the UI the queue changed.
    fn notify(&self) {
        let (snapshot, resume) = {
            let state = lock(&self.state);
            (state.snapshot(), state.resume_state())
        };
        self.events.queue_changed(&snapshot);
        self.events.queue_resume(&resume);
    }

    /// Queue a game that was requested again while its cancelled run was winding down.
    fn requeue(&self, id: &str) {
        let (cancel, target) = {
            let mut state = lock(&self.state);
            if state.pause.is_closing() {
                return;
            }
            let Some(again) = state.again.remove(id) else {
                return;
            };
            match enqueue_locked(&mut state, id, again.target, again.size, again.progressive) {
                EnqueueResult::Queued(cancel) => (cancel, again.target),
                // Requested once more since the run ended.
                _ => return,
            }
        };
        self.emit(AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Queued).targeted(target));
        self.notify();
        if let Some(jobs) = self.jobs.upgrade() {
            let _ = jobs.send(Job {
                id: GameId(id.to_string()),
                cancel,
            });
        }
    }

    /// Record the job's final status and free its slot (drops its cancel sender).
    fn status(&self, id: &str, status: AnalysisPhase) {
        lock(&self.state).finish(id, status);
        self.notify();
    }

    fn finish_after_recheck(&self, id: &str, total: usize, target: AnalysisDepth) {
        // Cancellation and releasing the slot must be ordered under the same lock.
        let last = {
            let mut state = lock(&self.state);
            let last = match state.status(id) {
                Some(AnalysisPhase::Cancelled) => AnalysisPhase::Cancelled,
                Some(AnalysisPhase::Partial) => AnalysisPhase::Partial,
                _ => AnalysisPhase::Complete,
            };
            state.finish(id, last);
            last
        };
        self.notify();
        if last == AnalysisPhase::Cancelled {
            self.emit(AnalysisProgress::new(id, 0, total, 0, last).targeted(target));
        }
    }

    /// Record a status reported while the job is still running (after each pass). Must not
    /// finish the job: that would drop the cancel sender, which the engine reads as a
    /// cancellation, so every deeper pass would stop. A pass can already be `Complete` (every
    /// position at depth >= 18) while a deeper pass is still queued.
    fn mark(&self, id: &str, status: AnalysisPhase) {
        lock(&self.state).set_status(id, status);
    }
}

impl Worker {
    /// Drain the queue until every request has been handled.
    pub async fn run(self, jobs: Jobs) {
        let mut jobs = jobs;
        let runner: Arc<dyn Runner> = Arc::from(self.runner);
        let gate = lock(&self.state).pause.clone();
        self.engine.attach_pause(gate.clone());
        // Jobs restored at startup are queued before the engine scan has found anything to run
        // them with. Starting now would fail, and forget, every one of them.
        let mut gate_changes = gate.0.subscribe();
        tokio::select! {
            () = self.engine.discovery_finished() => {}
            _ = gate_changes.wait_for(|hold| hold.closing) => return,
        }
        let local_cache = lock(&self.state).local_cache.clone();
        let context = Context {
            archive: self.archive,
            events: self.events,
            settings: self.settings,
            state: self.state,
            engine: self.engine,
            local_cache,
            jobs: jobs.sender.clone(),
        };

        let mut in_flight: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();
        let mut channel_closed = false;
        let mut receiving = true;

        loop {
            while in_flight.try_join_next().is_some() {}

            let max_workers = runner.concurrency().max(1);
            lock(&context.state).set_workers(max_workers);

            gate_changes.mark_unchanged();
            if gate.is_closing() {
                while in_flight.join_next().await.is_some() {}
                break;
            }
            if gate.is_paused() {
                // Held games keep their place but leave the engine idle, so they do not count
                // against the limit.
                let next = lock(&context.state).next_let_through(max_workers);
                if let Some(job) = next.and_then(|id| jobs.take(&id)) {
                    start_job(&context, &runner, &mut in_flight, job, max_workers);
                    continue;
                }
                // The queue is gone, and with it the way to resume: what the pause holds stays for
                // the next start. Only games let through are finished.
                if !receiving && !lock(&context.state).any_let_through() {
                    break;
                }
                tokio::select! {
                    _ = gate_changes.changed() => {}
                    Some(_) = in_flight.join_next() => {}
                    more = jobs.receive(), if receiving => receiving = more,
                }
                continue;
            }

            if channel_closed {
                if in_flight.is_empty() {
                    break;
                }
                let _ = in_flight.join_next().await;
                continue;
            }

            if in_flight.len() >= max_workers {
                tokio::select! {
                    _ = in_flight.join_next() => {}
                    _ = gate_changes.changed() => {}
                }
                continue;
            }

            let next_job = tokio::select! {
                biased;
                _ = gate_changes.changed() => continue,
                Some(_) = in_flight.join_next() => continue,
                job = jobs.next(&context.state) => job,
            };

            let Some(job) = next_job else {
                channel_closed = true;
                continue;
            };

            if gate.is_paused() {
                jobs.put_back(job);
                continue;
            }

            start_job(&context, &runner, &mut in_flight, job, max_workers);
        }
    }
}

/// Claim a job and run it as a task of its own, so that a game the pause holds halfway never keeps
/// the worker from starting a prioritised one.
fn start_job(
    context: &Context,
    runner: &Arc<dyn Runner>,
    in_flight: &mut tokio::task::JoinSet<()>,
    job: Job,
    max_workers: usize,
) {
    let id = job.id.as_str().to_string();
    let settings = context.settings.settings();
    let (target, progressive, max_engines) = {
        let mut state = lock(&context.state);
        // Cancelled while it waited (and possibly requested again since, which queued a fresh job).
        if *job.cancel.borrow() || state.pause.is_closing() {
            return;
        }
        let target = state.target_of(&id).unwrap_or(settings.analysis_depth);
        let progressive = state.is_progressive(&id);
        state.begin(&id);
        let max_engines = if state.has_company(&id) {
            1
        } else {
            max_workers
        };
        (target, progressive, max_engines)
    };
    let context = context.clone();
    let runner = Arc::clone(runner);
    in_flight.spawn(async move {
        let id = job.id.as_str().to_string();
        handle_job(
            &context,
            runner.as_ref(),
            job,
            settings,
            target,
            progressive,
            max_engines,
        )
        .await;
        context.requeue(&id);
    });
}

/// Everything the progress handler needs to know about the run in flight.
struct Run<'a> {
    game: &'a Game,
    fingerprint: GameFingerprint,
    engine_path: Option<std::path::PathBuf>,
    settings: &'a Settings,
    /// The ladder up to the target.
    ladder: &'a [Pass],
    /// Rungs of the ladder skipped before this run's plan.
    offset: usize,
    /// Passes this run actually executes.
    plan_len: usize,
    total: usize,
    target: AnalysisDepth,
    max_engines: usize,
    check_turning_point: bool,
}

impl Run<'_> {
    /// Depth of the rung `pass` (relative to this run's plan) stands for.
    fn depth_of(&self, pass: usize) -> u16 {
        pass_depth(self.ladder.get(self.offset + pass))
    }

    fn multipv_of(&self, pass: usize) -> u16 {
        self.ladder
            .get(self.offset + pass)
            .map_or(1, |pass| pass.multipv)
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

/// Throttles `analysis-partial` notifications during Pass 0.
#[derive(Default)]
struct PartialThrottle {
    last_emit_at: Option<Instant>,
    last_emit_count: usize,
}

/// Why a pass could not be stored.
enum StoreError {
    /// The game's moves changed in the archive while the job ran.
    GameChanged,
    Failed(String),
}

/// Run one job, starting over when the game itself changed underneath it (an account sync or a
/// watched PGN completed a truncated copy): results for the old moves are never stored.
async fn handle_job(
    context: &Context,
    runner: &dyn Runner,
    mut job: Job,
    settings: Settings,
    target: AnalysisDepth,
    progressive: bool,
    max_engines: usize,
) {
    let id = job.id.as_str().to_string();
    loop {
        let cancel = job.cancel.clone();
        let attempt = Job {
            id: job.id.clone(),
            cancel,
        };
        let changed = run_job(
            context,
            runner,
            attempt,
            &settings,
            target,
            progressive,
            max_engines,
        )
        .await;
        if !changed {
            return;
        }
        tracing::info!(game = %id, "the game changed during its analysis; starting over");
        let restarted = lock(&context.state).restart(&id);
        match restarted {
            Some(cancel) => job.cancel = cancel,
            None => {
                report_cancelled(context, &id, 0, target);
                return;
            }
        }
    }
}

/// One attempt at a job. `true` when the game changed meanwhile and the job has to start over;
/// otherwise the job is finished and its final status reported.
async fn run_job(
    context: &Context,
    runner: &dyn Runner,
    mut job: Job,
    settings: &Settings,
    target: AnalysisDepth,
    progressive: bool,
    max_engines: usize,
) -> bool {
    let id = job.id.as_str().to_string();

    let loaded = {
        let archive = lock(&context.archive);
        archive.get_game(&job.id)
    };
    let game = match loaded {
        Ok(Some(game)) => game,
        Ok(None) => {
            report_failure(context, &id, &format!("game not found: {id}"), Some(target));
            return false;
        }
        Err(error) => {
            report_failure(
                context,
                &id,
                &format!("archive error: {error}"),
                Some(target),
            );
            return false;
        }
    };

    let fens = match game_positions(&game) {
        Ok(fens) => fens,
        Err(error) => {
            report_failure(context, &id, &error.to_string(), Some(target));
            return false;
        }
    };
    let total = fens.len();
    let fingerprint = game_fingerprint(&game);
    let ladder = settings.passes_to(target);
    let engine_path = context.engine.chosen();
    let mut partial_throttle = PartialThrottle::default();

    let seed = {
        // Resolve the active engine profile key first so stored evaluations made with other engine
        // options (Syzygy, evaluation-affecting UCI options) are not silently mixed in.
        let min_depth = if progressive {
            ladder
                .first()
                .map(|pass| pass_depth(Some(pass)))
                .unwrap_or(0)
        } else {
            ladder
                .last()
                .map(|pass| pass_depth(Some(pass)))
                .unwrap_or(0)
        };
        let min_multipv = ladder.iter().map(|pass| pass.multipv).max().unwrap_or(1);
        let profile_key = if min_depth > 0 {
            runner.profile_key(engine_path.as_deref()).await
        } else {
            None
        };
        if *job.cancel.borrow() {
            report_cancelled(context, &id, total, target);
            return false;
        }

        let read = {
            let archive = lock(&context.archive);
            // A PGN edit that changed the moves keeps the evaluations of every position the game
            // still reaches (the unchanged prefix and transpositions): only the rest is searched.
            archive
                .get_evals(&game.id, None)
                .and_then(|stored| Ok((stored, archive.get_retained_evals(&game.id)?)))
        };
        let stored = match read {
            Ok((stored, retained)) => {
                // Only the options count. A newer engine version keeps the stored evaluations, so a
                // regrade after an engine update does not search the whole library again.
                let stored_matches = stored.as_ref().is_none_or(|evals| {
                    profile_key.as_deref().is_none_or(|current| {
                        eval_fingerprint_of(&evals.profile.weights_hash)
                            == eval_fingerprint_of(current)
                    })
                });
                let stored = if stored_matches {
                    stored.map(|stored| stored.positions).unwrap_or_default()
                } else {
                    Vec::new()
                };
                crate::cloud::merge_seed(stored, retained)
            }
            // Not "nothing stored": a run from scratch would overwrite what could not be read.
            Err(error) => {
                report_failure(
                    context,
                    &id,
                    &format!("archive error: {error}"),
                    Some(target),
                );
                return false;
            }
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
        let cloud = tokio::select! {
            biased;
            _ = job.cancel.wait_for(|cancelled| *cancelled) => {
                report_cancelled(context, &id, total, target);
                return false;
            }
            seeds = crate::cloud::seed_for_game_with_positions(
                &context.archive,
                &game,
                &fens,
                &stored,
                settings,
            ) => seeds,
        };
        if *job.cancel.borrow() {
            report_cancelled(context, &id, total, target);
            return false;
        }
        let mut merged = crate::cloud::merge_seed(stored, cloud);

        let initial_slots = seed_slots(&fens, &merged);
        let mut evaluated =
            lock(&context.state).set_live_evals(&id, fingerprint.clone(), initial_slots);
        if evaluated > 0 {
            context.events.analysis_partial(&AnalysisPartial {
                game_id: id.clone(),
                evaluated,
                total,
            });
            partial_throttle.last_emit_at = Some(Instant::now());
            partial_throttle.last_emit_count = evaluated;
        }

        // Reuse local evaluations already computed for this engine profile across previous games.
        if let Some(profile_key) = profile_key {
            context
                .local_cache
                .set_profile_key(engine_path.as_deref(), profile_key.clone());
            context
                .engine
                .set_cached_profile_key(engine_path.clone(), profile_key.clone());
            let cached = context.local_cache.lookup(
                &context.archive,
                &profile_key,
                &fens,
                min_depth,
                min_multipv,
            );
            if !cached.is_empty() {
                merged = crate::cloud::merge_seed(merged, cached);
                let slots = seed_slots(&fens, &merged);
                let next_evaluated =
                    lock(&context.state).set_live_evals(&id, fingerprint.clone(), slots);
                if next_evaluated > evaluated {
                    evaluated = next_evaluated;
                    context.events.analysis_partial(&AnalysisPartial {
                        game_id: id.clone(),
                        evaluated,
                        total,
                    });
                    partial_throttle.last_emit_at = Some(Instant::now());
                    partial_throttle.last_emit_count = evaluated;
                }
            }
        }
        merged
    };

    // Only the rungs the stored/cached evals do not cover yet, and never past the target.
    // Batch jobs skip intermediate preview rungs and jump straight to the target rung.
    let first = first_missing_pass(&fens, &ladder, &seed);
    let (offset, plan): (usize, Vec<Pass>) = if first >= ladder.len() {
        (ladder.len(), Vec::new())
    } else if progressive {
        (first, ladder[first..].to_vec())
    } else {
        let last_rung = ladder.len() - 1;
        (last_rung, vec![ladder[last_rung].clone()])
    };
    lock(&context.state).set_plan(&id, total, offset);

    if plan.is_empty() {
        let seed_depth = seed
            .iter()
            .filter(|position| !position.lines.is_empty())
            .map(|position| position.depth)
            .min()
            .unwrap_or(0);
        let read = {
            let archive = lock(&context.archive);
            archive.get_analysis(&game.id, None).and_then(|stored| {
                let stored = stored.filter(|stored| stored.depth >= seed_depth);
                // Older rules than the app's: grade the stored evals again. An analysis without
                // its evals goes on below, where the seed that covers the target is graded and
                // stored.
                let stale = stored.as_ref().filter(|stored| {
                    stored.grading.rules_version != openply_analysis::RULES_VERSION
                });
                let old_evals = match stale {
                    Some(stored) => archive.get_evals(&game.id, Some(&stored.profile.id))?,
                    None => None,
                };
                let stale = stale.is_some();
                Ok((stored, stale, old_evals))
            })
        };
        let (stored, stale, old_evals) = match read {
            Ok(read) => read,
            Err(error) => {
                lock(&context.state).clear_live_evals(&id);
                report_failure(
                    context,
                    &id,
                    &format!("archive error: {error}"),
                    Some(target),
                );
                return false;
            }
        };
        if let Some(stored) = stored.filter(|_| !stale || old_evals.is_some()) {
            // Already at least as deep as asked: nothing to search.
            if let Some(evals) = old_evals {
                match store_pass(context, &game, settings, &evals, stored.depth).await {
                    Ok(()) => {}
                    Err(StoreError::GameChanged) => {
                        lock(&context.state).clear_live_evals(&id);
                        return true;
                    }
                    Err(StoreError::Failed(error)) => {
                        lock(&context.state).clear_live_evals(&id);
                        report_failure(context, &id, &error, Some(target));
                        return false;
                    }
                }
            }
            lock(&context.state).clear_live_evals(&id);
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
            return false;
        }
    }

    struct FocusGuard {
        state: Arc<Mutex<QueueState>>,
        id: String,
    }
    impl Drop for FocusGuard {
        fn drop(&mut self) {
            lock(&self.state).focus_senders.remove(&self.id);
        }
    }
    let (initial_focus, focus_rx) = {
        let mut state = lock(&context.state);
        let focus = state.pending_focus.get(&id).copied();
        let (focus_tx, focus_rx) = watch::channel(focus);
        state.focus_senders.insert(id.clone(), focus_tx);
        (focus, focus_rx)
    };
    let _focus_guard = FocusGuard {
        state: Arc::clone(&context.state),
        id: id.clone(),
    };
    let order = if offset == 0 && !plan.is_empty() {
        AnalysisOrderConfig {
            first_pass: match initial_focus {
                Some(focus_ply) => PassOrder::FocusFirst { focus_ply },
                None => PassOrder::Forward,
            },
            subsequent_passes: PassOrder::Reverse,
            focus: Some(focus_rx),
        }
    } else {
        AnalysisOrderConfig {
            first_pass: PassOrder::Reverse,
            subsequent_passes: PassOrder::Reverse,
            focus: None,
        }
    };

    context.notify();
    context.emit(
        AnalysisProgress::new(&id, offset, total, 0, AnalysisPhase::Running).targeted(target),
    );

    let run = Run {
        game: &game,
        fingerprint,
        engine_path: engine_path.clone(),
        settings,
        ladder: &ladder,
        offset,
        plan_len: plan.len(),
        max_engines,
        check_turning_point: progressive
            && matches!(target, AnalysisDepth::Deep | AnalysisDepth::Maximum),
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
        max_engines,
        order,
    };
    let recheck_cancel = job.cancel.clone();
    let analyse = runner.analyse(request, progress_tx, job.cancel);
    tokio::pin!(analyse);

    let mut drained = false;
    // A pass that could not be stored ends the job: stop the engine, but keep the slot until the
    // runner has let go of it.
    let mut failure: Option<StoreError> = None;
    let outcome = loop {
        tokio::select! {
            message = progress_rx.recv(), if !drained => {
                match message {
                    Some(_) if failure.is_some() => {}
                    Some(progress) => {
                        failure = on_progress(context, &run, &mut pace, &mut partial_throttle, progress).await.err();
                        if failure.is_some() {
                            lock(&context.state).stop(&id);
                        }
                    }
                    // The runner dropped its sender: stop polling it and wait for the result.
                    None => drained = true,
                }
            }
            result = &mut analyse => break result,
        }
    };

    // Anything the runner sent before returning is still queued: grade it in order.
    while failure.is_none()
        && let Ok(progress) = progress_rx.try_recv()
    {
        failure = on_progress(context, &run, &mut pace, &mut partial_throttle, progress)
            .await
            .err();
    }
    match failure {
        Some(StoreError::GameChanged) => {
            lock(&context.state).clear_live_evals(&id);
            return true;
        }
        Some(StoreError::Failed(error)) => {
            lock(&context.state).clear_live_evals(&id);
            report_failure(context, &id, &error, Some(target));
            return false;
        }
        None => {}
    }

    match outcome {
        Ok(evals) => {
            if plan.is_empty() {
                // Nothing left to search (the seed already covers the target) but nothing stored
                // yet either: store whatever the runner produced.
                let depth = stored_depth(&evals);
                match store_pass(context, &game, settings, &evals, depth).await {
                    Ok(()) => {}
                    Err(StoreError::GameChanged) => {
                        lock(&context.state).clear_live_evals(&id);
                        return true;
                    }
                    Err(StoreError::Failed(error)) => {
                        lock(&context.state).clear_live_evals(&id);
                        report_failure(context, &id, &error, Some(target));
                        return false;
                    }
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
                // Grades the last pass left on a loss-band boundary get one cold, deeper look
                // before the job lets go of its slot. Best effort: the passes are stored.
                let changed = recheck_boundaries(
                    context,
                    runner,
                    &run,
                    evals,
                    engine_path.as_deref(),
                    recheck_cancel,
                )
                .await;
                if changed {
                    return true;
                }
                // Each pass already announced its status (`mark`); now free the slot with the
                // last one so the queue moves on.
                context.finish_after_recheck(&id, total, target);
            }
            tracing::info!(game = %id, passes = plan.len(), ?target, "analysis finished");
        }
        Err(EngineError::Cancelled) => {
            lock(&context.state).clear_live_evals(&id);
            tracing::info!(game = %id, "analysis cancelled");
            report_cancelled(context, &id, total, target);
        }
        Err(error) => {
            lock(&context.state).clear_live_evals(&id);
            report_failure(context, &id, &error.to_string(), Some(target));
        }
    }
    false
}

async fn on_progress(
    context: &Context,
    run: &Run<'_>,
    pace: &mut Pace,
    partial_throttle: &mut PartialThrottle,
    progress: Progress,
) -> Result<(), StoreError> {
    let id = run.game.id.as_str().to_string();
    match progress {
        Progress::Position { pass, index, .. } => {
            let now = Instant::now();
            if let Some(last) = pace.last.replace(now)
                && index > 0
            {
                let ms = now.duration_since(last).as_secs_f64() * 1000.0;
                if ms >= MIN_SEARCH_MS {
                    lock(&context.state).record_rung(run.offset + pass, ms);
                }
            }
            let mut event = run.event(pass, AnalysisPhase::Running, run.depth_of(pass));
            event.index = Some(index);
            context.emit(event);
        }
        Progress::Eval { pass, index, eval } => {
            if run.offset + pass == 0
                && let Some(evaluated) =
                    lock(&context.state).update_live_eval(&id, &run.fingerprint, index, eval)
            {
                let newly_evaluated = evaluated.saturating_sub(partial_throttle.last_emit_count);
                let elapsed_ok = partial_throttle
                    .last_emit_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(400));
                if newly_evaluated >= 4 && elapsed_ok {
                    context.events.analysis_partial(&AnalysisPartial {
                        game_id: id,
                        evaluated,
                        total: run.total,
                    });
                    partial_throttle.last_emit_at = Some(Instant::now());
                    partial_throttle.last_emit_count = evaluated;
                }
            }
        }
        Progress::PassDone {
            pass,
            evals,
            searched,
        } => {
            pace.last = None;
            let depth = stored_depth(&evals);
            let multipv = run.multipv_of(pass);
            let profile_key = crate::local_cache::profile_cache_key(&evals.profile);
            context
                .local_cache
                .set_profile_key(run.engine_path.as_deref(), profile_key.clone());
            context
                .engine
                .set_cached_profile_key(run.engine_path.clone(), profile_key.clone());
            context.local_cache.record(
                &context.archive,
                &profile_key,
                &evals.positions,
                searched,
                multipv,
            );
            store_pass(context, run.game, run.settings, &evals, depth).await?;
            let complete = pass + 1 >= run.plan_len;
            let status = if complete {
                AnalysisPhase::Complete
            } else {
                AnalysisPhase::Partial
            };
            context.mark(&id, status);
            context.emit(run.event(pass, status, depth));
        }
    }
    Ok(())
}

/// The boundary re-check after a run's last pass: re-search the positions behind any grade within
/// the boundary margin of a cutoff, deeper and with a cleared hash, then grade and store again.
/// Never fails the job: on an error or a cancel the last pass's stored grades stand. `true` when
/// the game changed meanwhile, which makes those grades obsolete too.
async fn recheck_boundaries(
    context: &Context,
    runner: &dyn Runner,
    run: &Run<'_>,
    mut evals: GameEvals,
    engine_path: Option<&Path>,
    cancel: watch::Receiver<bool>,
) -> bool {
    let Some(last_pass) = run.plan_len.checked_sub(1) else {
        return false;
    };
    let base = run.depth_of(last_pass);
    if base == 0 {
        return false;
    }
    let depth = base + BOUNDARY_RECHECK_EXTRA_DEPTH;
    let multipv = run.multipv_of(last_pass);
    let read = lock(&context.archive).get_analysis(&run.game.id, None);
    let analysis = match read {
        Ok(Some(analysis)) => analysis,
        Ok(None) => return false,
        Err(error) => {
            tracing::warn!(game = %run.game.id.as_str(), %error, "no boundary re-check: the analysis could not be read");
            return false;
        }
    };
    let indices = recheck_indices(&analysis, &evals, depth, run.check_turning_point);
    if indices.is_empty() {
        return false;
    }
    let id = run.game.id.as_str().to_string();
    let fens: Vec<String> = indices
        .iter()
        .map(|&index| evals.positions[index].fen.clone())
        .collect();
    tracing::info!(game = %id, positions = fens.len(), depth, "re-checking boundary grades");
    let mut event = run.event(last_pass, AnalysisPhase::Running, depth);
    event.index = Some(0);
    context.emit(event);

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<usize>();
    let request = RecheckRequest {
        game_id: run.game.id.as_str(),
        fens: &fens,
        max_engines: run.max_engines,
        depth,
        multipv,
        engine_path,
    };
    let recheck = runner.recheck(request, progress_tx, cancel);
    tokio::pin!(recheck);
    let count = fens.len();
    let report = |done: usize| {
        // Spread the re-check over the game's position count so the UI's percentage reads right.
        let mut event = run.event(last_pass, AnalysisPhase::Running, depth);
        event.index = Some(((done + 1) * run.total / count).saturating_sub(1));
        context.emit(event);
    };
    let mut drained = false;
    let outcome = loop {
        tokio::select! {
            message = progress_rx.recv(), if !drained => match message {
                Some(done) => report(done),
                None => drained = true,
            },
            result = &mut recheck => break result,
        }
    };
    while let Ok(done) = progress_rx.try_recv() {
        report(done);
    }

    let rechecked = match outcome {
        Ok(rechecked) if rechecked.len() == indices.len() => rechecked,
        Ok(_) => return false,
        Err(EngineError::Cancelled) => {
            tracing::info!(game = %id, "boundary re-check cancelled; the last pass stands");
            return false;
        }
        Err(error) => {
            tracing::warn!(game = %id, %error, "boundary re-check failed; the last pass stands");
            return false;
        }
    };
    for (&index, mut eval) in indices.iter().zip(rechecked) {
        eval.fen = evals.positions[index].fen.clone();
        evals.positions[index] = eval;
    }
    let profile_key = crate::local_cache::profile_cache_key(&evals.profile);
    context.local_cache.record(
        &context.archive,
        &profile_key,
        &evals.positions,
        indices,
        multipv,
    );
    let stored = stored_depth(&evals);
    match store_pass(context, run.game, run.settings, &evals, stored).await {
        Ok(()) => context.emit(run.event(last_pass, AnalysisPhase::Complete, stored)),
        Err(StoreError::GameChanged) => return true,
        Err(StoreError::Failed(error)) => {
            tracing::warn!(game = %id, %error, "could not store the boundary re-check");
        }
    }
    false
}

/// Grade one pass on the blocking pool and store evals + analysis in a single SQLite transaction,
/// unless the archived game no longer has the moves that were analysed.
async fn store_pass(
    context: &Context,
    game: &Game,
    settings: &Settings,
    evals: &GameEvals,
    depth: u16,
) -> Result<(), StoreError> {
    let options = GradeOptions {
        accuracy_method: settings.accuracy_method,
        turning_points: settings.turning_point_layer,
        boundary_margin_ep: settings.boundary_margin_ep(),
    };
    let game_cloned = game.clone();
    let evals_cloned = evals.clone();
    let archive = Arc::clone(&context.archive);
    let id = game.id.as_str().to_string();
    let result = tokio::task::spawn_blocking(move || {
        let analysis = grade_game(
            &game_cloned,
            &evals_cloned,
            &crate::commands::grade_context(&game_cloned),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| StoreError::Failed(format!("grading failed at depth {depth}: {error}")))?;
        match lock(&archive).put_game_analysis(&game_cloned, &evals_cloned, Some(&analysis)) {
            Ok(true) => Ok(()),
            Ok(false) => Err(StoreError::GameChanged),
            Err(error) => Err(StoreError::Failed(format!(
                "could not store the analysis: {error}"
            ))),
        }
    })
    .await
    .map_err(|error| StoreError::Failed(format!("grading task failed: {error}")))?;
    if result.is_ok() {
        lock(&context.state).clear_live_evals(&id);
    }
    result
}

fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

fn count_evaluated(positions: &[Option<PositionEval>]) -> usize {
    positions
        .iter()
        .filter(|pos| pos.as_ref().is_some_and(|e| !e.lines.is_empty()))
        .count()
}

fn seed_slots(fens: &[String], seed: &[PositionEval]) -> Vec<Option<PositionEval>> {
    let mut by_fen: HashMap<String, PositionEval> = HashMap::with_capacity(seed.len());
    let mut by_epd: HashMap<String, PositionEval> = HashMap::with_capacity(seed.len());
    for eval in seed {
        if eval.lines.is_empty() {
            continue;
        }
        let exact = eval.fen.trim().to_string();
        if by_fen.get(&exact).is_none_or(|cur| eval.depth >= cur.depth) {
            by_fen.insert(exact, eval.clone());
        }
        let key = epd4(&eval.fen);
        if by_epd.get(&key).is_none_or(|cur| eval.depth >= cur.depth) {
            by_epd.insert(key, eval.clone());
        }
    }
    fens.iter()
        .map(|fen| {
            by_fen.get(fen.trim()).cloned().or_else(|| {
                let mut found = by_epd.get(&epd4(fen))?.clone();
                found.fen = fen.clone();
                Some(found)
            })
        })
        .collect()
}

fn report_cancelled(context: &Context, id: &str, total: usize, target: AnalysisDepth) {
    context.status(id, AnalysisPhase::Cancelled);
    context.emit(AnalysisProgress::new(id, 0, total, 0, AnalysisPhase::Cancelled).targeted(target));
}

fn report_failure(context: &Context, id: &str, message: &str, target: Option<AnalysisDepth>) {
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
        partials: Mutex<Vec<AnalysisPartial>>,
        snapshots: Mutex<Vec<QueueSnapshot>>,
        resumes: Mutex<Vec<ResumeState>>,
    }

    impl Sink {
        fn events(&self) -> Vec<AnalysisProgress> {
            lock(&self.events).clone()
        }

        fn partials(&self) -> Vec<AnalysisPartial> {
            lock(&self.partials).clone()
        }

        fn snapshots(&self) -> Vec<QueueSnapshot> {
            lock(&self.snapshots).clone()
        }
    }

    impl EventSink for Sink {
        fn analysis_progress(&self, progress: &AnalysisProgress) {
            lock(&self.events).push(progress.clone());
        }

        fn analysis_partial(&self, partial: &AnalysisPartial) {
            lock(&self.partials).push(partial.clone());
        }

        fn queue_changed(&self, snapshot: &QueueSnapshot) {
            lock(&self.snapshots).push(snapshot.clone());
        }

        fn queue_resume(&self, state: &ResumeState) {
            lock(&self.resumes).push(state.clone());
        }
    }

    fn resume_job(id: &str, target: AnalysisDepth, progressive: bool) -> ResumeJob {
        ResumeJob {
            id: id.to_string(),
            target,
            progressive,
        }
    }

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

    struct FixedSettings(Settings);

    impl SettingsSource for FixedSettings {
        fn settings(&self) -> Settings {
            self.0.clone()
        }
    }

    /// What the fake runner was asked to do, one entry per game it ran.
    #[derive(Default)]
    struct RunLog {
        before_profile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        before_pass_done: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        calls: AtomicUsize,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        passes: Mutex<Vec<Vec<Pass>>>,
        seeds: Mutex<Vec<usize>>,
        games: Mutex<Vec<String>>,
        engine_paths: Mutex<Vec<Option<std::path::PathBuf>>>,
        max_engines: Mutex<Vec<usize>>,
    }

    /// Emits one `Position` per position and a `PassDone` per pass, at the depths the request's
    /// plan asks for - the real ladder's events without an engine. `delay` gives a test a window
    /// to cancel mid-run.
    struct FakeRunner {
        delay: Option<Duration>,
        workers: usize,
        profile_key: Option<String>,
        log: Arc<RunLog>,
    }

    impl FakeRunner {
        fn new(delay: Option<Duration>) -> (FakeRunner, Arc<RunLog>) {
            Self::with_workers(delay, 1, None)
        }

        fn with_workers(
            delay: Option<Duration>,
            workers: usize,
            profile_key: Option<String>,
        ) -> (FakeRunner, Arc<RunLog>) {
            let log = Arc::new(RunLog::default());
            (
                FakeRunner {
                    delay,
                    workers: workers.max(1),
                    profile_key,
                    log: log.clone(),
                },
                log,
            )
        }
    }

    impl Runner for FakeRunner {
        fn concurrency(&self) -> usize {
            self.workers
        }

        fn profile_key<'a>(
            &'a self,
            _engine_path: Option<&'a Path>,
        ) -> BoxFuture<'a, Option<String>> {
            let key = self.profile_key.clone();
            Box::pin(async move {
                if let Some(hook) = lock(&self.log.before_profile).take() {
                    hook();
                }
                key
            })
        }

        fn analyse<'a>(
            &'a self,
            request: AnalyseRequest<'a>,
            progress: mpsc::UnboundedSender<Progress>,
            cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async move {
                let now_in_flight = self.log.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                self.log
                    .max_in_flight
                    .fetch_max(now_in_flight, Ordering::SeqCst);
                struct Guard<'b>(&'b AtomicUsize);
                impl Drop for Guard<'_> {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _guard = Guard(&self.log.in_flight);

                self.log.calls.fetch_add(1, Ordering::SeqCst);
                lock(&self.log.passes).push(request.passes.to_vec());
                lock(&self.log.seeds).push(request.seed.len());
                lock(&self.log.games).push(request.game.id.as_str().to_string());
                lock(&self.log.engine_paths).push(request.engine_path.map(Path::to_path_buf));
                lock(&self.log.max_engines).push(request.max_engines);
                let total = request.game.moves.len() + 1;
                let mut evals = if request.passes.is_empty() {
                    // Mirror real `analyse_game_with`: keep every game position in order, reusing
                    // seeds where present and leaving terminal gaps with empty lines.
                    let fens = game_positions(request.game).unwrap_or_default();
                    let positions = fens
                        .into_iter()
                        .map(|fen| {
                            request
                                .seed
                                .iter()
                                .rev()
                                .find(|e| e.fen == fen)
                                .cloned()
                                .unwrap_or(PositionEval {
                                    fen,
                                    depth: 0,
                                    lines: Vec::new(),
                                    source: None,
                                })
                        })
                        .collect();
                    GameEvals {
                        game_id: request.game.id.clone(),
                        profile: testing::profile(),
                        positions,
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
                    if let Some(hook) = lock(&self.log.before_pass_done).take() {
                        hook();
                    }
                    let _ = progress.send(Progress::PassDone {
                        pass: pass_index,
                        searched: (0..total).collect(),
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
                let next = game.moves.get(index).map(|record| record.uci.clone());
                // A truncated copy of the fixture stops before 2... Qh4#, still a live position.
                let next = next.or_else(|| (game.moves.len() == 3).then(|| "d8h4".to_string()));
                let terminal = next.is_none();
                let lines = if let Some(uci) = next {
                    vec![Line {
                        uci: uci.clone(),
                        score: Score::Cp(25),
                        pv: vec![uci],
                        depth,
                        nodes: None,
                    }]
                } else {
                    Vec::new()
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
    #[test]
    fn a_boundary_grade_rechecks_both_sides_of_the_move_unless_already_deep() {
        let game = testing::game();
        let mut evals = deep_evals(&game, 18);
        let mut analysis = testing::grade(&game, &evals);
        let on_edge = openply_core::GradeBoundary {
            loss: 0.046,
            cutoff: 0.05,
            below: openply_core::MoveClass::Good,
            above: openply_core::MoveClass::Inaccuracy,
        };
        for ply in &mut analysis.plies {
            ply.boundary = None;
        }
        analysis.plies[1].boundary = Some(on_edge);
        // Ply 2 reads position 1 (before) and position 2 (after).
        assert_eq!(recheck_indices(&analysis, &evals, 24, false), vec![1, 2]);
        // A cloud eval already past the re-check depth is not searched again.
        evals.positions[1].depth = 27;
        assert_eq!(recheck_indices(&analysis, &evals, 24, false), vec![2]);
        analysis.plies[1].boundary = None;
        assert!(recheck_indices(&analysis, &evals, 24, false).is_empty());
    }

    #[test]
    fn only_the_largest_turning_point_gets_extra_work() {
        let game = testing::game();
        let mut evals = deep_evals(&game, 18);
        let mut analysis = testing::grade(&game, &evals);
        for ply in &mut analysis.plies {
            ply.boundary = None;
            ply.turning_point = false;
        }
        analysis.plies[0].turning_point = true;
        analysis.plies[0].ep_loss = 0.3;
        analysis.plies[1].turning_point = true;
        analysis.plies[1].ep_loss = 0.6;
        assert!(recheck_indices(&analysis, &evals, 24, false).is_empty());
        assert_eq!(recheck_indices(&analysis, &evals, 24, true), vec![1, 2]);
        evals.positions[1].depth = 24;
        evals.positions[2].lines.clear();
        assert!(recheck_indices(&analysis, &evals, 24, true).is_empty());
    }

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
            // Slow machines need seconds for a long game: this only decides when to give up.
            for _ in 0..4000 {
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

    /// After a PGN edit changes a move, the next run is seeded with the evaluations of the
    /// unchanged prefix that the edit kept, and storing it clears them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_after_a_move_edit_is_seeded_with_the_kept_prefix() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        harness.queue.request(&id, Deep);
        wait_for_n(AnalysisPhase::Complete, 1, &harness.sink).await;
        harness.idle().await;

        // 1...e5 was really 1...e6 (still mate on h4): one ply (two positions) is unchanged.
        let edit = {
            let archive = lock(&harness.archive);
            let stored = archive.get_game(&harness.game.id).unwrap().unwrap();
            let edited =
                openply_import::pgn::edit_game_pgn(&stored, "1. f3 e6 2. g4 Qh4# 0-1", 1).unwrap();
            archive
                .save_game_pgn_with_outcome(&stored, &edited)
                .unwrap()
        };
        assert!(edit.invalidated);
        assert_eq!(edit.preserved_plies, 1);
        assert_eq!(edit.retained_positions, 2);

        assert_eq!(harness.queue.request(&id, Deep), RequestOutcome::Queued);
        wait_for_n(AnalysisPhase::Complete, 2, &harness.sink).await;
        harness.idle().await;
        assert_eq!(
            lock(&harness.log.seeds)[1],
            2,
            "the kept prefix seeds the run after the edit"
        );
        let archive = lock(&harness.archive);
        assert!(
            archive
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .is_some()
        );
        assert!(
            archive
                .get_retained_evals(&harness.game.id)
                .unwrap()
                .is_empty()
        );
    }

    /// A failed read is not "nothing stored": a run from scratch would replace the stored record.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unreadable_stored_results_fail_the_job_and_stay_as_they_are() {
        for table in ["evals", "analyses"] {
            let harness = harness_analysed(Settings::default(), None);
            let path = harness._dir.path().join("openply.sqlite");
            testing::damage_records(&path, table);
            // The stored depth already satisfies a fast request, so the analysis is read too.
            harness.queue.request(&harness.id(), Fast);
            wait_for(AnalysisPhase::Failed, &harness.sink).await;
            harness.idle().await;
            assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0, "{table}");
            let kept: String = rusqlite::Connection::open(&path)
                .unwrap()
                .query_row(&format!("SELECT json FROM {table}"), [], |row| row.get(0))
                .unwrap();
            assert_eq!(kept, "{", "{table}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unreadable_kept_evaluations_fail_the_job() {
        let harness = harness_analysed(Settings::default(), None);
        {
            let archive = lock(&harness.archive);
            let stored = archive.get_game(&harness.game.id).unwrap().unwrap();
            let edited =
                openply_import::pgn::edit_game_pgn(&stored, "1. f3 e6 2. g4 Qh4# 0-1", 1).unwrap();
            archive
                .save_game_pgn_with_outcome(&stored, &edited)
                .unwrap();
        }
        testing::damage_records(
            &harness._dir.path().join("openply.sqlite"),
            "retained_evals",
        );
        harness.queue.request(&harness.id(), Deep);
        wait_for(AnalysisPhase::Failed, &harness.sink).await;
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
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
    async fn asking_again_after_a_rules_change_regrades_without_a_search() {
        let harness = harness_analysed(Settings::default(), None);
        let current = {
            let archive = lock(&harness.archive);
            let current = archive
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .unwrap();
            let mut old = current.clone();
            old.grading.rules_version = "openply-grading-1".to_string();
            old.plies[0].class = openply_core::MoveClass::Brilliant;
            archive.put_analysis(&old).unwrap();
            current
        };
        harness.queue.request(&harness.id(), Fast);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .unwrap();
        assert_eq!(stored.grading, current.grading);
        assert_eq!(stored.plies, current.plies);
        assert_eq!(stored.depth, current.depth);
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
    async fn jobs_wait_for_the_startup_engine_scan() {
        let harness_dir = tempfile::tempdir().expect("temp dir");
        let archive = Archive::open(&harness_dir.path().join("openply.sqlite")).expect("archive");
        let game = testing::game();
        archive.upsert_game(&game).expect("store game");
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        // Restored before the worker exists, as at startup.
        let saved = ResumeState {
            paused: false,
            jobs: vec![resume_job(game.id.as_str(), AnalysisDepth::Fast, true)],
        };
        assert_eq!(queue.restore(&saved), 1);
        let (runner, log) = FakeRunner::new(None);
        let engine = Arc::new(EngineState::new());
        let scan = engine.begin_discovery();
        tokio::spawn(
            Worker {
                archive: Arc::new(Mutex::new(archive)),
                runner: Box::new(runner),
                events: sink.clone(),
                settings: Arc::new(FixedSettings(Settings::default())),
                state: state.clone(),
                engine: engine.clone(),
            }
            .run(jobs),
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            log.calls.load(Ordering::SeqCst),
            0,
            "no engine is known yet"
        );
        assert_eq!(
            lock(&state).resume_state(),
            saved,
            "the work is still saved"
        );

        let path = std::path::PathBuf::from("/opt/stockfish");
        engine.choose(Some(path.clone()));
        drop(scan);
        wait_for(AnalysisPhase::Complete, &sink).await;
        assert_eq!(*lock(&log.engine_paths), vec![Some(path)]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_completed_by_an_import_mid_run_is_analysed_again_from_its_new_moves() {
        let h = harness(Settings::default(), Some(Duration::from_millis(15)));
        let mut cut = h.game.clone();
        cut.id = GameId("chesscom:42".into());
        cut.alternate_ids = Vec::new();
        cut.external_id = Some("42".into());
        cut.url = None;
        let mut full = cut.clone();
        cut.moves.truncate(3);
        cut.pgn = "[Event \"Test\"]\n\n1. f3 e5 2. g4 0-1\n".into();
        full.updated_at += 1;
        lock(&h.archive).upsert_game(&cut).expect("store cut game");

        h.queue.request(cut.id.as_str(), AnalysisDepth::Fast);
        wait_for(AnalysisPhase::Running, &h.sink).await;
        lock(&h.archive).upsert_game(&full).expect("complete it");
        h.idle().await;

        assert_eq!(h.log.calls.load(Ordering::SeqCst), 2, "started over");
        let archive = lock(&h.archive);
        let stored = archive.get_game(&cut.id).unwrap().unwrap();
        assert_eq!(stored.moves.len(), 4, "the import completed the game");
        let evals = archive.get_evals(&cut.id, None).unwrap().unwrap();
        assert_eq!(evals.positions.len(), 5);
        let analysis = archive.get_analysis(&cut.id, None).unwrap().unwrap();
        assert_eq!(analysis.plies.len(), 4);
        drop(archive);
        assert_eq!(
            lock(&h.state).status(cut.id.as_str()),
            Some(AnalysisPhase::Complete)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pass_that_cannot_be_stored_fails_the_job_once() {
        let h = harness(Settings::default(), None);
        // Delete after the worker loaded the game but before it can store its first pass.
        let archive = h.archive.clone();
        let id = h.game.id.clone();
        *lock(&h.log.before_pass_done) = Some(Box::new(move || {
            lock(&archive).delete_games(&[id]).expect("delete");
        }));
        h.queue.request(&h.id(), AnalysisDepth::Deep);
        wait_for(AnalysisPhase::Running, &h.sink).await;
        // The worker frees the queue just before it reports, so idle alone comes too early.
        wait_for(AnalysisPhase::Failed, &h.sink).await;
        h.idle().await;

        assert_eq!(lock(&h.state).status(&h.id()), Some(AnalysisPhase::Failed));
        let ends: Vec<_> = h
            .sink
            .events()
            .into_iter()
            .map(|event| event.status)
            .filter(|status| !matches!(status, AnalysisPhase::Queued | AnalysisPhase::Running))
            .collect();
        assert_eq!(ends, vec![AnalysisPhase::Failed]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_the_recheck_keeps_the_stored_pass_and_cancelled_status() {
        let harness = harness_analysed(Settings::default(), None);
        let id = harness.id();
        let context = Context {
            archive: harness.archive.clone(),
            events: harness.sink.clone(),
            settings: Arc::new(FixedSettings(Settings::default())),
            state: harness.state.clone(),
            engine: harness.engine.clone(),
            local_cache: lock(&harness.state).local_cache.clone(),
            jobs: harness.queue.jobs.downgrade(),
        };
        lock(&harness.state).begin(&id);
        context.mark(&id, AnalysisPhase::Complete);
        assert!(harness.queue.cancel(&id));
        context.finish_after_recheck(&id, 5, Maximum);
        assert_eq!(
            lock(&harness.state).status(&id),
            Some(AnalysisPhase::Cancelled)
        );
        assert_eq!(
            harness.sink.events().last().unwrap().status,
            AnalysisPhase::Cancelled
        );
        assert!(!lock(&harness.state).is_active(&id));
        assert!(
            lock(&harness.archive)
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn cancelling_while_waiting_for_cloud_frees_the_worker() {
        // Keep the seeder busy for the entire test. No network request can start.
        let _busy = crate::cloud::hold_cdb_seeder().await;
        let harness = harness(
            Settings {
                cloud_cdb_evals: Some(true),
                ..Settings::default()
            },
            None,
        );
        let id = harness.id();
        harness.queue.request(&id, Maximum);
        tokio::time::timeout(Duration::from_secs(2), async {
            while !lock(&harness.state).is_active(&id) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("worker starts");
        tokio::task::yield_now().await;
        assert!(harness.queue.cancel(&id));
        harness.idle().await;
        assert_eq!(
            lock(&harness.state).status(&id),
            Some(AnalysisPhase::Cancelled)
        );
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_during_profile_lookup_never_starts_the_engine() {
        let harness = harness(Settings::default(), None);
        let id = harness.id();
        let queue = AnalysisQueue {
            jobs: harness.queue.jobs.clone(),
            state: harness.state.clone(),
            events: harness.sink.clone(),
        };
        let cancelled = id.clone();
        *lock(&harness.log.before_profile) =
            Some(Box::new(move || assert!(queue.cancel(&cancelled))));
        harness.queue.request(&id, Maximum);
        wait_for_n(AnalysisPhase::Cancelled, 2, &harness.sink).await;
        harness.idle().await;
        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 0);
        assert!(
            harness
                .sink
                .events()
                .iter()
                .all(|e| e.status != AnalysisPhase::Running)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_a_running_game_reports_cancelled_and_frees_the_queue() {
        let harness = harness_analysed(Settings::default(), Some(Duration::from_millis(3)));
        let id = harness.id();
        harness.queue.request(&id, Maximum);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert!(harness.queue.cancel(&id));
        // One report from the request, one from the worker. The worker frees the queue just before
        // it sends its own, so an idle queue alone does not mean the report has arrived.
        wait_for_n(AnalysisPhase::Cancelled, 2, &harness.sink).await;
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
    async fn closing_stores_the_finished_pass_and_leaves_the_rest_for_the_next_start() {
        let harness = harness(Settings::default(), None);
        harness.add_game("other");
        let id = harness.id();
        // The app closes just when the first pass is done.
        let state = harness.state.clone();
        *lock(&harness.log.before_pass_done) = Some(Box::new(move || lock(&state).close()));
        harness.queue.set_paused(true);
        harness.queue.request(&id, Deep);
        harness.queue.request("other", Fast);
        harness.queue.set_paused(false);
        for _ in 0..1000 {
            if lock(&harness.log.before_pass_done).is_none()
                && lock(&harness.state).active().is_none()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(lock(&harness.state).active(), None);
        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("the finished pass is stored");
        assert_eq!(stored.depth, 12);
        harness.queue.request("late", Fast);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(lock(&harness.log.games).join(","), id, "nothing else ran");
        let saved = lock(&harness.sink.resumes).last().cloned().unwrap();
        assert_eq!(
            saved.jobs,
            [resume_job(&id, Deep, true), resume_job("other", Fast, true)]
        );
        assert!(!saved.paused);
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
        // A boundary or turning-point recheck can publish a second result for the final
        // rung, depending on the engine's scores. It must not replace any ladder pass.
        let passes: Vec<_> = pass_events(&events)
            .iter()
            .map(|event| (event.pass, event.status))
            .collect();
        use AnalysisPhase::{Complete, Partial};
        assert!(
            matches!(
                passes.as_slice(),
                [(0, Partial), (1, Partial), (2, Complete)]
                    | [(0, Partial), (1, Partial), (2, Complete), (2, Complete)]
            ),
            "{events:?}"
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

    /// An engine that takes a moment for every position.
    #[cfg(unix)]
    fn slow_engine(dir: &Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("slow-engine");
        std::fs::write(
            &path,
            "#!/bin/sh\nwhile read -r line; do case \"$line\" in\n  uci) echo 'id name slow 1'; echo uciok ;;\n  isready) echo readyok ;;\n  go*) sleep 0.04; echo 'info depth 30 multipv 1 score cp 10 nodes 1 pv e2e4'; echo 'bestmove e2e4' ;;\n  quit) exit 0 ;;\nesac; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Thirty-two plies: more than any pool searches before a test gets to pause it.
    #[cfg(unix)]
    fn long_game() -> Game {
        use shakmaty::{Chess, EnPassantMode, fen::Fen, uci::UciMove};
        let mut game = testing::game();
        game.id = GameId("chesscom:long".to_string());
        game.alternate_ids = Vec::new();
        game.external_id = None;
        game.url = None;
        let mut board = Chess::default();
        game.moves = [
            "a2a3", "a7a6", "b2b3", "b7b6", "c2c3", "c7c6", "d2d3", "d7d6", "e2e3", "e7e6", "f2f3",
            "f7f6", "g2g3", "g7g6", "h2h3", "h7h6", "a3a4", "a6a5", "b3b4", "b6b5", "c3c4", "c6c5",
            "d3d4", "d6d5", "e3e4", "e6e5", "f3f4", "f6f5", "g3g4", "g6g5", "h3h4", "h6h5",
        ]
        .into_iter()
        .zip(1..)
        .map(|(uci, ply)| {
            let played = uci
                .parse::<UciMove>()
                .unwrap()
                .to_move(&board)
                .expect("a legal move");
            let san = shakmaty::san::SanPlus::from_move_and_play_unchecked(&mut board, played);
            openply_core::MoveRecord {
                ply,
                san: san.to_string(),
                uci: uci.to_string(),
                fen_after: Fen::from_position(&board, EnPassantMode::Legal).to_string(),
                clock_ms: None,
                think_ms: None,
            }
        })
        .collect();
        game
    }

    /// The queue on the app's own engine pool, with `workers` engines.
    #[cfg(unix)]
    fn harness_with_pool(workers: u16) -> Harness {
        let mut harness = harness(Settings::default(), None);
        let engine = Arc::new(EngineState::new());
        engine.choose(Some(slow_engine(harness._dir.path())));
        let (queue, jobs, state) = AnalysisQueue::new(harness.sink.clone());
        let worker = Worker {
            archive: harness.archive.clone(),
            runner: Box::new(crate::engine::EngineRunner::new(
                engine.clone(),
                workers,
                32,
            )),
            events: harness.sink.clone(),
            settings: Arc::new(FixedSettings(Settings::default())),
            state: state.clone(),
            engine: engine.clone(),
        };
        tokio::spawn(worker.run(jobs));
        harness.queue = queue;
        harness.state = state;
        harness.engine = engine;
        harness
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

    fn build_with_workers(
        settings: Settings,
        delay: Option<Duration>,
        workers: usize,
        profile_key: Option<String>,
    ) -> Harness {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = Archive::open(&dir.path().join("openply.sqlite")).expect("archive");
        let game = testing::game();
        archive.upsert_game(&game).expect("store game");
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let (runner, log) = FakeRunner::with_workers(delay, workers, profile_key);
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_workers_analyse_multiple_games_in_parallel() {
        let harness = build_with_workers(
            Settings::default(),
            Some(Duration::from_millis(12)),
            3,
            None,
        );
        for id in ["chesscom:m1", "chesscom:m2", "chesscom:m3", "chesscom:m4"] {
            harness.add_game(id);
        }
        let first = harness.id();
        let ids = [
            first.as_str(),
            "chesscom:m1",
            "chesscom:m2",
            "chesscom:m3",
            "chesscom:m4",
        ];
        harness.queue.request_batch(&items(&ids), Fast);

        wait_for_n(AnalysisPhase::Complete, 5, &harness.sink).await;
        harness.idle().await;

        assert_eq!(harness.log.calls.load(Ordering::SeqCst), 5);
        let peak = harness.log.max_in_flight.load(Ordering::SeqCst);
        assert!(
            (2..=3).contains(&peak),
            "expected 2..=3 games running concurrently, saw peak {peak}"
        );
        assert!(
            harness
                .sink
                .snapshots()
                .iter()
                .any(|s| s.active_games.len() >= 2 && s.workers == 3),
            "snapshots report concurrent active games and worker count"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn single_game_with_idle_workers_borrows_all_pool_engines() {
        let harness = build_with_workers(Settings::default(), None, 4, None);
        harness.queue.request(&harness.id(), Fast);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        harness.idle().await;
        assert_eq!(lock(&harness.log.max_engines).clone(), vec![4]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cross_game_local_cache_seeds_shared_positions_on_subsequent_games() {
        let profile_key = crate::local_cache::profile_cache_key(&testing::profile());
        let harness = build_with_workers(Settings::default(), None, 1, Some(profile_key));
        harness.add_game("chesscom:same-opening");

        // Analyse game 1 to Deep (depth 18): populates the cross-game local eval cache.
        harness.queue.request(&harness.id(), Deep);
        wait_for_n(AnalysisPhase::Complete, 1, &harness.sink).await;
        harness.idle().await;

        // Game 2 has the exact same positions: seeded from the local cache at depth 18 so it needs
        // zero engine search passes!
        harness.queue.request("chesscom:same-opening", Deep);
        wait_for_n(AnalysisPhase::Complete, 2, &harness.sink).await;
        harness.idle().await;

        let passes = lock(&harness.log.passes).clone();
        assert_eq!(passes.len(), 2);
        assert_eq!(passes[0].len(), 2, "first game ran fast + deep");
        assert!(
            passes[1].is_empty(),
            "second game reused cached local evals and skipped all search passes: {passes:?}"
        );
        assert_eq!(
            lock(&harness.log.seeds)[1],
            harness.game.moves.len(),
            "all non-terminal positions were seeded from the local cache"
        );
    }

    type CapturedOrder = (PassOrder, PassOrder, Option<usize>);

    /// Mock runner that emits Pass-0 `Progress::Eval` for positions `0..4`, then stalls on the
    /// final position until `release` is signalled (or cancelled), capturing `AnalysisOrderConfig`.
    struct StallingPartialRunner {
        release: watch::Receiver<bool>,
        stalled: Arc<tokio::sync::Notify>,
        captured_order: Arc<Mutex<Option<CapturedOrder>>>,
        focus_updates: Arc<Mutex<Vec<Option<usize>>>>,
    }

    impl Runner for StallingPartialRunner {
        fn profile_key<'a>(
            &'a self,
            _engine_path: Option<&'a Path>,
        ) -> BoxFuture<'a, Option<String>> {
            Box::pin(async { Some("mock:1:w1".to_string()) })
        }

        fn analyse<'a>(
            &'a self,
            request: AnalyseRequest<'a>,
            progress: mpsc::UnboundedSender<Progress>,
            mut cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            let mut release = self.release.clone();
            let stalled = Arc::clone(&self.stalled);
            let captured_order = Arc::clone(&self.captured_order);
            let focus_updates = Arc::clone(&self.focus_updates);
            Box::pin(async move {
                let initial_focus = request.order.focus.as_ref().and_then(|rx| *rx.borrow());
                *lock(&captured_order) = Some((
                    request.order.first_pass,
                    request.order.subsequent_passes,
                    initial_focus,
                ));
                let focus_rx = request.order.focus.clone();

                let evals = deep_evals(request.game, 12);
                let total = evals.positions.len();
                for index in 0..4.min(total) {
                    let _ = progress.send(Progress::Eval {
                        pass: 0,
                        index,
                        eval: evals.positions[index].clone(),
                    });
                    let _ = progress.send(Progress::Position {
                        pass: 0,
                        index,
                        total,
                    });
                }
                stalled.notify_waiters();

                while !*release.borrow() {
                    if *cancel.borrow() {
                        return Err(EngineError::Cancelled);
                    }
                    tokio::select! {
                        changed = release.changed() => {
                            if changed.is_err() {
                                break;
                            }
                        }
                        changed = cancel.changed() => {
                            if changed.is_err() || *cancel.borrow() {
                                return Err(EngineError::Cancelled);
                            }
                        }
                    }
                }
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }

                if let Some(rx) = focus_rx {
                    lock(&focus_updates).push(*rx.borrow());
                }

                if total > 4 {
                    let _ = progress.send(Progress::Eval {
                        pass: 0,
                        index: 4,
                        eval: evals.positions[4].clone(),
                    });
                    let _ = progress.send(Progress::Position {
                        pass: 0,
                        index: 4,
                        total,
                    });
                }
                let _ = progress.send(Progress::PassDone {
                    pass: 0,
                    searched: (0..total).collect(),
                    evals: evals.clone(),
                });
                Ok(evals)
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stalling_pass0_emits_partial_serves_review_seed_and_pgn_edit_invalidates_live_evals() {
        let dir = tempfile::tempdir().expect("temp dir");
        let sink = Arc::new(Sink::default());
        let (release_tx, release_rx) = watch::channel(false);
        let stalled = Arc::new(tokio::sync::Notify::new());
        let captured_order = Arc::new(Mutex::new(None));
        let focus_updates = Arc::new(Mutex::new(Vec::new()));
        let runner = StallingPartialRunner {
            release: release_rx,
            stalled: Arc::clone(&stalled),
            captured_order: Arc::clone(&captured_order),
            focus_updates: Arc::clone(&focus_updates),
        };
        let backend = Arc::new(
            crate::commands::Backend::open(
                &dir.path().join("openply.sqlite"),
                Arc::new(EngineState::new()),
                Box::new(runner),
                2,
                32,
                sink.clone(),
            )
            .expect("backend opens"),
        );
        let game = testing::game();
        let id = game.id.as_str().to_string();
        lock(&backend.archive()).upsert_game(&game).unwrap();
        tokio::spawn(backend.worker().expect("worker"));

        backend
            .request_analysis(&id, Some(AnalysisDepth::Fast))
            .unwrap();
        // Wait until Pass 0 has finished 0..4 and stalled on the last position.
        for _ in 0..400 {
            if !sink.partials().is_empty() && lock(&captured_order).is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let partials = sink.partials();
        assert!(!partials.is_empty(), "EVENT_ANALYSIS_PARTIAL must emit");
        assert_eq!(
            partials[0],
            AnalysisPartial {
                game_id: id.clone(),
                evaluated: 4,
                total: 5,
            }
        );

        // SQLite `analyses` must stay None until Pass 0 completes.
        assert!(
            lock(&backend.archive())
                .get_analysis(&game.id, None)
                .unwrap()
                .is_none(),
            "partial GameAnalysis must not be written before Pass 0 completes"
        );

        // `get_review_seed` grades plies 1..=4 immediately from live_evals!
        let seed = backend.get_review_seed(&id, None).unwrap();
        assert_eq!(seed.live_count, 4);
        assert_eq!(seed.total_positions, 5);
        assert_eq!(
            seed.grades.keys().copied().collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert!(seed.grades.values().all(|g| g.note.is_some()));

        // Dynamic focus update reaches the running Pass 0 watch receiver while Pass 1+ stays Reverse.
        let order = lock(&captured_order).expect("order captured");
        assert_eq!(order.0, PassOrder::Forward);
        assert_eq!(order.1, PassOrder::Reverse);
        assert!(backend.prioritise_analysis(&id, false, Some(2)));

        // PGN edit invalidation check: if the stored game moves change, `live_evals_for`
        // rejects the stale fingerprint immediately.
        let mut edited = game.clone();
        edited.moves.pop();
        assert!(backend.queue().live_evals_for(&edited).is_none());
        assert!(backend.queue().live_evals_for(&game).is_some());

        // Release Pass 0 to finish; SQLite `analyses` is now populated and `live_evals` cleared.
        let _ = release_tx.send(true);
        wait_for(AnalysisPhase::Complete, &sink).await;
        for _ in 0..200 {
            if backend.queue().live_evals_for(&game).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(backend.queue().live_evals_for(&game).is_none());
        assert!(
            lock(&backend.archive())
                .get_analysis(&game.id, None)
                .unwrap()
                .is_some()
        );
        assert_eq!(*lock(&focus_updates), vec![Some(2)]);

        // Also verify `save_game_pgn` clears `live_evals` explicitly when a stalled job is cancelled
        // and the game is edited.
        let (release_tx2, release_rx2) = watch::channel(false);
        let dir2 = tempfile::tempdir().expect("temp dir");
        let sink2 = Arc::new(Sink::default());
        let backend2 = Arc::new(
            crate::commands::Backend::open(
                &dir2.path().join("openply.sqlite"),
                Arc::new(EngineState::new()),
                Box::new(StallingPartialRunner {
                    release: release_rx2,
                    stalled: Arc::new(tokio::sync::Notify::new()),
                    captured_order: Arc::new(Mutex::new(None)),
                    focus_updates: Arc::new(Mutex::new(Vec::new())),
                }),
                2,
                32,
                sink2.clone(),
            )
            .expect("backend opens"),
        );
        lock(&backend2.archive()).upsert_game(&game).unwrap();
        tokio::spawn(backend2.worker().expect("worker"));
        backend2
            .request_analysis(&id, Some(AnalysisDepth::Fast))
            .unwrap();
        for _ in 0..400 {
            if !sink2.partials().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(backend2.queue().live_evals_for(&game).is_some());
        let _keep_release = release_tx2;
        assert!(backend2.cancel_analysis(&id));
        wait_for_n(AnalysisPhase::Cancelled, 2, &sink2).await;
        let mut queue_idle = false;
        for _ in 0..400 {
            let snap = backend2.analysis_queue();
            if snap.active.is_none()
                && snap.active_games.is_empty()
                && snap.queued.is_empty()
                && backend2.queue().live_evals_for(&game).is_none()
            {
                queue_idle = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(queue_idle, "worker never finished cancelling");
        drop(_keep_release);
        // Re-populate `live_evals` so we also verify `save_game_pgn` explicitly clears it.
        backend2
            .queue()
            .set_live_evals_for_test(&game, vec![None; 5]);
        assert!(backend2.queue().live_evals_for(&game).is_some());
        let expected_pgn = openply_import::pgn::editable_pgn(&game);
        backend2
            .save_game_pgn(
                &id,
                &expected_pgn,
                &expected_pgn.replace("Qh4# 0-1", "d6 *"),
            )
            .unwrap();
        let reloaded = backend2.get_game(&id).unwrap();
        assert!(backend2.queue().live_evals_for(&game).is_none());
        assert!(backend2.queue().live_evals_for(&reloaded).is_none());
    }

    /// Analyses a game, then asks again with an engine whose profile key is `new_profile_key`.
    /// Returns the seed sizes of the searches the second request started.
    async fn seeds_after_engine_change(new_profile_key: String) -> Vec<usize> {
        let old_profile_key = crate::local_cache::profile_cache_key(&testing::profile());

        // Run a first analysis and persist evals stamped with `testing::profile()`.
        let harness =
            build_with_workers(Settings::default(), None, 1, Some(old_profile_key.clone()));
        let id = harness.game.id.0.clone();
        harness.queue.request(&id, AnalysisDepth::Fast);
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        assert_eq!(harness.log.games.lock().unwrap().len(), 1);

        // Start a second worker pointing at the SAME archive with a changed profile key
        // (another engine version or other engine options).
        let (runner2, log2) = FakeRunner::with_workers(None, 1, Some(new_profile_key));
        let sink2 = Arc::new(Sink::default());
        let (queue2, jobs2, state2) = AnalysisQueue::new(sink2.clone());
        let worker2 = tokio::spawn(
            Worker {
                archive: harness.archive.clone(),
                runner: Box::new(runner2),
                events: sink2.clone(),
                settings: Arc::new(FixedSettings(Settings::default())),
                state: state2,
                engine: Arc::new(EngineState::new()),
            }
            .run(jobs2),
        );
        queue2.request(&id, AnalysisDepth::Fast);
        wait_for(AnalysisPhase::Complete, &sink2).await;

        let seeds = log2.seeds.lock().unwrap().clone();
        drop(queue2);
        let _ = worker2.await;
        seeds
    }

    #[tokio::test]
    async fn changed_engine_options_do_not_silently_reuse_stored_evals() {
        let key = crate::local_cache::profile_cache_key(&testing::profile());
        assert_eq!(
            seeds_after_engine_change(format!("{key}+opts:0123456789abcdef")).await,
            vec![0],
            "a fresh search without the evals from the old options"
        );
    }

    #[tokio::test]
    async fn an_updated_engine_keeps_stored_evals() {
        assert_eq!(
            seeds_after_engine_change("stockfish:99:another-binary".into()).await,
            Vec::<usize>::new(),
            "nothing to search again"
        );
    }
}
