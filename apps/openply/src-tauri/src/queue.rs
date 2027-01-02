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

mod pause;
mod recheck;
mod state;
mod worker;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard};

pub use openply_analysis::recheck::BOUNDARY_RECHECK_EXTRA_DEPTH;
use openply_core::{Game, GameEvals, PositionEval};
use openply_engine::EngineError;
use openply_engine::analyze::{AnalysisOrderConfig, Pass, Progress};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::settings::{AnalysisDepth, Settings};

pub use pause::PauseGate;
pub use state::{AnalysisQueue, Jobs, QueueState};
pub use worker::Worker;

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
    /// Time budget per position (ms) of this pass when running in Time mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_ms: Option<u64>,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

impl AnalysisProgress {
    pub(super) fn new(
        game_id: &str,
        pass: usize,
        total: usize,
        depth: u16,
        status: AnalysisPhase,
    ) -> Self {
        AnalysisProgress {
            game_id: game_id.to_string(),
            pass,
            index: None,
            total,
            depth,
            status,
            target: None,
            passes: 0,
            search_ms: None,
        }
    }

    pub(super) fn targeted(mut self, target: AnalysisDepth) -> Self {
        self.target = Some(target);
        self.passes = target.rungs();
        self
    }

    pub(super) fn timed(mut self, search_ms: Option<u64>) -> Self {
        self.search_ms = search_ms;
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
pub(super) const SNAPSHOT_LIST_CAP: usize = 2000;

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

    /// Live status of opt-in continuous deepening in Review. The default sink ignores it.
    fn continuous_status(&self, _status: &crate::continuous::ContinuousStatus) {}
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
    pub limit: openply_engine::process::SearchLimit,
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

impl<R: Runner + ?Sized> Runner for std::sync::Arc<R> {
    fn analyse<'a>(
        &'a self,
        request: AnalyseRequest<'a>,
        progress: mpsc::UnboundedSender<Progress>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
        (**self).analyse(request, progress, cancel)
    }

    fn concurrency(&self) -> usize {
        (**self).concurrency()
    }

    fn recheck<'a>(
        &'a self,
        request: RecheckRequest<'a>,
        progress: mpsc::UnboundedSender<usize>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<Vec<PositionEval>, EngineError>> {
        (**self).recheck(request, progress, cancel)
    }

    fn profile_key<'a>(&'a self, engine_path: Option<&'a Path>) -> BoxFuture<'a, Option<String>> {
        (**self).profile_key(engine_path)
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

pub(super) fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

pub(super) fn count_evaluated(positions: &[Option<PositionEval>]) -> usize {
    positions
        .iter()
        .filter(|pos| pos.as_ref().is_some_and(|e| !e.lines.is_empty()))
        .count()
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::worker::pass_depth;
    use super::*;
    use crate::engine::EngineState;
    use crate::testing;
    use openply_core::archive::Archive;
    use openply_core::{GameId, Line, Score};
    use openply_engine::analyze::game_positions;
    #[cfg(unix)]
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Collects the events the worker would send to the webview.
    #[derive(Default)]
    pub(super) struct Sink {
        pub(super) events: Mutex<Vec<AnalysisProgress>>,
        pub(super) partials: Mutex<Vec<AnalysisPartial>>,
        pub(super) snapshots: Mutex<Vec<QueueSnapshot>>,
        pub(super) resumes: Mutex<Vec<ResumeState>>,
    }

    impl Sink {
        pub(super) fn events(&self) -> Vec<AnalysisProgress> {
            lock(&self.events).clone()
        }

        pub(super) fn partials(&self) -> Vec<AnalysisPartial> {
            lock(&self.partials).clone()
        }

        pub(super) fn snapshots(&self) -> Vec<QueueSnapshot> {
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

    pub(super) fn resume_job(id: &str, target: AnalysisDepth, progressive: bool) -> ResumeJob {
        ResumeJob {
            id: id.to_string(),
            target,
            progressive,
        }
    }

    pub(super) struct FixedSettings(pub(super) Settings);

    impl SettingsSource for FixedSettings {
        fn settings(&self) -> Settings {
            self.0.clone()
        }
    }

    /// What the fake runner was asked to do, one entry per game it ran.
    #[derive(Default)]
    pub(super) struct RunLog {
        pub(super) before_profile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        pub(super) before_pass_done: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        pub(super) calls: AtomicUsize,
        in_flight: AtomicUsize,
        pub(super) max_in_flight: AtomicUsize,
        pub(super) passes: Mutex<Vec<Vec<Pass>>>,
        pub(super) seeds: Mutex<Vec<usize>>,
        pub(super) games: Mutex<Vec<String>>,
        pub(super) engine_paths: Mutex<Vec<Option<std::path::PathBuf>>>,
        pub(super) max_engines: Mutex<Vec<usize>>,
    }

    /// Emits one `Position` per position and a `PassDone` per pass, at the depths the request's
    /// plan asks for - the real ladder's events without an engine. `delay` gives a test a window
    /// to cancel mid-run.
    pub(super) struct FakeRunner {
        delay: Option<Duration>,
        workers: usize,
        profile_key: Option<String>,
        log: Arc<RunLog>,
    }

    impl FakeRunner {
        pub(super) fn new(delay: Option<Duration>) -> (FakeRunner, Arc<RunLog>) {
            Self::with_workers(delay, 1, None)
        }

        pub(super) fn with_workers(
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
                                    search_ms: None,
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
                    let search_ms = match pass.limit {
                        openply_engine::process::SearchLimit::TimeWithMinDepth { ms, .. } => {
                            Some(ms)
                        }
                        _ => None,
                    };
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
                    let mut next_evals = deep_evals_timed(request.game, depth, search_ms);
                    if let Some(key) = &self.profile_key {
                        let opts = openply_engine::options::eval_fingerprint_of(key);
                        if !opts.is_empty() {
                            next_evals.profile.weights_hash =
                                format!("{}+opts:{opts}", next_evals.profile.weights_hash);
                        }
                    }
                    for position in &mut next_evals.positions {
                        if let Some(seeded) = request
                            .seed
                            .iter()
                            .rev()
                            .find(|e| e.fen == position.fen && !e.lines.is_empty())
                        {
                            *position = openply_engine::timed::merge_eval_preserving_depth(
                                Some(seeded),
                                position.clone(),
                                1,
                            );
                        }
                    }
                    evals = next_evals;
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
    pub(super) fn deep_evals(game: &Game, depth: u16) -> GameEvals {
        deep_evals_timed(game, depth, None)
    }

    pub(super) fn deep_evals_timed(game: &Game, depth: u16, search_ms: Option<u64>) -> GameEvals {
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
                    search_ms: if terminal { None } else { search_ms },
                }
            })
            .collect();
        GameEvals {
            game_id: game.id.clone(),
            profile: testing::profile(),
            positions,
        }
    }

    pub(super) struct Harness {
        pub(super) _dir: tempfile::TempDir,
        pub(super) archive: Arc<Mutex<Archive>>,
        pub(super) queue: AnalysisQueue,
        pub(super) state: Arc<Mutex<QueueState>>,
        pub(super) sink: Arc<Sink>,
        pub(super) log: Arc<RunLog>,
        pub(super) engine: Arc<EngineState>,
        pub(super) game: Game,
    }

    pub(super) fn harness(settings: Settings, delay: Option<Duration>) -> Harness {
        build(settings, delay, false)
    }

    /// The fixture game with its depth-12 evals and analysis already stored.
    pub(super) fn harness_analysed(settings: Settings, delay: Option<Duration>) -> Harness {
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
        pub(super) fn id(&self) -> String {
            self.game.id.as_str().to_string()
        }

        /// Store a copy of the fixture game under another id (no analysis).
        pub(super) fn add_game(&self, id: &str) {
            let mut copy = self.game.clone();
            copy.id = GameId(id.to_string());
            copy.alternate_ids = Vec::new();
            copy.external_id = None;
            copy.url = None;
            lock(&self.archive).upsert_game(&copy).expect("store copy");
        }

        pub(super) async fn idle(&self) {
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

    pub(super) async fn wait_for(status: AnalysisPhase, sink: &Sink) -> Vec<AnalysisProgress> {
        wait_for_n(status, 1, sink).await
    }

    pub(super) async fn wait_for_n(
        status: AnalysisPhase,
        n: usize,
        sink: &Sink,
    ) -> Vec<AnalysisProgress> {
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
    pub(super) fn pass_events(events: &[AnalysisProgress]) -> Vec<&AnalysisProgress> {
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

    pub(super) fn depths_of(events: &[&AnalysisProgress]) -> Vec<u16> {
        events.iter().map(|event| event.depth).collect()
    }

    pub(super) fn items(ids: &[&str]) -> Vec<BatchItem> {
        ids.iter()
            .map(|id| BatchItem {
                id: (*id).to_string(),
                size: Size::default(),
            })
            .collect()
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
    pub(super) fn long_game() -> Game {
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
    pub(super) fn harness_with_pool(workers: u16) -> Harness {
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

    pub(super) fn build_with_workers(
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
}
