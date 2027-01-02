//! Opt-in continuous deepening of the game currently open in Review ("infinite analysis").
//!
//! While enabled (`settings.infinite_review == true`), a game is open in Review, and no other
//! engine work is active (queue empty and unpaused, no live board search, no interactive branch,
//! practice, or comparison search), this module deepens that game pass after pass — each pass
//! strictly deeper than the stored depth (and in Time mode also longer) — up to
//! [`CONTINUOUS_MAX_DEPTH`].
//!
//! It yields at once whenever any higher-priority engine use starts, stops cleanly when the user
//! leaves Review, disables the switch, or closes the app, never starts on its own for other games,
//! never shows a toast or confirmation, and keeps everything each completed pass has stored.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openply_analysis::{GradeOptions, grade_game};
use openply_core::archive::Archive;
use openply_core::{Game, GameEvals, GameId, evals_search_ms};
use openply_engine::EngineError;
use openply_engine::analyze::{AnalysisOrderConfig, Pass, PassOrder, Progress};
use openply_engine::ladder::{AnalysisLimitMode, MAX_TIME_MS};
use openply_engine::process::SearchLimit;
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::engine::EngineState;
use crate::local_cache::{LocalEvalCache, profile_cache_key};
use crate::queue::{AnalyseRequest, EventSink, QueueState, Runner, SettingsSource};
use crate::settings::Settings;

/// Sane upper depth bound so continuous deepening does not spin indefinitely.
pub const CONTINUOUS_MAX_DEPTH: u16 = 40;
/// Minimum depth step per continuous pass.
const DEPTH_STEP: u16 = 2;
/// MultiPV width used by continuous deepening (full 3-line review depth).
const CONTINUOUS_MULTIPV: u16 = 3;
/// Throttle interval for mid-pass position progress updates.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(120);

/// Live status of continuous deepening, emitted on the `continuous-analysis` event.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuousStatus {
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    /// Current target depth of the pass in progress, or stored depth once completed/at max.
    pub depth: u16,
    /// Completed positions in the current pass.
    pub index: usize,
    /// Total positions in the game.
    pub total: usize,
    /// Time budget per position (ms) of the pass in Time mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_ms: Option<u64>,
    /// True once the open game has reached [`CONTINUOUS_MAX_DEPTH`].
    pub reached_max: bool,
    /// True on the single event announcing that a pass finished and was stored in the archive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pass_completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct ControlState {
    enabled: bool,
    open_game: Option<String>,
    closing: bool,
    /// Bumped whenever settings or external conditions change so a sleeping loop re-evaluates.
    generation: u64,
}

/// Shared handle held by `Backend` and the background continuous-deepening task.
pub struct ContinuousDeepener {
    control: watch::Sender<ControlState>,
    status: Mutex<ContinuousStatus>,
    running: watch::Sender<bool>,
}

impl ContinuousDeepener {
    pub fn new(enabled: bool) -> Arc<ContinuousDeepener> {
        let initial = ControlState {
            enabled,
            open_game: None,
            closing: false,
            generation: 0,
        };
        Arc::new(ContinuousDeepener {
            control: watch::Sender::new(initial),
            status: Mutex::new(ContinuousStatus::default()),
            running: watch::Sender::new(false),
        })
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.control.send_if_modified(|state| {
            if state.enabled == enabled {
                return false;
            }
            state.enabled = enabled;
            state.generation = state.generation.wrapping_add(1);
            true
        });
    }

    pub fn set_open_game(&self, game_id: Option<String>) {
        let cleaned = game_id.filter(|id| !id.trim().is_empty());
        self.control.send_if_modified(|state| {
            if state.open_game == cleaned {
                return false;
            }
            state.open_game = cleaned;
            state.generation = state.generation.wrapping_add(1);
            true
        });
    }

    /// Wake the continuous loop after settings (e.g. limit mode or time limits) changed.
    pub fn notify_settings_changed(&self) {
        self.control.send_modify(|state| {
            state.generation = state.generation.wrapping_add(1);
        });
    }

    pub fn close(&self) {
        self.control.send_modify(|state| {
            state.closing = true;
            state.generation = state.generation.wrapping_add(1);
        });
    }

    pub fn status(&self) -> ContinuousStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn is_active(&self) -> bool {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).active
    }

    pub async fn wait_stopped(&self) {
        let _ = self.running.subscribe().wait_for(|running| !*running).await;
    }

    fn publish(&self, events: &Arc<dyn EventSink>, next: ContinuousStatus) {
        let changed = {
            let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let mut stored = next.clone();
            stored.pass_completed = false;
            let changed = *guard != stored || next.pass_completed;
            *guard = stored;
            changed
        };
        if changed {
            events.continuous_status(&next);
        }
    }
}

/// Dependencies needed by the background continuous-deepening task.
pub struct ContinuousContext {
    pub deepener: Arc<ContinuousDeepener>,
    pub archive: Arc<Mutex<Archive>>,
    pub runner: Arc<dyn Runner>,
    pub events: Arc<dyn EventSink>,
    pub settings: Arc<dyn SettingsSource>,
    pub queue_state: Arc<Mutex<QueueState>>,
    pub engine: Arc<EngineState>,
    pub local_cache: Arc<LocalEvalCache>,
    pub live_search: watch::Receiver<Option<Arc<u32>>>,
}

struct RunningGuard(watch::Sender<bool>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

/// Compute the next pass strictly deeper than what `evals` already guarantees (and in Time mode
/// also longer than the stored time budget), or `None` once [`CONTINUOUS_MAX_DEPTH`] is reached.
pub fn next_continuous_pass(evals: &GameEvals, settings: &Settings) -> Option<Pass> {
    let current_depth = guaranteed_depth(&evals.positions);
    if current_depth >= CONTINUOUS_MAX_DEPTH {
        return None;
    }
    let next_depth = current_depth
        .saturating_add(DEPTH_STEP)
        .min(CONTINUOUS_MAX_DEPTH);
    let limit = match settings.effective_limit_mode() {
        AnalysisLimitMode::Depth => SearchLimit::Depth(next_depth),
        AnalysisLimitMode::Time => {
            let stored_ms = evals_search_ms(&evals.positions).unwrap_or(0);
            let base = settings.ladder_time_limits().fast_ms;
            let next_ms = if stored_ms == 0 {
                base.max(1_000)
            } else {
                stored_ms.saturating_mul(2).clamp(1_000, MAX_TIME_MS)
            };
            SearchLimit::TimeWithMinDepth {
                ms: next_ms,
                min_depth: next_depth,
            }
        }
    };
    Some(Pass {
        limit,
        multipv: CONTINUOUS_MULTIPV,
    })
}

fn guaranteed_depth(positions: &[openply_core::PositionEval]) -> u16 {
    positions
        .iter()
        .filter(|p| !p.lines.is_empty())
        .map(|p| p.depth)
        .min()
        .unwrap_or(0)
}

fn pass_target_depth(pass: &Pass) -> u16 {
    match pass.limit {
        SearchLimit::Depth(d) => d,
        SearchLimit::TimeWithMinDepth { min_depth, .. } => min_depth,
        _ => 0,
    }
}

fn pass_search_ms(pass: &Pass) -> Option<u64> {
    match pass.limit {
        SearchLimit::TimeWithMinDepth { ms, .. } => Some(ms),
        _ => None,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn queue_idle(queue_state: &Arc<Mutex<QueueState>>) -> bool {
    lock(queue_state).is_idle_unpaused()
}

/// Run the background continuous-deepening loop until shutdown.
pub async fn run(ctx: ContinuousContext) {
    ctx.deepener.running.send_replace(true);
    let _guard = RunningGuard(ctx.deepener.running.clone());

    let mut control_rx = ctx.deepener.control.subscribe();
    let mut queue_rx = lock(&ctx.queue_state).subscribe_activity();
    let mut live_rx = ctx.live_search.clone();
    let mut interactive_rx = ctx.engine.subscribe_interactive();

    tokio::select! {
        () = ctx.engine.discovery_finished() => {}
        _ = control_rx.wait_for(|state| state.closing) => return,
    }

    // Track a game + generation pair we cannot deepen further (missing, unanalysed, max depth,
    // or engine error) so we sleep cleanly until something changes instead of spinning.
    let mut settled_for: Option<(String, u64)> = None;

    loop {
        control_rx.mark_unchanged();
        queue_rx.mark_unchanged();
        live_rx.mark_unchanged();
        interactive_rx.mark_unchanged();

        let ctrl = control_rx.borrow().clone();
        if ctrl.closing {
            ctx.deepener
                .publish(&ctx.events, ContinuousStatus::default());
            return;
        }

        let eligible_game = if ctrl.enabled
            && queue_idle(&ctx.queue_state)
            && live_rx.borrow().is_none()
            && *interactive_rx.borrow() == 0
        {
            ctrl.open_game.clone()
        } else {
            None
        };

        let Some(game_id) = eligible_game else {
            ctx.deepener
                .publish(&ctx.events, ContinuousStatus::default());
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
            )
            .await;
            continue;
        };

        if settled_for
            .as_ref()
            .is_some_and(|(id, generation)| id == &game_id && *generation == ctrl.generation)
        {
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
            )
            .await;
            continue;
        }

        let settings = ctx.settings.settings();
        let loaded = load_game_and_evals(&ctx.archive, &game_id).await;
        let Some((game, evals)) = loaded else {
            ctx.deepener
                .publish(&ctx.events, ContinuousStatus::default());
            settled_for = Some((game_id, ctrl.generation));
            continue;
        };

        let Some(next_pass) = next_continuous_pass(&evals, &settings) else {
            let depth = guaranteed_depth(&evals.positions);
            let search_ms = evals_search_ms(&evals.positions);
            ctx.deepener.publish(
                &ctx.events,
                ContinuousStatus {
                    active: false,
                    game_id: Some(game_id.clone()),
                    depth,
                    index: evals.positions.len(),
                    total: evals.positions.len(),
                    search_ms,
                    reached_max: true,
                    pass_completed: false,
                },
            );
            settled_for = Some((game_id, ctrl.generation));
            continue;
        };

        let total = game.moves.len() + 1;
        let target_depth = pass_target_depth(&next_pass);
        let target_ms = pass_search_ms(&next_pass);
        ctx.deepener.publish(
            &ctx.events,
            ContinuousStatus {
                active: true,
                game_id: Some(game_id.clone()),
                depth: target_depth,
                index: 0,
                total,
                search_ms: target_ms,
                reached_max: false,
                pass_completed: false,
            },
        );

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let watcher = spawn_yield_watcher(
            cancel_tx.clone(),
            game_id.clone(),
            ctx.deepener.control.subscribe(),
            Arc::clone(&ctx.queue_state),
            ctx.live_search.clone(),
            ctx.engine.subscribe_interactive(),
        );

        let engine_path = ctx.engine.chosen();
        let passes = [next_pass.clone()];
        let request = AnalyseRequest {
            game: &game,
            passes: &passes,
            seed: &evals.positions,
            engine_path: engine_path.as_deref(),
            max_engines: ctx.runner.concurrency().max(1),
            order: AnalysisOrderConfig {
                first_pass: PassOrder::Reverse,
                subsequent_passes: PassOrder::Reverse,
                focus: None,
            },
        };
        let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<Progress>();
        let analyse = ctx.runner.analyse(request, progress_tx, cancel_rx.clone());
        tokio::pin!(analyse);

        let mut drained = false;
        let mut last_emit = Instant::now() - PROGRESS_THROTTLE;
        let mut searched_indices: Vec<usize> = Vec::new();
        let outcome = loop {
            tokio::select! {
                message = progress_rx.recv(), if !drained => match message {
                    Some(Progress::Position { index, total, .. }) => {
                        if !*cancel_rx.borrow() && last_emit.elapsed() >= PROGRESS_THROTTLE {
                            last_emit = Instant::now();
                            ctx.deepener.publish(
                                &ctx.events,
                                ContinuousStatus {
                                    active: true,
                                    game_id: Some(game_id.clone()),
                                    depth: target_depth,
                                    index: index.saturating_add(1).min(total),
                                    total,
                                    search_ms: target_ms,
                                    reached_max: false,
                                    pass_completed: false,
                                },
                            );
                        }
                    }
                    Some(Progress::PassDone { searched, .. }) => {
                        searched_indices = searched;
                    }
                    Some(Progress::Eval { .. }) => {}
                    None => drained = true,
                },
                result = &mut analyse => break result,
            }
        };
        while let Ok(message) = progress_rx.try_recv() {
            if let Progress::PassDone { searched, .. } = message {
                searched_indices = searched;
            }
        }
        watcher.abort();

        match outcome {
            Ok(new_evals) if !*cancel_rx.borrow() => {
                let new_depth = guaranteed_depth(&new_evals.positions);
                let new_ms = evals_search_ms(&new_evals.positions);
                let profile_key = profile_cache_key(&new_evals.profile);
                ctx.local_cache
                    .set_profile_key(engine_path.as_deref(), profile_key.clone());
                ctx.engine
                    .set_cached_profile_key(engine_path.clone(), profile_key.clone());
                ctx.local_cache.record(
                    &ctx.archive,
                    &profile_key,
                    &new_evals.positions,
                    searched_indices,
                    next_pass.multipv,
                );
                match store_continuous_pass(&ctx.archive, &game, &settings, &new_evals).await {
                    Ok(true) => {
                        let reached_max = new_depth >= CONTINUOUS_MAX_DEPTH;
                        ctx.deepener.publish(
                            &ctx.events,
                            ContinuousStatus {
                                active: !reached_max,
                                game_id: Some(game_id.clone()),
                                depth: new_depth,
                                index: total,
                                total,
                                search_ms: new_ms,
                                reached_max,
                                pass_completed: true,
                            },
                        );
                        if reached_max {
                            settled_for = Some((game_id, ctrl.generation));
                        }
                    }
                    Ok(false) => {
                        // Game was edited underneath; stop cleanly until something changes.
                        ctx.deepener
                            .publish(&ctx.events, ContinuousStatus::default());
                        settled_for = Some((game_id, ctrl.generation));
                    }
                    Err(error) => {
                        tracing::warn!(game = %game_id, %error, "continuous deepening could not store pass");
                        ctx.deepener
                            .publish(&ctx.events, ContinuousStatus::default());
                        settled_for = Some((game_id, ctrl.generation));
                    }
                }
            }
            Ok(_) | Err(EngineError::Cancelled) => {
                ctx.deepener
                    .publish(&ctx.events, ContinuousStatus::default());
            }
            Err(error) => {
                tracing::debug!(game = %game_id, %error, "continuous deepening stopped on engine error");
                ctx.deepener
                    .publish(&ctx.events, ContinuousStatus::default());
                settled_for = Some((game_id, ctrl.generation));
            }
        }
    }
}

async fn wait_for_change(
    control_rx: &mut watch::Receiver<ControlState>,
    queue_rx: &mut watch::Receiver<u64>,
    live_rx: &mut watch::Receiver<Option<Arc<u32>>>,
    interactive_rx: &mut watch::Receiver<usize>,
) {
    tokio::select! {
        _ = control_rx.changed() => {}
        _ = queue_rx.changed() => {}
        _ = live_rx.changed() => {}
        _ = interactive_rx.changed() => {}
    }
}

fn spawn_yield_watcher(
    cancel_tx: watch::Sender<bool>,
    game_id: String,
    mut control_rx: watch::Receiver<ControlState>,
    queue_state: Arc<Mutex<QueueState>>,
    mut live_rx: watch::Receiver<Option<Arc<u32>>>,
    mut interactive_rx: watch::Receiver<usize>,
) -> tokio::task::JoinHandle<()> {
    let mut queue_rx = lock(&queue_state).subscribe_activity();
    tokio::spawn(async move {
        let should_yield = |ctrl: &ControlState,
                            live: &Option<Arc<u32>>,
                            interactive: usize,
                            queue_state: &Arc<Mutex<QueueState>>| {
            ctrl.closing
                || !ctrl.enabled
                || ctrl.open_game.as_deref() != Some(game_id.as_str())
                || live.is_some()
                || interactive > 0
                || !queue_idle(queue_state)
        };
        loop {
            if should_yield(
                &control_rx.borrow(),
                &live_rx.borrow(),
                *interactive_rx.borrow(),
                &queue_state,
            ) {
                let _ = cancel_tx.send(true);
                return;
            }
            tokio::select! {
                res = control_rx.changed() => if res.is_err() { let _ = cancel_tx.send(true); return; },
                res = queue_rx.changed() => if res.is_err() { let _ = cancel_tx.send(true); return; },
                res = live_rx.changed() => if res.is_err() { let _ = cancel_tx.send(true); return; },
                res = interactive_rx.changed() => if res.is_err() { let _ = cancel_tx.send(true); return; },
            }
        }
    })
}

async fn load_game_and_evals(archive: &Arc<Mutex<Archive>>, id: &str) -> Option<(Game, GameEvals)> {
    let archive = Arc::clone(archive);
    let game_id = GameId(id.to_string());
    tokio::task::spawn_blocking(move || {
        let archive = lock(&archive);
        let game = archive.get_game(&game_id).ok().flatten()?;
        // Only deepen games that already have a stored analysis and evaluations.
        archive.get_analysis(&game.id, None).ok().flatten()?;
        let evals = archive.get_evals(&game.id, None).ok().flatten()?;
        Some((game, evals))
    })
    .await
    .ok()
    .flatten()
}

async fn store_continuous_pass(
    archive: &Arc<Mutex<Archive>>,
    game: &Game,
    settings: &Settings,
    evals: &GameEvals,
) -> Result<bool, String> {
    let options = GradeOptions {
        accuracy_method: settings.accuracy_method,
        turning_points: settings.turning_point_layer,
        boundary_margin_ep: settings.boundary_margin_ep(),
    };
    let game_cloned = game.clone();
    let evals_cloned = evals.clone();
    let archive = Arc::clone(archive);
    tokio::task::spawn_blocking(move || {
        let analysis = grade_game(
            &game_cloned,
            &evals_cloned,
            &crate::commands::grade_context(&game_cloned),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| format!("grading failed: {error}"))?;
        lock(&archive)
            .put_game_analysis(&game_cloned, &evals_cloned, Some(&analysis))
            .map_err(|error| format!("archive write failed: {error}"))
    })
    .await
    .map_err(|error| format!("grading task failed: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{AnalysisPhase, AnalysisProgress, AnalysisQueue, BoxFuture};
    use crate::settings::AnalysisDepth;
    use crate::testing;
    use openply_core::{Line, PositionEval, Score};
    use openply_engine::analyze::game_positions;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FixedSettings(Mutex<Settings>);
    impl SettingsSource for FixedSettings {
        fn settings(&self) -> Settings {
            lock(&self.0).clone()
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        continuous: Mutex<Vec<ContinuousStatus>>,
    }

    impl EventSink for RecordingSink {
        fn analysis_progress(&self, _progress: &AnalysisProgress) {}
        fn continuous_status(&self, status: &ContinuousStatus) {
            lock(&self.continuous).push(status.clone());
        }
    }

    /// Fake runner that simulates pass execution with a configurable delay per position so tests
    /// can observe immediate yielding and clean completion.
    struct SlowContinuousRunner {
        delay: Duration,
        started: AtomicUsize,
        cancelled: AtomicUsize,
        completed: AtomicUsize,
    }

    impl SlowContinuousRunner {
        fn new(delay: Duration) -> Arc<Self> {
            Arc::new(SlowContinuousRunner {
                delay,
                started: AtomicUsize::new(0),
                cancelled: AtomicUsize::new(0),
                completed: AtomicUsize::new(0),
            })
        }
    }

    impl Runner for SlowContinuousRunner {
        fn analyse<'a>(
            &'a self,
            request: AnalyseRequest<'a>,
            progress: mpsc::UnboundedSender<Progress>,
            mut cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                let pass = &request.passes[0];
                let depth = pass_target_depth(pass);
                let search_ms = pass_search_ms(pass);
                let fens = game_positions(request.game).unwrap();
                for idx in 0..fens.len() {
                    if *cancel.borrow() {
                        self.cancelled.fetch_add(1, Ordering::SeqCst);
                        return Err(EngineError::Cancelled);
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(self.delay) => {}
                        _ = cancel.changed() => {
                            if *cancel.borrow() {
                                self.cancelled.fetch_add(1, Ordering::SeqCst);
                                return Err(EngineError::Cancelled);
                            }
                        }
                    }
                    let _ = progress.send(Progress::Position {
                        pass: 0,
                        index: idx,
                        total: fens.len(),
                    });
                }
                let positions: Vec<PositionEval> = fens
                    .iter()
                    .enumerate()
                    .map(|(index, fen)| {
                        let next = request.game.moves.get(index).map(|m| m.uci.clone());
                        let lines = next
                            .map(|uci| {
                                vec![Line {
                                    uci: uci.clone(),
                                    score: Score::Cp(20),
                                    pv: vec![uci],
                                    depth,
                                    nodes: None,
                                }]
                            })
                            .unwrap_or_default();
                        let empty = lines.is_empty();
                        PositionEval {
                            fen: fen.clone(),
                            depth: if empty { 0 } else { depth },
                            lines,
                            source: Some(openply_core::Backend::Desktop),
                            search_ms: if empty { None } else { search_ms },
                        }
                    })
                    .collect();
                let evals = GameEvals {
                    game_id: request.game.id.clone(),
                    profile: testing::profile(),
                    positions,
                };
                self.completed.fetch_add(1, Ordering::SeqCst);
                let _ = progress.send(Progress::PassDone {
                    pass: 0,
                    evals: evals.clone(),
                    searched: (0..fens.len()).collect(),
                });
                Ok(evals)
            })
        }
    }

    #[test]
    fn next_continuous_pass_advances_depth_and_time_and_stops_at_max() {
        let (game, mut evals) = testing::analysed_fixture();
        let _ = game;
        let depth_settings = Settings::default();
        let pass = next_continuous_pass(&evals, &depth_settings).unwrap();
        assert_eq!(pass.limit, SearchLimit::Depth(14));
        assert_eq!(pass.multipv, 3);

        // In Time mode, advances both min_depth AND search time.
        for pos in &mut evals.positions {
            if !pos.lines.is_empty() {
                pos.search_ms = Some(2_000);
            }
        }
        let time_settings = Settings {
            analysis_limit_mode: Some(AnalysisLimitMode::Time),
            ..Settings::default()
        };
        let timed_pass = next_continuous_pass(&evals, &time_settings).unwrap();
        assert_eq!(
            timed_pass.limit,
            SearchLimit::TimeWithMinDepth {
                ms: 4_000,
                min_depth: 14,
            }
        );

        // At CONTINUOUS_MAX_DEPTH, returns None.
        for pos in &mut evals.positions {
            if !pos.lines.is_empty() {
                pos.depth = CONTINUOUS_MAX_DEPTH;
            }
        }
        assert!(next_continuous_pass(&evals, &depth_settings).is_none());
        assert!(next_continuous_pass(&evals, &time_settings).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn continuous_deepening_yields_to_queued_work_and_stops_on_leaving_review() {
        let (_dir, archive, game, _analysis) = testing::archive_with_analysis();
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(RecordingSink::default());
        let (queue, _jobs, queue_state) = AnalysisQueue::new(sink.clone());
        let engine = Arc::new(EngineState::new());
        let runner = SlowContinuousRunner::new(Duration::from_millis(25));
        let deepener = ContinuousDeepener::new(true);
        let (live_tx, live_rx) = watch::channel(None);
        let local_cache = queue.local_cache();
        let settings = Arc::new(FixedSettings(Mutex::new(Settings {
            infinite_review: Some(true),
            ..Settings::default()
        })));

        let handle = tokio::spawn(run(ContinuousContext {
            deepener: deepener.clone(),
            archive: archive.clone(),
            runner: runner.clone(),
            events: sink.clone(),
            settings,
            queue_state: queue_state.clone(),
            engine: engine.clone(),
            local_cache,
            live_search: live_rx,
        }));

        // Opening the game starts continuous deepening.
        deepener.set_open_game(Some(game.id.as_str().to_string()));
        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.started.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("continuous deepening started");
        assert!(deepener.is_active());

        // Queueing another game causes an immediate yield (cancel of the in-flight pass).
        queue.request("other:game", AnalysisDepth::Fast);
        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.cancelled.load(Ordering::SeqCst) == 0 || deepener.is_active() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("yielded to queued game");
        assert!(!deepener.is_active());

        // Cancelling the queued game lets continuous deepening resume and finish a pass.
        queue.cancel("other:game");
        tokio::time::timeout(Duration::from_secs(3), async {
            while runner.completed.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("resumed and completed a pass");
        let stored_depth = lock(&archive)
            .get_analysis(&game.id, None)
            .unwrap()
            .unwrap()
            .depth;
        assert!(stored_depth >= 14, "stored depth advanced: {stored_depth}");

        // Live board search also yields immediately.
        let _ = live_tx.send(Some(Arc::new(1)));
        tokio::time::timeout(Duration::from_secs(2), async {
            while deepener.is_active() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("yielded to live board search");
        let _ = live_tx.send(None);

        // Leaving review stops continuous deepening cleanly.
        deepener.set_open_game(None);
        tokio::time::timeout(Duration::from_secs(2), async {
            while deepener.is_active() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("stopped on leaving review");
        let completed_at_leave = runner.completed.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(runner.completed.load(Ordering::SeqCst), completed_at_leave);

        deepener.close();
        handle.await.unwrap();
        let _ = AnalysisPhase::Complete;
    }
}
