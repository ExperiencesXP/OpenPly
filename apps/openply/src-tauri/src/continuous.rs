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

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openply_analysis::{GradeOptions, grade_game};
use openply_core::archive::Archive;
use openply_core::{Game, GameEvals, GameId, PositionEval, evals_search_ms};
use openply_engine::EngineError;
use openply_engine::analyze::{AnalysisOrderConfig, Pass, PassOrder, Progress};
use openply_engine::ladder::{AnalysisLimitMode, MAX_TIME_MS};
use openply_engine::options::eval_fingerprint_of;
use openply_engine::process::SearchLimit;
use openply_engine::timed::{merge_eval_preserving_depth, time_ceiling};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::engine::EngineState;
use crate::local_cache::{LocalEvalCache, profile_cache_key};
use crate::queue::{AnalyseRequest, EventSink, QueueState, Runner, SettingsSource};
use crate::settings::Settings;

/// Sane upper depth bound so continuous deepening does not spin indefinitely.
pub const CONTINUOUS_MAX_DEPTH: u16 = 40;
/// Time budget (ms) of the second attempt at positions a depth pass could not finish. Its ceiling
/// is the longest a position is ever searched.
const DEPTH_RETRY_MS: u64 = 20_000;
/// Minimum depth step per continuous pass.
const DEPTH_STEP: u16 = 2;
/// MultiPV width used by continuous deepening (full 3-line review depth).
const CONTINUOUS_MULTIPV: u16 = 3;
/// Throttle interval for mid-pass position progress updates.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(120);

/// Phase of continuous open-game deepening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinuousPhase {
    #[default]
    Off,
    Idle,
    Running,
    Yielded,
    MaxReached,
}

/// Live status of continuous deepening, emitted on the `continuous-analysis` event and returned by
/// `continuous_status`. Matches `spec/continuous-status-contract.json` and
/// `apps/openply/ui/src/data/appTypes.ts#ContinuousStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuousStatus {
    pub phase: ContinuousPhase,
    pub game_id: Option<String>,
    /// Stored guaranteed depth of the open game (or 0 when none).
    pub current_depth: u16,
    /// Target depth of the pass currently running, or `None` when not running.
    pub target_depth: Option<u16>,
    /// Time budget per position (ms) of the pass currently running in Time mode; on
    /// `pass_completed` and `max_reached` the stored `search_ms`, if any. `None` otherwise.
    pub target_ms: Option<u64>,
    /// 0-based index of the position just completed in the current pass, or `None` when not running.
    pub index: Option<usize>,
    /// Total positions in the open game (0 when none).
    pub total: usize,
    /// True on the single event announcing that a pass finished and was stored in the archive.
    pub pass_completed: bool,
}

impl ContinuousStatus {
    pub fn off() -> Self {
        Self::default()
    }

    pub fn idle(game_id: Option<String>, current_depth: u16, total: usize) -> Self {
        Self {
            phase: ContinuousPhase::Idle,
            game_id,
            current_depth,
            target_depth: None,
            target_ms: None,
            index: None,
            total,
            pass_completed: false,
        }
    }

    pub fn yielded(game_id: String, current_depth: u16, total: usize) -> Self {
        Self {
            phase: ContinuousPhase::Yielded,
            game_id: Some(game_id),
            current_depth,
            target_depth: None,
            target_ms: None,
            index: None,
            total,
            pass_completed: false,
        }
    }

    pub fn max_reached(
        game_id: String,
        current_depth: u16,
        target_ms: Option<u64>,
        total: usize,
    ) -> Self {
        Self {
            phase: ContinuousPhase::MaxReached,
            game_id: Some(game_id),
            current_depth,
            target_depth: None,
            target_ms,
            index: None,
            total,
            pass_completed: false,
        }
    }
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
            status: Mutex::new(if enabled {
                ContinuousStatus::idle(None, 0, 0)
            } else {
                ContinuousStatus::off()
            }),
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

    /// Wake the continuous loop after settings (e.g. limit mode, time limits, or engine options)
    /// changed.
    pub fn notify_settings_changed(&self) {
        self.control.send_modify(|state| {
            state.generation = state.generation.wrapping_add(1);
        });
    }

    /// Wake the continuous loop when `game_id` changed in the archive (e.g. a PGN edit or
    /// regrade), if it is the game currently open in Review.
    pub fn notify_game_changed(&self, game_id: &str) {
        self.control.send_if_modified(|state| {
            if state.open_game.as_deref() != Some(game_id) {
                return false;
            }
            state.generation = state.generation.wrapping_add(1);
            true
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
        self.status.lock().unwrap_or_else(|e| e.into_inner()).phase == ContinuousPhase::Running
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

/// Positions finished in passes that were interrupted, so the next attempt at the same game goes on
/// from there. Without this, a user who keeps stepping away would never see a long pass finish.
#[derive(Default)]
struct Unfinished {
    engine: Option<PathBuf>,
    /// Fingerprint of the evaluation-affecting options the positions were searched with.
    options: String,
    games: HashMap<String, HashMap<usize, PositionEval>>,
}

/// Most games whose interrupted work is remembered at once.
const UNFINISHED_GAMES: usize = 16;

impl Unfinished {
    /// Results of another engine, or of other engine options, must not be mixed in.
    fn use_engine(&mut self, engine: Option<&PathBuf>, options: &str) {
        if self.engine.as_ref() != engine || self.options != options {
            self.engine = engine.cloned();
            self.options = options.to_string();
            self.games.clear();
        }
    }

    fn keep(&mut self, game_id: &str, finished: HashMap<usize, PositionEval>) {
        if finished.is_empty() {
            return;
        }
        if !self.games.contains_key(game_id) && self.games.len() >= UNFINISHED_GAMES {
            self.games.clear();
        }
        self.games
            .entry(game_id.to_string())
            .or_default()
            .extend(finished);
    }

    /// `stored`, with every remembered position that is not shallower than the stored one.
    fn seed(&self, game_id: &str, stored: &[PositionEval]) -> Vec<PositionEval> {
        let Some(finished) = self.games.get(game_id) else {
            return stored.to_vec();
        };
        stored
            .iter()
            .enumerate()
            .map(|(index, eval)| match finished.get(&index) {
                Some(done) if done.fen == eval.fen => merge_eval_preserving_depth(
                    Some(eval),
                    done.clone(),
                    usize::from(CONTINUOUS_MULTIPV),
                ),
                _ => eval.clone(),
            })
            .collect()
    }
}

/// The positions of `stored` without their results, for a pass that has to search all of them.
fn without_results(stored: &[PositionEval]) -> Vec<PositionEval> {
    stored
        .iter()
        .map(|eval| PositionEval {
            fen: eval.fen.clone(),
            depth: 0,
            lines: Vec::new(),
            source: None,
            search_ms: None,
        })
        .collect()
}

/// True when a finished pass got the game further. A position that cannot reach the next depth
/// within the longest time would otherwise make the same empty pass run again at once, forever.
fn made_progress(before: &[PositionEval], after: &[PositionEval]) -> bool {
    before
        .iter()
        .zip(after)
        .any(|(old, new)| new.depth > old.depth || new.search_ms > old.search_ms)
}

struct RunningGuard(watch::Sender<bool>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

/// Compute the next pass: deeper than the shallowest position that can still get further (and in
/// Time mode also longer than the stored time budget). `None` once every position reached
/// [`CONTINUOUS_MAX_DEPTH`] or used up the longest time, so one hard position never holds back the
/// rest and the passes always come to an end.
pub fn next_continuous_pass(evals: &GameEvals, settings: &Settings) -> Option<Pass> {
    let budgets = match settings.effective_limit_mode() {
        // Without a time of their own, depth passes stop a position at the ceiling (30 s, then
        // 120 s), which keeps its best completed result.
        AnalysisLimitMode::Depth => [0, DEPTH_RETRY_MS],
        AnalysisLimitMode::Time => {
            let stored_ms = evals_search_ms(&evals.positions).unwrap_or(0);
            let next_ms = if stored_ms == 0 {
                settings.ladder_time_limits().fast_ms.max(1_000)
            } else {
                stored_ms.saturating_mul(2).clamp(1_000, MAX_TIME_MS)
            };
            [next_ms, MAX_TIME_MS]
        }
    };
    budgets.into_iter().find_map(|ms| {
        let ceiling_ms = time_ceiling(ms).as_millis() as u64;
        let shallowest = evals
            .positions
            .iter()
            .filter(|p| !p.lines.is_empty() && p.depth < CONTINUOUS_MAX_DEPTH)
            .filter(|p| p.search_ms.unwrap_or(0) < ceiling_ms)
            .map(|p| p.depth)
            .min()?;
        Some(Pass {
            limit: SearchLimit::TimeWithMinDepth {
                ms,
                min_depth: (shallowest + DEPTH_STEP).min(CONTINUOUS_MAX_DEPTH),
            },
            multipv: CONTINUOUS_MULTIPV,
        })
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
        SearchLimit::TimeWithMinDepth { ms, .. } if ms > 0 => Some(ms),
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
    let mut chosen_rx = ctx.engine.subscribe_chosen();

    tokio::select! {
        () = ctx.engine.discovery_finished() => {}
        _ = control_rx.wait_for(|state| state.closing) => return,
    }

    // Track (game_id, control generation, queue activity, engine choice sequence) we cannot deepen
    // further (missing, unanalysed, max depth, stuck, or engine error) so we sleep cleanly without
    // spinning, yet wake at once on queue completion, PGN edits, settings or engine changes. The
    // status it settled with is shown again after yielding.
    let mut settled_for: Option<((String, u64, u64, u64), ContinuousStatus)> = None;
    let mut unfinished = Unfinished::default();

    loop {
        control_rx.mark_unchanged();
        queue_rx.mark_unchanged();
        live_rx.mark_unchanged();
        interactive_rx.mark_unchanged();
        chosen_rx.mark_unchanged();

        let ctrl = control_rx.borrow().clone();
        let queue_activity = *queue_rx.borrow();
        let chosen_seq = *chosen_rx.borrow();
        if ctrl.closing {
            ctx.deepener.publish(&ctx.events, ContinuousStatus::off());
            return;
        }

        if !ctrl.enabled {
            ctx.deepener.publish(&ctx.events, ContinuousStatus::off());
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
                &mut chosen_rx,
            )
            .await;
            continue;
        }

        let Some(game_id) = ctrl.open_game.clone() else {
            ctx.deepener
                .publish(&ctx.events, ContinuousStatus::idle(None, 0, 0));
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
                &mut chosen_rx,
            )
            .await;
            continue;
        };

        let busy_elsewhere = !queue_idle(&ctx.queue_state)
            || live_rx.borrow().is_some()
            || *interactive_rx.borrow() > 0;
        if busy_elsewhere {
            let prev = ctx.deepener.status();
            let (prev_depth, prev_total) = if prev.game_id.as_deref() == Some(game_id.as_str()) {
                (prev.current_depth, prev.total)
            } else {
                (0, 0)
            };
            ctx.deepener.publish(
                &ctx.events,
                ContinuousStatus::yielded(game_id, prev_depth, prev_total),
            );
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
                &mut chosen_rx,
            )
            .await;
            continue;
        }

        let settle_key = (game_id.clone(), ctrl.generation, queue_activity, chosen_seq);
        if let Some((_, status)) = settled_for.as_ref().filter(|(key, _)| *key == settle_key) {
            ctx.deepener.publish(&ctx.events, status.clone());
            wait_for_change(
                &mut control_rx,
                &mut queue_rx,
                &mut live_rx,
                &mut interactive_rx,
                &mut chosen_rx,
            )
            .await;
            continue;
        }

        let settings = ctx.settings.settings();
        let loaded = load_game_and_evals(&ctx.archive, &game_id).await;
        let Some((game, evals)) = loaded else {
            ctx.deepener
                .publish(&ctx.events, ContinuousStatus::idle(Some(game_id), 0, 0));
            settled_for = Some((settle_key, ctx.deepener.status()));
            continue;
        };

        let total = game.moves.len() + 1;
        let current_depth = guaranteed_depth(&evals.positions);
        let Some(next_pass) = next_continuous_pass(&evals, &settings) else {
            let search_ms = evals_search_ms(&evals.positions);
            ctx.deepener.publish(
                &ctx.events,
                ContinuousStatus::max_reached(game_id, current_depth, search_ms, total),
            );
            settled_for = Some((settle_key, ctx.deepener.status()));
            continue;
        };

        let target_depth = pass_target_depth(&next_pass);
        // A depth pass has no time of its own to show.
        let target_ms = match settings.effective_limit_mode() {
            AnalysisLimitMode::Time => pass_search_ms(&next_pass),
            AnalysisLimitMode::Depth => None,
        };
        ctx.deepener.publish(
            &ctx.events,
            ContinuousStatus {
                phase: ContinuousPhase::Running,
                game_id: Some(game_id.clone()),
                current_depth,
                target_depth: Some(target_depth),
                target_ms,
                index: None,
                total,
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
        // As in the queue, only the options count: results made with others are not mixed in, and an
        // engine update keeps them.
        let profile_key = ctx.runner.profile_key(engine_path.as_deref()).await;
        let stored_options = eval_fingerprint_of(&evals.profile.weights_hash);
        let options = profile_key
            .as_deref()
            .map_or(stored_options, eval_fingerprint_of);
        let stored_matches = options == stored_options;
        unfinished.use_engine(engine_path.as_ref(), options);
        let seed = if stored_matches {
            unfinished.seed(&game_id, &evals.positions)
        } else {
            unfinished.seed(&game_id, &without_results(&evals.positions))
        };
        let passes = [next_pass.clone()];
        let request = AnalyseRequest {
            game: &game,
            passes: &passes,
            seed: &seed,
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
        let mut finished: HashMap<usize, PositionEval> = HashMap::new();
        let outcome = loop {
            tokio::select! {
                message = progress_rx.recv(), if !drained => match message {
                    Some(Progress::Position { index, total, .. }) => {
                        if !*cancel_rx.borrow() && last_emit.elapsed() >= PROGRESS_THROTTLE {
                            last_emit = Instant::now();
                            let clamped = if total > 0 { index.min(total - 1) } else { 0 };
                            ctx.deepener.publish(
                                &ctx.events,
                                ContinuousStatus {
                                    phase: ContinuousPhase::Running,
                                    game_id: Some(game_id.clone()),
                                    current_depth,
                                    target_depth: Some(target_depth),
                                    target_ms,
                                    index: Some(clamped),
                                    total,
                                    pass_completed: false,
                                },
                            );
                        }
                    }
                    Some(Progress::PassDone { searched, .. }) => {
                        searched_indices = searched;
                    }
                    Some(Progress::Eval { index, eval, .. }) => {
                        finished.insert(index, eval);
                    }
                    None => drained = true,
                },
                result = &mut analyse => break result,
            }
        };
        while let Ok(message) = progress_rx.try_recv() {
            match message {
                Progress::PassDone { searched, .. } => searched_indices = searched,
                Progress::Eval { index, eval, .. } => {
                    finished.insert(index, eval);
                }
                Progress::Position { .. } => {}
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
                        unfinished.games.remove(&game_id);
                        let reached_max = new_depth >= CONTINUOUS_MAX_DEPTH;
                        let stuck = stored_matches
                            && !made_progress(&evals.positions, &new_evals.positions);
                        ctx.deepener.publish(
                            &ctx.events,
                            ContinuousStatus {
                                phase: if reached_max {
                                    ContinuousPhase::MaxReached
                                } else {
                                    ContinuousPhase::Idle
                                },
                                game_id: Some(game_id.clone()),
                                current_depth: new_depth,
                                target_depth: None,
                                target_ms: new_ms,
                                index: None,
                                total,
                                pass_completed: true,
                            },
                        );
                        if reached_max || stuck {
                            settled_for = Some((settle_key, ctx.deepener.status()));
                        }
                    }
                    Ok(false) => {
                        // Game was edited underneath; stop cleanly until something changes.
                        ctx.deepener.publish(
                            &ctx.events,
                            ContinuousStatus::idle(Some(game_id), current_depth, total),
                        );
                        settled_for = Some((settle_key, ctx.deepener.status()));
                    }
                    Err(error) => {
                        tracing::warn!(game = %game_id, %error, "continuous deepening could not store pass");
                        ctx.deepener.publish(
                            &ctx.events,
                            ContinuousStatus::idle(Some(game_id), current_depth, total),
                        );
                        settled_for = Some((settle_key, ctx.deepener.status()));
                    }
                }
            }
            Ok(_) | Err(EngineError::Cancelled) => {
                unfinished.keep(&game_id, finished);
                let now_ctrl = control_rx.borrow().clone();
                let next_status = if !now_ctrl.enabled || now_ctrl.closing {
                    ContinuousStatus::off()
                } else if now_ctrl.open_game.as_deref() == Some(game_id.as_str())
                    && (!queue_idle(&ctx.queue_state)
                        || live_rx.borrow().is_some()
                        || *interactive_rx.borrow() > 0)
                {
                    ContinuousStatus::yielded(game_id, current_depth, total)
                } else {
                    ContinuousStatus::idle(now_ctrl.open_game, 0, 0)
                };
                ctx.deepener.publish(&ctx.events, next_status);
            }
            Err(error) => {
                // Keep whatever positions finished before the engine error so the next attempt
                // picks up from them instead of throwing the work away.
                unfinished.keep(&game_id, finished);
                tracing::debug!(game = %game_id, %error, "continuous deepening stopped on engine error");
                ctx.deepener.publish(
                    &ctx.events,
                    ContinuousStatus::idle(Some(game_id), current_depth, total),
                );
                settled_for = Some((settle_key, ctx.deepener.status()));
            }
        }
    }
}

async fn wait_for_change(
    control_rx: &mut watch::Receiver<ControlState>,
    queue_rx: &mut watch::Receiver<u64>,
    live_rx: &mut watch::Receiver<Option<Arc<u32>>>,
    interactive_rx: &mut watch::Receiver<usize>,
    chosen_rx: &mut watch::Receiver<u64>,
) {
    tokio::select! {
        _ = control_rx.changed() => {}
        _ = queue_rx.changed() => {}
        _ = live_rx.changed() => {}
        _ = interactive_rx.changed() => {}
        _ = chosen_rx.changed() => {}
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
    use openply_engine::timed::satisfies_limit_eval;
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
        // Depth-mode continuous passes use a zero-ms bounded limit so a single stuck position
        // hits the safety ceiling instead of stalling or failing the whole pass.
        assert_eq!(
            pass.limit,
            SearchLimit::TimeWithMinDepth {
                ms: 0,
                min_depth: 14,
            }
        );
        assert_eq!(pass_search_ms(&pass), None);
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

    #[test]
    fn positions_out_of_time_do_not_hold_back_the_others_and_the_passes_end() {
        for mode in [AnalysisLimitMode::Depth, AnalysisLimitMode::Time] {
            let settings = Settings {
                analysis_limit_mode: Some(mode),
                ..Settings::default()
            };
            let (_, mut evals) = testing::analysed_fixture();
            let mut passes = 0;
            // Position 0 never gets past depth 20 and always runs into the ceiling.
            while let Some(pass) = next_continuous_pass(&evals, &settings) {
                passes += 1;
                assert!(passes < 60, "{mode:?} passes must end");
                let SearchLimit::TimeWithMinDepth { ms, min_depth } = pass.limit else {
                    panic!("unexpected limit");
                };
                let before = evals.positions.clone();
                for (index, p) in evals.positions.iter_mut().enumerate() {
                    if p.lines.is_empty() || satisfies_limit_eval(pass.limit, p) {
                        continue;
                    }
                    if index == 0 && min_depth > 20 {
                        p.search_ms = Some(time_ceiling(ms).as_millis() as u64);
                    } else {
                        p.depth = min_depth;
                        p.search_ms = (ms > 0).then_some(ms);
                    }
                }
                assert!(made_progress(&before, &evals.positions), "{mode:?}");
            }
            assert_eq!(evals.positions[0].depth, 20);
            assert_eq!(evals.positions[0].search_ms, Some(120_000));
            assert!(
                evals.positions[1..]
                    .iter()
                    .all(|p| p.lines.is_empty() || p.depth == CONTINUOUS_MAX_DEPTH),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn interrupted_positions_seed_the_next_attempt_of_the_same_game_and_engine() {
        let (_, evals) = testing::analysed_fixture();
        let mut deeper = evals.positions[0].clone();
        deeper.depth = 26;
        let mut shallower = evals.positions[1].clone();
        shallower.depth = 2;
        let first = PathBuf::from("first");
        let mut unfinished = Unfinished::default();
        unfinished.use_engine(Some(&first), "");
        unfinished.keep("a", HashMap::from([(0, deeper), (1, shallower)]));

        let seed = unfinished.seed("a", &evals.positions);
        assert_eq!(seed.len(), evals.positions.len());
        assert_eq!(seed[0].depth, 26);
        assert_eq!(seed[1].depth, evals.positions[1].depth, "never shallower");
        assert_eq!(unfinished.seed("b", &evals.positions), evals.positions);

        unfinished.use_engine(Some(&first), "");
        assert_eq!(unfinished.seed("a", &evals.positions)[0].depth, 26);
        unfinished.use_engine(Some(&first), "other-options");
        assert_eq!(unfinished.seed("a", &evals.positions), evals.positions);

        let again = HashMap::from([(0, seed[0].clone())]);
        unfinished.keep("a", again);
        unfinished.use_engine(Some(&PathBuf::from("second")), "other-options");
        assert_eq!(unfinished.seed("a", &evals.positions), evals.positions);
    }

    #[test]
    fn a_pass_that_changes_nothing_is_not_progress() {
        let (_, evals) = testing::analysed_fixture();
        let before = evals.positions;
        assert!(!made_progress(&before, &before));
        let mut longer = before.clone();
        for eval in &mut longer {
            eval.search_ms = Some(1_000);
        }
        assert!(made_progress(&before, &longer));
        let mut deeper = before.clone();
        for eval in &mut deeper {
            eval.depth += 2;
        }
        assert!(made_progress(&before, &deeper));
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
        let stored_depth = || {
            lock(&archive)
                .get_analysis(&game.id, None)
                .unwrap()
                .unwrap()
                .depth
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            while stored_depth() < 14 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("resumed, completed and stored a pass");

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

    #[test]
    fn continuous_status_matches_shared_contract_fixture() {
        let raw = include_str!("../../../../spec/continuous-status-contract.json");
        let fixture: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(raw).expect("valid contract JSON");
        let cases: [(&str, ContinuousStatus); 7] = [
            ("off", ContinuousStatus::off()),
            ("idle", ContinuousStatus::idle(None, 0, 0)),
            (
                "runningDepth",
                ContinuousStatus {
                    phase: ContinuousPhase::Running,
                    game_id: Some("lichess:abc123".into()),
                    current_depth: 18,
                    target_depth: Some(20),
                    target_ms: None,
                    index: Some(14),
                    total: 40,
                    pass_completed: false,
                },
            ),
            (
                "runningTime",
                ContinuousStatus {
                    phase: ContinuousPhase::Running,
                    game_id: Some("lichess:abc123".into()),
                    current_depth: 15,
                    target_depth: Some(17),
                    target_ms: Some(4000),
                    index: Some(19),
                    total: 40,
                    pass_completed: false,
                },
            ),
            (
                "yielded",
                ContinuousStatus::yielded("lichess:abc123".into(), 18, 40),
            ),
            (
                "passCompletedTime",
                ContinuousStatus {
                    phase: ContinuousPhase::Idle,
                    game_id: Some("lichess:abc123".into()),
                    current_depth: 17,
                    target_depth: None,
                    target_ms: Some(4000),
                    index: None,
                    total: 40,
                    pass_completed: true,
                },
            ),
            (
                "maxReached",
                ContinuousStatus::max_reached("lichess:abc123".into(), 40, Some(8000), 40),
            ),
        ];
        assert_eq!(fixture.len(), cases.len(), "every contract case covered");
        for (name, status) in cases {
            let expected = fixture
                .get(name)
                .unwrap_or_else(|| panic!("missing contract case {name}"));
            let serialized = serde_json::to_value(&status).unwrap();
            assert_eq!(&serialized, expected, "contract mismatch for {name}");
            let roundtrip: ContinuousStatus = serde_json::from_value(expected.clone()).unwrap();
            assert_eq!(roundtrip, status, "deserialization mismatch for {name}");
        }
    }

    struct FailOnceRunner {
        attempts: AtomicUsize,
        seen_seed_depths: Mutex<Vec<Vec<u16>>>,
    }

    impl Runner for FailOnceRunner {
        fn analyse<'a>(
            &'a self,
            request: AnalyseRequest<'a>,
            progress: mpsc::UnboundedSender<Progress>,
            _cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async move {
                let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
                let depths: Vec<u16> = request.seed.iter().map(|p| p.depth).collect();
                lock(&self.seen_seed_depths).push(depths);
                let fens = game_positions(request.game).unwrap();
                let target_depth = pass_target_depth(&request.passes[0]);
                let make_eval = |index: usize, fen: &str, depth: u16| {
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
                        fen: fen.to_string(),
                        depth: if empty { 0 } else { depth },
                        lines,
                        source: Some(openply_core::Backend::Desktop),
                        search_ms: None,
                    }
                };
                if attempt == 0 {
                    // Finish position 0 and report it via Progress::Eval before failing with an
                    // engine timeout.
                    let _ = progress.send(Progress::Eval {
                        pass: 0,
                        index: 0,
                        eval: make_eval(0, &fens[0], target_depth),
                    });
                    return Err(EngineError::Timeout(1_000));
                }
                let positions: Vec<PositionEval> = fens
                    .iter()
                    .enumerate()
                    .map(|(i, fen)| make_eval(i, fen, target_depth))
                    .collect();
                let evals = GameEvals {
                    game_id: request.game.id.clone(),
                    profile: testing::profile(),
                    positions,
                };
                let _ = progress.send(Progress::PassDone {
                    pass: 0,
                    evals: evals.clone(),
                    searched: (0..fens.len()).collect(),
                });
                Ok(evals)
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn engine_error_keeps_finished_positions_and_wakes_on_queue_pgn_and_engine_change() {
        let (_dir, archive, game, _analysis) = testing::archive_with_analysis();
        let archive = Arc::new(Mutex::new(archive));
        let sink = Arc::new(RecordingSink::default());
        let (queue, _jobs, queue_state) = AnalysisQueue::new(sink.clone());
        let engine = Arc::new(EngineState::new());
        let runner = Arc::new(FailOnceRunner {
            attempts: AtomicUsize::new(0),
            seen_seed_depths: Mutex::new(Vec::new()),
        });
        let deepener = ContinuousDeepener::new(true);
        let (_live_tx, live_rx) = watch::channel(None);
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

        // Attempt 0 fails with Timeout after emitting Progress::Eval for position 0, then settles.
        deepener.set_open_game(Some(game.id.as_str().to_string()));
        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.attempts.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("initial attempt started");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            runner.attempts.load(Ordering::SeqCst),
            1,
            "settled cleanly after error without spinning"
        );

        // Waking via a PGN/game notification retries and passes the finished depth-14 position 0
        // from the failed attempt in the seed (same engine path).
        deepener.notify_game_changed(game.id.as_str());
        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.attempts.load(Ordering::SeqCst) < 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("woke on game change notification");
        let second_seed = lock(&runner.seen_seed_depths)[1].clone();
        assert_eq!(
            second_seed[0], 14,
            "position finished before engine error must be preserved in Unfinished"
        );

        // Now settle on an unanalysed game, then store its analysis and trigger a queue activity
        // bump (queue completion) -> must wake and run without touching control generation.
        let mut unanalysed = testing::game();
        unanalysed.id = GameId("lichess:unanalysed-wake".into());
        lock(&archive).upsert_game(&unanalysed).unwrap();
        deepener.set_open_game(Some(unanalysed.id.as_str().to_string()));
        tokio::time::sleep(Duration::from_millis(60)).await;
        let attempts_before_queue = runner.attempts.load(Ordering::SeqCst);

        // Store analysis for the unanalysed game and simulate queue activity completion.
        let (_, mut evals_for_new) = testing::analysed_fixture();
        evals_for_new.game_id = unanalysed.id.clone();
        let options = GradeOptions::default();
        let graded = grade_game(
            &unanalysed,
            &evals_for_new,
            &crate::commands::grade_context(&unanalysed),
            &options,
            crate::now_ms(),
        )
        .unwrap();
        lock(&archive)
            .put_evals_and_analysis(&evals_for_new, &graded)
            .unwrap();
        queue.request(unanalysed.id.as_str(), AnalysisDepth::Fast);
        queue.cancel(unanalysed.id.as_str());

        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.attempts.load(Ordering::SeqCst) <= attempts_before_queue {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("settled unanalysed game woke when queue finished");

        // Finally, verify a settled game wakes on engine path change (EngineState::choose).
        let mut unanalysed2 = testing::game();
        unanalysed2.id = GameId("lichess:engine-wake".into());
        lock(&archive).upsert_game(&unanalysed2).unwrap();
        deepener.set_open_game(Some(unanalysed2.id.as_str().to_string()));
        tokio::time::sleep(Duration::from_millis(60)).await;
        let attempts_before_engine = runner.attempts.load(Ordering::SeqCst);
        let mut evals_for_new2 = evals_for_new.clone();
        evals_for_new2.game_id = unanalysed2.id.clone();
        let graded2 = grade_game(
            &unanalysed2,
            &evals_for_new2,
            &crate::commands::grade_context(&unanalysed2),
            &options,
            crate::now_ms(),
        )
        .unwrap();
        lock(&archive)
            .put_evals_and_analysis(&evals_for_new2, &graded2)
            .unwrap();
        engine.choose(Some(PathBuf::from("/fake/stockfish-new")));

        tokio::time::timeout(Duration::from_secs(2), async {
            while runner.attempts.load(Ordering::SeqCst) <= attempts_before_engine {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("settled game woke when engine path changed");

        deepener.close();
        handle.await.unwrap();
    }

    /// Answers with fixed options and depth and remembers which seeds it was given.
    struct SeedRunner {
        options: &'static str,
        depth: Option<u16>,
        seeds: Mutex<Vec<Vec<PositionEval>>>,
    }

    impl Runner for SeedRunner {
        fn profile_key<'a>(
            &'a self,
            _engine_path: Option<&'a std::path::Path>,
        ) -> BoxFuture<'a, Option<String>> {
            Box::pin(async move { Some(profile_cache_key(&self.profile())) })
        }

        fn analyse<'a>(
            &'a self,
            request: AnalyseRequest<'a>,
            _progress: mpsc::UnboundedSender<Progress>,
            _cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async move {
                lock(&self.seeds).push(request.seed.to_vec());
                let depth = self
                    .depth
                    .unwrap_or_else(|| pass_target_depth(&request.passes[0]));
                let (_, mut evals) = testing::analysed_fixture();
                evals.game_id = request.game.id.clone();
                evals.profile = self.profile();
                for eval in evals.positions.iter_mut().filter(|e| !e.lines.is_empty()) {
                    eval.depth = depth;
                    for line in &mut eval.lines {
                        line.depth = depth;
                    }
                }
                Ok(evals)
            })
        }
    }

    impl SeedRunner {
        fn profile(&self) -> openply_core::EngineProfile {
            let mut profile = testing::profile();
            profile.weights_hash.push_str(self.options);
            profile
        }
    }

    struct Running {
        _dir: tempfile::TempDir,
        deepener: Arc<ContinuousDeepener>,
        runner: Arc<SeedRunner>,
        live: watch::Sender<Option<Arc<u32>>>,
        handle: tokio::task::JoinHandle<()>,
        _queue: Arc<AnalysisQueue>,
    }

    impl Running {
        fn start(options: &'static str, depth: Option<u16>) -> Running {
            let (dir, archive, game, _analysis) = testing::archive_with_analysis();
            let sink = Arc::new(RecordingSink::default());
            let (queue, _jobs, queue_state) = AnalysisQueue::new(sink.clone());
            let queue = Arc::new(queue);
            let runner = Arc::new(SeedRunner {
                options,
                depth,
                seeds: Mutex::default(),
            });
            let deepener = ContinuousDeepener::new(true);
            let (live, live_rx) = watch::channel(None);
            deepener.set_open_game(Some(game.id.0.clone()));
            let handle = tokio::spawn(run(ContinuousContext {
                deepener: deepener.clone(),
                archive: Arc::new(Mutex::new(archive)),
                runner: runner.clone(),
                events: sink,
                settings: Arc::new(FixedSettings(Mutex::new(Settings::default()))),
                queue_state,
                engine: Arc::new(EngineState::new()),
                local_cache: queue.local_cache(),
                live_search: live_rx,
            }));
            Running {
                _dir: dir,
                deepener,
                runner,
                live,
                handle,
                _queue: queue,
            }
        }

        async fn until(&self, phase: ContinuousPhase) {
            tokio::time::timeout(Duration::from_secs(10), async {
                while self.deepener.status().phase != phase {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{phase:?}, still {:?}", self.deepener.status()));
        }

        async fn stop(self) {
            self.deepener.close();
            self.handle.await.unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finished_game_says_so_again_after_a_live_search() {
        let running = Running::start("", Some(CONTINUOUS_MAX_DEPTH));
        running.until(ContinuousPhase::MaxReached).await;
        let finished = running.deepener.status();
        running.live.send_replace(Some(Arc::new(1)));
        running.until(ContinuousPhase::Yielded).await;
        running.live.send_replace(None);
        running.until(ContinuousPhase::MaxReached).await;
        assert_eq!(running.deepener.status(), finished);
        assert_eq!(
            lock(&running.runner.seeds).len(),
            1,
            "nothing searched again"
        );
        running.stop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn results_of_other_engine_options_are_searched_again_instead_of_mixed_in() {
        for (options, kept) in [("+opts:syzygy", false), ("", true)] {
            let running = Running::start(options, None);
            running.until(ContinuousPhase::MaxReached).await;
            let seeds = lock(&running.runner.seeds).clone();
            assert!(seeds.len() > 1);
            let searched = |seed: &[PositionEval]| seed.iter().any(|eval| !eval.lines.is_empty());
            assert_eq!(searched(&seeds[0]), kept, "{options}");
            assert!(searched(&seeds[1]), "its own results are built on");
            running.stop().await;
        }
    }
}
