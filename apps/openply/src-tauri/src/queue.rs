//! The analysis queue: one worker task, one engine process, progressive passes.
//!
//! A request carries a game id; the worker loads the game and any stored evals, runs the pass
//! ladder (`openply_engine::analyze::analyse_game`), and after **each** pass grades the game with
//! `openply_analysis::grade_game` and stores the evals and the analysis, so the UI can refine its
//! review while deeper passes finish. Every step emits `analysis-progress`
//! `{gameId, pass, total, depth, status}`.
//!
//! Cancellation is cooperative: the watch channel `analyse_game` already honours, plus a marker that
//! drops a job still waiting in the queue.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use openply_analysis::{GradeOptions, grade_game};
use openply_core::archive::Archive;
use openply_core::{Game, GameEvals, GameId, PositionEval};
use openply_engine::EngineError;
use openply_engine::analyze::{Pass, Progress};
use openply_engine::process::SearchLimit;
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::engine::EngineState;
use crate::settings::Settings;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where a queued game is in its analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisPhase {
    Queued,
    Running,
    /// A pass is stored; deeper passes are still coming.
    Partial,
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
    pub pass: usize,
    /// Position index inside the pass (position progress only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    pub total: usize,
    pub depth: u16,
    pub status: AnalysisPhase,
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
        }
    }
}

/// Where progress events go. The app forwards them to the webview; tests collect them.
pub trait EventSink: Send + Sync {
    fn analysis_progress(&self, progress: &AnalysisProgress);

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

struct Job {
    id: GameId,
    cancel: watch::Receiver<bool>,
}

/// The receiving end of the queue, owned by the worker task. Opaque on purpose: only [`Worker::run`]
/// reads jobs.
pub struct Jobs(mpsc::UnboundedReceiver<Job>);

/// Queue bookkeeping, shared by the queue handle and the worker.
#[derive(Debug, Default)]
pub struct QueueState {
    pending: Vec<GameId>,
    cancelled: HashSet<String>,
    active: Option<String>,
    cancels: BTreeMap<String, watch::Sender<bool>>,
    statuses: BTreeMap<String, AnalysisPhase>,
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

    fn set_status(&mut self, id: &str, status: AnalysisPhase) {
        self.statuses.insert(id.to_string(), status);
    }

    /// The worker asks this when it picks a job up: a job cancelled while it waited is dropped.
    fn take_cancelled(&mut self, id: &str) -> bool {
        self.cancelled.remove(id)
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
        self.set_status(id, status);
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
            Jobs(rx),
            state,
        )
    }

    pub fn state(&self) -> Arc<Mutex<QueueState>> {
        self.state.clone()
    }

    /// Queue a game. A game that is queued or running is not queued twice.
    pub fn request(&self, id: &str) -> RequestOutcome {
        let mut state = lock(&self.state);
        if state.active.as_deref() == Some(id) {
            return RequestOutcome::AlreadyRunning;
        }
        if state.pending.iter().any(|pending| pending.as_str() == id) {
            return RequestOutcome::AlreadyQueued;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        state.cancelled.remove(id);
        state.pending.push(GameId(id.to_string()));
        state.cancels.insert(id.to_string(), cancel_tx);
        state.set_status(id, AnalysisPhase::Queued);
        drop(state);

        self.events
            .analysis_progress(&AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Queued));
        let _ = self.jobs.send(Job {
            id: GameId(id.to_string()),
            cancel: cancel_rx,
        });
        RequestOutcome::Queued
    }

    /// Stop a queued or running game. `false` when it was not in the queue at all.
    pub fn cancel(&self, id: &str) -> bool {
        let mut state = lock(&self.state);
        let queued = state.pending.iter().any(|pending| pending.as_str() == id);
        let active = state.active.as_deref() == Some(id);
        if !queued && !active {
            return false;
        }
        if let Some(cancel) = state.cancels.remove(id) {
            let _ = cancel.send(true);
        }
        state.pending.retain(|pending| pending.as_str() != id);
        state.cancelled.insert(id.to_string());
        if active {
            // The worker notices the watch channel and reports the final status itself.
            state.set_status(id, AnalysisPhase::Cancelled);
        } else {
            state.finish(id, AnalysisPhase::Cancelled);
        }
        drop(state);
        self.events.analysis_progress(&AnalysisProgress::new(
            id,
            0,
            0,
            0,
            AnalysisPhase::Cancelled,
        ));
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

    /// Record the job's final status and free its slot (drops its cancel sender).
    fn status(&self, id: &str, status: AnalysisPhase) {
        lock(self.state).finish(id, status);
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
        let mut jobs = jobs.0;
        while let Some(job) = jobs.recv().await {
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

async fn handle_job(context: &Context<'_>, runner: &mut dyn Runner, job: Job) {
    let id = job.id.as_str().to_string();
    {
        let mut state = lock(context.state);
        if state.take_cancelled(&id) {
            return;
        }
        state.begin(&id);
    }

    let loaded = {
        let archive = lock(context.archive);
        archive.get_game(&job.id)
    };
    let game = match loaded {
        Ok(Some(game)) => game,
        Ok(None) => {
            report_failure(context, &id, &format!("game not found: {id}"));
            return;
        }
        Err(error) => {
            report_failure(context, &id, &format!("archive error: {error}"));
            return;
        }
    };

    let settings = context.settings.settings();
    let passes = settings.passes();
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

    context.emit(AnalysisProgress::new(
        &id,
        0,
        total,
        0,
        AnalysisPhase::Running,
    ));

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<Progress>();
    let request = AnalyseRequest {
        game: &game,
        passes: &passes,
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
                    Some(progress) => on_progress(context, &game, &settings, &passes, total, progress),
                    // The runner dropped its sender: stop polling it and wait for the result.
                    None => drained = true,
                }
            }
            result = &mut analyse => break result,
        }
    };

    // Anything the runner sent before returning is still queued: grade it in order.
    while let Ok(progress) = progress_rx.try_recv() {
        on_progress(context, &game, &settings, &passes, total, progress);
    }

    match outcome {
        Ok(evals) => {
            if passes.is_empty() {
                // No ladder configured: store whatever the runner produced.
                let depth = stored_depth(&evals);
                if let Err(error) = store_pass(context, &game, &settings, &evals, depth) {
                    report_failure(context, &id, &error);
                    return;
                }
                context.status(&id, AnalysisPhase::Complete);
                context.emit(AnalysisProgress::new(
                    &id,
                    passes.len(),
                    total,
                    depth,
                    AnalysisPhase::Complete,
                ));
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
            tracing::info!(game = %id, passes = passes.len(), "analysis finished");
        }
        Err(EngineError::Cancelled) => {
            tracing::info!(game = %id, "analysis cancelled");
            context.status(&id, AnalysisPhase::Cancelled);
            context.emit(AnalysisProgress::new(
                &id,
                0,
                total,
                0,
                AnalysisPhase::Cancelled,
            ));
        }
        Err(error) => report_failure(context, &id, &error.to_string()),
    }
}

fn on_progress(
    context: &Context<'_>,
    game: &Game,
    settings: &Settings,
    passes: &[Pass],
    total: usize,
    progress: Progress,
) {
    let id = game.id.as_str().to_string();
    match progress {
        Progress::Position { pass, index, .. } => {
            let depth = pass_depth(passes.get(pass));
            context.emit(AnalysisProgress {
                game_id: id,
                pass,
                index: Some(index),
                total,
                depth,
                status: AnalysisPhase::Running,
            });
        }
        Progress::PassDone { pass, evals } => {
            let depth = stored_depth(&evals);
            match store_pass(context, game, settings, &evals, depth) {
                Ok(()) => {
                    let complete = pass + 1 >= passes.len();
                    let status = if complete {
                        AnalysisPhase::Complete
                    } else {
                        AnalysisPhase::Partial
                    };
                    context.mark(&id, status);
                    context.emit(AnalysisProgress {
                        game_id: id,
                        pass,
                        index: None,
                        total,
                        depth,
                        status,
                    });
                }
                Err(error) => report_failure(context, &id, &error),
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

fn report_failure(context: &Context<'_>, id: &str, message: &str) {
    tracing::warn!(game = %id, error = %message, "analysis failed");
    context.status(id, AnalysisPhase::Failed);
    context.emit(AnalysisProgress::new(id, 0, 0, 0, AnalysisPhase::Failed));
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
    use openply_engine::analyze::game_positions;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Collects the events the worker would send to the webview.
    #[derive(Default)]
    struct Sink {
        events: Mutex<Vec<AnalysisProgress>>,
    }

    impl Sink {
        fn events(&self) -> Vec<AnalysisProgress> {
            lock(&self.events).clone()
        }
    }

    impl EventSink for Sink {
        fn analysis_progress(&self, progress: &AnalysisProgress) {
            lock(&self.events).push(progress.clone());
        }
    }

    struct FixedSettings(Settings);

    impl SettingsSource for FixedSettings {
        fn settings(&self) -> Settings {
            self.0.clone()
        }
    }

    /// Emits one `Position` per position and a `PassDone` per pass, at the depths the request's
    /// ladder asks for - the real ladder's events without an engine. `delay` gives a test a window
    /// to cancel mid-run.
    struct FakeRunner {
        delay: Option<Duration>,
        calls: Arc<AtomicUsize>,
    }

    impl FakeRunner {
        fn new(delay: Option<Duration>) -> (FakeRunner, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            (
                FakeRunner {
                    delay,
                    calls: calls.clone(),
                },
                calls,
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
                self.calls.fetch_add(1, Ordering::SeqCst);
                let total = request.game.moves.len() + 1;
                let mut evals = deep_evals(request.game, 0);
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
        calls: Arc<AtomicUsize>,
        game: Game,
    }

    fn harness(settings: Settings, delay: Option<Duration>) -> Harness {
        let (dir, archive, game, _analysis) = testing::archive_with_analysis();
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let (runner, calls) = FakeRunner::new(delay);
        let worker = Worker {
            archive: archive.clone(),
            runner: Box::new(runner),
            events: sink.clone(),
            settings: Arc::new(FixedSettings(settings)),
            state: state.clone(),
            engine: Arc::new(EngineState::new()),
        };
        tokio::spawn(worker.run(jobs));
        Harness {
            _dir: dir,
            archive,
            queue,
            state,
            sink,
            calls,
            game,
        }
    }

    async fn wait_for(status: AnalysisPhase, sink: &Sink) -> Vec<AnalysisProgress> {
        for _ in 0..500 {
            let events = sink.events();
            if events.iter().any(|event| event.status == status) {
                return events;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no {status:?} event; saw {:?}", sink.events());
    }

    /// Pass-done events only: they carry the stored depth.
    fn pass_events(events: &[AnalysisProgress]) -> Vec<&AnalysisProgress> {
        events
            .iter()
            .filter(|event| {
                matches!(
                    event.status,
                    AnalysisPhase::Partial | AnalysisPhase::Complete
                )
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_pass_is_graded_stored_and_announced() {
        let harness = harness(Settings::default(), None);
        let id = harness.game.id.as_str().to_string();
        assert_eq!(harness.queue.request(&id), RequestOutcome::Queued);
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
            passes.iter().map(|event| event.depth).collect::<Vec<_>>(),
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
            assert_eq!(harness.calls.load(Ordering::SeqCst), 1, "one run per game");
        }
        // The last pass announces Complete before the runner returns; the worker then frees the
        // slot on its own, so poll for it.
        for _ in 0..200 {
            if lock(&harness.state).active().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(lock(&harness.state).active(), None);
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
        queue.request(game.id.as_str());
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
        let id = harness.game.id.as_str().to_string();
        harness.queue.request(&id);
        for _ in 0..400 {
            if lock(&harness.state).active().is_none()
                && harness
                    .sink
                    .events()
                    .iter()
                    .any(|event| event.status == AnalysisPhase::Complete)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let events = harness.sink.events();
        assert!(
            !events
                .iter()
                .any(|event| event.status == AnalysisPhase::Cancelled),
            "{events:?}"
        );
        let depths: Vec<u16> = pass_events(&events)
            .iter()
            .map(|event| event.depth)
            .collect();
        assert_eq!(depths, vec![18, 20, 24]);
        let stored = lock(&harness.archive)
            .get_analysis(&harness.game.id, None)
            .unwrap()
            .expect("analysis stored");
        assert_eq!(stored.depth, 24);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn progress_events_carry_the_game_and_the_position_index() {
        let harness = harness(Settings::default(), None);
        let id = harness.game.id.as_str().to_string();
        harness.queue.request(&id);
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
        let id = harness.game.id.as_str().to_string();
        assert_eq!(harness.queue.request(&id), RequestOutcome::Queued);
        let second = harness.queue.request(&id);
        assert!(
            matches!(
                second,
                RequestOutcome::AlreadyQueued | RequestOutcome::AlreadyRunning
            ),
            "{second:?}"
        );
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
        assert_eq!(harness.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_a_running_game_reports_cancelled_and_frees_the_queue() {
        let harness = harness(Settings::default(), Some(Duration::from_millis(3)));
        let id = harness.game.id.as_str().to_string();
        harness.queue.request(&id);
        wait_for(AnalysisPhase::Running, &harness.sink).await;
        assert!(harness.queue.cancel(&id));
        let events = wait_for(AnalysisPhase::Cancelled, &harness.sink).await;
        assert_eq!(
            events.last().map(|event| event.status),
            Some(AnalysisPhase::Cancelled)
        );
        // The worker reports its own final status and frees the slot; poll for that.
        for _ in 0..200 {
            if lock(&harness.state).active().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(lock(&harness.state).active(), None);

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
        let first = harness.game.id.as_str().to_string();
        harness.queue.request(&first);
        // A second, unknown game would fail if it ever ran.
        let second = "chesscom:second".to_string();
        assert_eq!(harness.queue.request(&second), RequestOutcome::Queued);
        assert!(harness.queue.cancel(&second));
        wait_for(AnalysisPhase::Complete, &harness.sink).await;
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
        let (dir, archive, _game, _analysis) = testing::archive_with_analysis();
        let sink = Arc::new(Sink::default());
        let (queue, jobs, state) = AnalysisQueue::new(sink.clone());
        let (runner, calls) = FakeRunner::new(None);
        tokio::spawn(
            Worker {
                archive: Arc::new(Mutex::new(archive)),
                runner: Box::new(runner),
                events: sink.clone(),
                settings: Arc::new(FixedSettings(Settings::default())),
                state: state.clone(),
                engine: Arc::new(EngineState::new()),
            }
            .run(jobs),
        );
        let _dir = dir;
        queue.request("chesscom:missing");
        let events = wait_for(AnalysisPhase::Failed, &sink).await;
        assert!(
            events
                .iter()
                .any(|event| event.status == AnalysisPhase::Failed)
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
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
        let id = harness.game.id.as_str().to_string();
        harness.queue.request(&id);
        let events = wait_for(AnalysisPhase::Complete, &harness.sink).await;
        assert_eq!(
            pass_events(&events)
                .iter()
                .map(|event| event.depth)
                .collect::<Vec<_>>(),
            vec![6, 10, 14]
        );
    }
}
