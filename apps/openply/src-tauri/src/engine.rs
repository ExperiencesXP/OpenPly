//! Engine discovery state and the one engine process the app keeps.
//!
//! `openply_engine::discover` probes candidates at startup; the result is kept here so the settings
//! UI can offer it and the worker can start the engine lazily, on the first game that needs one.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_core::{EngineProfile, GameEvals, PositionEval};
use openply_engine::analyze::{
    GameEngine, Progress, SearchFuture, analyse_game_parallel_with_config,
    analyse_game_with_config, recheck_positions_parallel_limit,
};
pub use openply_engine::budget::{
    HASH_MB, MAX_WORKERS, PoolLayout, default_threads, identity_parts, max_threads,
    max_threads_for, pool_layout, profile_for, resolve_threads, slug,
};
use openply_engine::discover::{Candidate, DiscoveredCandidate};
use openply_engine::options::{
    EngineCapabilities, SyzygyFolderStatus, UciOptionSpec, check_syzygy_folder,
};
use openply_engine::process::{
    Engine, EngineConfig, EngineIdentity, SearchLimit, Strength, StrengthRanges,
};
use openply_engine::{EngineError, Result as EngineResult};
use serde::Serialize;
use tokio::sync::{RwLockWriteGuard, mpsc, watch};

use crate::queue::{AnalyseRequest, BoxFuture, PauseGate, RecheckRequest, Runner};

/// Try-a-move searches stay responsive even if a caller asks for a full-game depth.
fn position_depth(depth: u16) -> u16 {
    depth.clamp(1, 20)
}

/// Depth-stability passes need the depth the caller asked for (the depth-24 rung of the ladder),
/// so the exact path clamps only to the engine's sane range instead of the responsive bound.
fn exact_position_depth(depth: u16) -> u16 {
    depth.clamp(1, 40)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateInfo {
    pub path: String,
    pub name: String,
}

/// What `engine_status` reports to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineStatus {
    /// Path of the engine the next analysis will use, if any.
    pub path: Option<String>,
    /// `id name` of the engine, when it is running.
    pub name: Option<String>,
    pub running: bool,
    pub candidates: Vec<CandidateInfo>,
    pub threads: u16,
    /// The most threads the Threads setting accepts on this machine.
    pub max_threads: u16,
    pub hash_mb: u32,
    /// Whether the chosen engine reported `option name SyzygyPath type string`.
    pub syzygy_supported: bool,
    /// Checked state of the configured local Syzygy folder (`unset`, `missing`, `empty`, `ready`).
    pub syzygy_status: SyzygyFolderStatus,
    /// Safe allow-listed extra UCI options offered by the chosen engine.
    pub uci_options: Vec<UciOptionSpec>,
}

#[derive(Debug, Default)]
struct Inner {
    data_dir: Option<PathBuf>,
    candidates: Vec<Candidate>,
    capabilities: HashMap<PathBuf, EngineCapabilities>,
    /// Explicit setting, else the first discovered candidate.
    chosen: Option<PathBuf>,
    running: bool,
    name: Option<String>,
    /// Threads the next engine start should use (the Threads setting, resolved).
    wanted_threads: Option<u16>,
    /// Threads the running process was started with.
    running_threads: Option<u16>,
    /// Optional local Syzygy folder path for the next engine start.
    wanted_syzygy_path: Option<String>,
    /// Optional allow-listed extra UCI options for the next engine start.
    wanted_uci_options: BTreeMap<String, String>,
    /// Last-known local cache profile key paired with the engine binary path it came from.
    cached_profile: Option<(Option<PathBuf>, String)>,
    /// Pause switch shared with the queue, once the worker is up.
    pause: Option<PauseGate>,
}

/// Shared engine state: discovery results, the resolved binary, and whether the process is up.
#[derive(Debug, Default)]
pub struct EngineState {
    inner: Mutex<Inner>,
    /// `true` while the startup scan is still looking for engines.
    discovering: watch::Sender<bool>,
    /// Active interactive engine operations (branch search, practice move, engine comparison).
    /// Continuous deepening yields immediately while this count is non-zero.
    interactive_busy: watch::Sender<usize>,
    /// Bumped whenever the chosen engine binary path changes (discovery, install, or setting).
    chosen_seq: watch::Sender<u64>,
}

/// RAII guard marking an interactive engine operation as active on [`EngineState`].
pub struct InteractiveGuard(Arc<EngineState>);

impl Drop for InteractiveGuard {
    fn drop(&mut self) {
        self.0
            .interactive_busy
            .send_modify(|count| *count = count.saturating_sub(1));
    }
}

/// Marks the startup engine scan as running for as long as the value lives, so every way out of
/// the scan (including an early return) lets the analysis queue start.
#[derive(Debug)]
pub struct DiscoveryScan(Arc<EngineState>);

impl Drop for DiscoveryScan {
    fn drop(&mut self) {
        self.0.discovering.send_replace(false);
    }
}

impl EngineState {
    pub fn new() -> EngineState {
        EngineState::default()
    }

    /// The startup scan is about to run: jobs wait for it instead of failing for want of an engine.
    pub fn begin_discovery(self: &Arc<Self>) -> DiscoveryScan {
        self.discovering.send_replace(true);
        DiscoveryScan(Arc::clone(self))
    }

    /// Resolves once no startup scan is running (at once when none was started).
    pub async fn discovery_finished(&self) {
        // The sender lives in `self`, so the wait can only end because the scan did.
        let _ = self
            .discovering
            .subscribe()
            .wait_for(|running| !running)
            .await;
    }

    /// Mark an interactive engine operation (branch search, practice, comparison) as active until
    /// the returned guard is dropped.
    pub fn begin_interactive(self: &Arc<Self>) -> InteractiveGuard {
        self.interactive_busy
            .send_modify(|count| *count = count.saturating_add(1));
        InteractiveGuard(Arc::clone(self))
    }

    pub fn subscribe_interactive(&self) -> watch::Receiver<usize> {
        self.interactive_busy.subscribe()
    }

    pub fn subscribe_chosen(&self) -> watch::Receiver<u64> {
        self.chosen_seq.subscribe()
    }

    fn note_chosen_changed(&self) {
        self.chosen_seq
            .send_modify(|seq| *seq = seq.wrapping_add(1));
    }

    pub(crate) fn set_data_dir(&self, data_dir: PathBuf) {
        self.lock().data_dir = Some(data_dir);
    }

    pub(crate) fn activate(&self, candidate: Candidate) {
        let changed = {
            let mut inner = self.lock();
            let next = Some(candidate.path.clone());
            let changed = inner.chosen != next;
            inner.chosen = next;
            inner.candidates.retain(|c| c.path != candidate.path);
            inner.candidates.insert(0, candidate);
            changed
        };
        if changed {
            self.note_chosen_changed();
        }
    }

    /// Replace the discovered candidates and keep an explicit choice if it is still valid.
    pub fn set_candidates(&self, candidates: Vec<Candidate>) {
        let changed = {
            let mut inner = self.lock();
            let next = inner
                .chosen
                .clone()
                .filter(|chosen| candidates.iter().any(|candidate| &candidate.path == chosen))
                .or_else(|| candidates.first().map(|candidate| candidate.path.clone()));
            let changed = inner.chosen != next;
            inner.chosen = next;
            inner.candidates = candidates;
            changed
        };
        if changed {
            self.note_chosen_changed();
        }
    }

    /// Replace the discovered candidates and record the safe UCI capabilities each one reported.
    pub fn set_discovered(&self, discovered: Vec<DiscoveredCandidate>) {
        let changed = {
            let mut inner = self.lock();
            for entry in &discovered {
                inner
                    .capabilities
                    .insert(entry.candidate.path.clone(), entry.capabilities.clone());
            }
            let candidates: Vec<Candidate> = discovered.into_iter().map(|e| e.candidate).collect();
            let next = inner
                .chosen
                .clone()
                .filter(|chosen| candidates.iter().any(|candidate| &candidate.path == chosen))
                .or_else(|| candidates.first().map(|candidate| candidate.path.clone()));
            let changed = inner.chosen != next;
            inner.chosen = next;
            inner.candidates = candidates;
            changed
        };
        if changed {
            self.note_chosen_changed();
        }
    }

    /// Record the safe UCI capabilities reported by the engine at `path`.
    pub fn set_capabilities(&self, path: PathBuf, capabilities: EngineCapabilities) {
        self.lock().capabilities.insert(path, capabilities);
    }

    /// Safe UCI capabilities known for `path` (or the currently chosen engine when `None`).
    pub fn capabilities_for(&self, path: Option<&Path>) -> Option<EngineCapabilities> {
        let inner = self.lock();
        let target = path.or(inner.chosen.as_deref())?;
        inner.capabilities.get(target).cloned()
    }

    pub fn candidates(&self) -> Vec<CandidateInfo> {
        self.lock()
            .candidates
            .iter()
            .map(|candidate| CandidateInfo {
                path: candidate.path.to_string_lossy().to_string(),
                name: candidate.name.clone(),
            })
            .collect()
    }

    /// Whether `path` is one of the engines discovery found (and probed) at startup.
    pub fn is_candidate(&self, path: &Path) -> bool {
        self.lock()
            .candidates
            .iter()
            .any(|candidate| candidate.path == path)
    }

    /// Choose an explicit binary (from settings). `None` falls back to the first candidate.
    pub fn choose(&self, path: Option<PathBuf>) {
        let changed = {
            let mut inner = self.lock();
            let next = path.or_else(|| inner.candidates.first().map(|c| c.path.clone()));
            let changed = inner.chosen != next;
            inner.chosen = next;
            changed
        };
        if changed {
            self.note_chosen_changed();
        }
    }

    pub fn chosen(&self) -> Option<PathBuf> {
        self.lock().chosen.clone()
    }

    /// Record the last-known local cache profile key for `path` without spawning an engine.
    pub fn set_cached_profile_key(&self, path: Option<PathBuf>, key: String) {
        if key.is_empty() {
            return;
        }
        self.lock().cached_profile = Some((path, key));
    }

    /// Return the cached local profile key if it matches the currently chosen engine path.
    pub fn cached_profile_key(&self) -> Option<String> {
        let inner = self.lock();
        let (path, key) = inner.cached_profile.as_ref()?;
        (path == &inner.chosen).then(|| key.clone())
    }

    /// Threads the next engine start uses. A running engine keeps its own count until the worker
    /// restarts it between games.
    pub fn set_threads(&self, threads: u16) {
        self.lock().wanted_threads = Some(threads);
    }

    pub fn wanted_threads(&self) -> Option<u16> {
        self.lock().wanted_threads
    }

    /// Optional local Syzygy folder and allow-listed extra UCI options the next engine start uses.
    /// Clears the cached profile key when anything changed so preview lookups never mix results.
    pub fn set_extra_options(
        &self,
        syzygy_path: Option<String>,
        uci_options: BTreeMap<String, String>,
    ) {
        let mut inner = self.lock();
        if inner.wanted_syzygy_path != syzygy_path || inner.wanted_uci_options != uci_options {
            inner.wanted_syzygy_path = syzygy_path;
            inner.wanted_uci_options = uci_options;
            inner.cached_profile = None;
        }
    }

    pub fn wanted_extra_options(&self) -> (Option<String>, BTreeMap<String, String>) {
        let inner = self.lock();
        (
            inner.wanted_syzygy_path.clone(),
            inner.wanted_uci_options.clone(),
        )
    }

    /// What the UI is told: the running process's count, else the one the next start will use.
    pub fn reported_threads(&self) -> Option<u16> {
        let inner = self.lock();
        inner.running_threads.or(inner.wanted_threads)
    }

    /// The worker hands its pause switch over so searches can wait on it between positions.
    pub fn attach_pause(&self, gate: PauseGate) {
        self.lock().pause = Some(gate);
    }

    /// Whether the queue is paused (false until the worker has attached its switch).
    pub fn is_paused(&self) -> bool {
        self.pause_gate().is_some_and(|gate| gate.is_paused())
    }

    fn pause_gate(&self) -> Option<PauseGate> {
        self.lock().pause.clone()
    }

    fn set_running_threads(&self, threads: Option<u16>) {
        self.lock().running_threads = threads;
    }

    pub fn set_running(&self, running: bool, name: Option<String>) {
        let mut inner = self.lock();
        inner.running = running;
        if !running {
            inner.name = None;
            inner.running_threads = None;
        } else if name.is_some() {
            inner.name = name;
        }
    }

    pub fn status(&self, threads: u16, hash_mb: u32) -> EngineStatus {
        // Read the folder before taking the lock: it may be on a slow drive.
        let syzygy_status = check_syzygy_folder(self.wanted_extra_options().0.as_deref());
        let inner = self.lock();
        let caps = inner
            .chosen
            .as_ref()
            .and_then(|path| inner.capabilities.get(path))
            .cloned()
            .unwrap_or_default();
        EngineStatus {
            path: inner
                .chosen
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            name: inner.name.clone(),
            running: inner.running,
            candidates: inner
                .candidates
                .iter()
                .map(|candidate| CandidateInfo {
                    path: candidate.path.to_string_lossy().to_string(),
                    name: candidate.name.clone(),
                })
                .collect(),
            threads,
            max_threads: max_threads(),
            hash_mb,
            syzygy_supported: caps.supports_syzygy,
            syzygy_status,
            uci_options: caps.extra_options,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// One bounded branch-position search. Implementations share the same UCI pool as game analysis.
pub trait PositionAnalyser: Send + Sync {
    fn analyse_position<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>>;

    /// The same search at the exact requested depth (1..=40), for depth studies. The default
    /// keeps existing test fakes compiling: they answer the depth they are given anyway.
    fn analyse_position_exact<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>> {
        self.analyse_position(fen, depth)
    }

    /// The move a practice opponent of this strength plays, in UCI. Only the move: a search with
    /// limited strength is never an evaluation.
    fn choose_move<'a>(
        &'a self,
        _fen: &'a str,
        _limit: SearchLimit,
        _strength: Strength,
    ) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async {
            Err(EngineError::NotFound(
                "no engine can play as an opponent".to_string(),
            ))
        })
    }

    /// The strength limits the engine offers; it is started when it does not run yet.
    fn strength_ranges(&self) -> BoxFuture<'_, EngineResult<StrengthRanges>> {
        Box::pin(async { Ok(StrengthRanges::default()) })
    }

    /// Stop the engine processes for good; no search starts one again.
    fn shutdown(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

const POSITION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// How often a game waiting for changed engine settings looks whether the pool is free.
const RECONFIGURE_POLL: std::time::Duration = std::time::Duration::from_millis(50);

struct EngineSlot {
    engine: Arc<tokio::sync::Mutex<Option<Engine>>>,
    leased: std::sync::atomic::AtomicBool,
    preempt_gen: std::sync::atomic::AtomicU64,
    preempt_notify: tokio::sync::Notify,
}

impl EngineSlot {
    fn new() -> Arc<EngineSlot> {
        Arc::new(EngineSlot {
            engine: Arc::new(tokio::sync::Mutex::new(None)),
            leased: std::sync::atomic::AtomicBool::new(false),
            preempt_gen: std::sync::atomic::AtomicU64::new(0),
            preempt_notify: tokio::sync::Notify::new(),
        })
    }
}

struct PoolInner {
    layout: PoolLayout,
    configured_threads: u16,
    configured_path: Option<PathBuf>,
    configured_syzygy_path: Option<String>,
    configured_uci_options: BTreeMap<String, String>,
    slots: Vec<Arc<EngineSlot>>,
}

impl PoolInner {
    fn new(
        threads: u16,
        hash_mb: u32,
        syzygy_path: Option<String>,
        uci_options: BTreeMap<String, String>,
    ) -> PoolInner {
        let layout = pool_layout(threads, hash_mb);
        let slots = (0..layout.workers).map(|_| EngineSlot::new()).collect();
        PoolInner {
            layout,
            configured_threads: threads.max(1),
            configured_path: None,
            configured_syzygy_path: syzygy_path,
            configured_uci_options: uci_options,
            slots,
        }
    }
}

/// A warm pool of supervised UCI engine processes shared by both queue analysis and branch
/// searches. The async per-slot lock is held only for one UCI search at a time, so branch work
/// still interleaves cleanly without exceeding the user's thread or hash budget.
struct SharedPool {
    state: Arc<EngineState>,
    /// Threads to use when the settings have not said anything (the constructor's argument).
    default_threads: u16,
    hash_mb: u32,
    inner: Arc<tokio::sync::RwLock<PoolInner>>,
    slot_released: tokio::sync::Notify,
    slot_idle: tokio::sync::Notify,
    branch_waiting: std::sync::atomic::AtomicUsize,
    branch_done: tokio::sync::Notify,
    /// The running pool's identity, the total thread budget it was configured with, and the
    /// strength limits that engine offers.
    identity: Mutex<Option<(EngineIdentity, u16, StrengthRanges)>>,
    /// The app is closing: no engine starts any more.
    closed: std::sync::atomic::AtomicBool,
}

impl SharedPool {
    fn new(state: Arc<EngineState>, threads: u16, hash_mb: u32) -> Arc<SharedPool> {
        let initial_threads = state.wanted_threads().unwrap_or(threads).max(1);
        let (initial_syzygy, initial_uci) = state.wanted_extra_options();
        Arc::new(SharedPool {
            state,
            default_threads: threads.max(1),
            hash_mb: hash_mb.max(1),
            inner: Arc::new(tokio::sync::RwLock::new(PoolInner::new(
                initial_threads,
                hash_mb,
                initial_syzygy,
                initial_uci,
            ))),
            slot_released: tokio::sync::Notify::new(),
            slot_idle: tokio::sync::Notify::new(),
            branch_waiting: std::sync::atomic::AtomicUsize::new(0),
            branch_done: tokio::sync::Notify::new(),
            identity: Mutex::new(None),
            closed: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Stop every engine, each as soon as its search is over. No engine starts afterwards.
    async fn shutdown(&self) {
        self.closed
            .store(true, std::sync::atomic::Ordering::Release);
        let slots = self.inner.read().await.slots.clone();
        let mut stopping = tokio::task::JoinSet::new();
        for slot in slots {
            stopping.spawn(async move {
                if let Some(engine) = slot.engine.lock().await.take() {
                    let _ = engine.shutdown().await;
                }
            });
        }
        while stopping.join_next().await.is_some() {}
        self.state.set_running(false, None);
    }

    fn wanted_threads(&self) -> u16 {
        self.state
            .wanted_threads()
            .unwrap_or(self.default_threads)
            .max(1)
    }

    fn concurrency(&self) -> usize {
        pool_layout(self.wanted_threads(), self.hash_mb).workers
    }

    fn profile(&self) -> Option<EngineProfile> {
        self.identity
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|(identity, threads, _)| profile_for(identity, *threads, self.hash_mb))
    }

    /// Whether `inner` already runs with the wanted thread budget, engine path, and UCI options.
    fn is_configured(&self, inner: &PoolInner, path: Option<&Path>) -> bool {
        let (wanted_syzygy, wanted_uci) = self.state.wanted_extra_options();
        inner.configured_threads == self.wanted_threads()
            && inner.configured_syzygy_path == wanted_syzygy
            && inner.configured_uci_options == wanted_uci
            && (path.is_none() || inner.configured_path.as_deref() == path)
    }

    /// Reconfigure the pool between games whenever the configured thread budget or engine path
    /// changed, waiting for in-flight games to finish without interrupting them.
    ///
    /// It never queues for the write lock: that lock is fair, so every branch search asked for
    /// after it would wait for the running games as well.
    async fn reconfigure_if_needed(&self, path: Option<&Path>) {
        loop {
            if self.is_configured(&*self.inner.read().await, path) {
                return;
            }
            // Games held by a pause finish only after it, and a prioritised game runs now: it
            // stays on the engine they started with when there are any.
            let paused = self.state.is_paused();
            self.reconfigure_if_idle(path).await;
            if paused {
                return;
            }
            if self.is_configured(&*self.inner.read().await, path) {
                return;
            }
            tokio::time::sleep(RECONFIGURE_POLL).await;
        }
    }

    /// [`Self::reconfigure_if_needed`] for interactive searches: applies the change only when
    /// nothing is using the pool, so a search never waits for a running game to finish.
    async fn reconfigure_if_idle(&self, path: Option<&Path>) {
        if let Ok(guard) = self.inner.try_write() {
            self.reconfigure(guard, path).await;
        }
    }

    async fn reconfigure(&self, mut guard: RwLockWriteGuard<'_, PoolInner>, path: Option<&Path>) {
        if self.is_configured(&guard, path) {
            return;
        }
        let wanted = self.wanted_threads();
        let (wanted_syzygy, wanted_uci) = self.state.wanted_extra_options();
        // The slots stay in place until the new ones are ready, so that a cancelled caller
        // leaves a pool that still works.
        let old_slots = guard.slots.clone();
        let mut shut_down_any = false;
        for slot in old_slots {
            if let Some(engine) = slot.engine.lock().await.take() {
                shut_down_any = true;
                let _ = engine.shutdown().await;
            }
        }
        if shut_down_any {
            tracing::info!(
                threads = wanted,
                "restarting the engine pool with updated configuration"
            );
        }
        let layout = pool_layout(wanted, self.hash_mb);
        guard.layout = layout;
        guard.configured_threads = wanted;
        guard.configured_syzygy_path = wanted_syzygy;
        guard.configured_uci_options = wanted_uci;
        if let Some(path) = path {
            guard.configured_path = Some(path.to_path_buf());
        }
        guard.slots = (0..layout.workers).map(|_| EngineSlot::new()).collect();
        *self
            .identity
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        self.state.set_running(false, None);
    }

    async fn ensure_slot_started(
        &self,
        slot_guard: &mut Option<Engine>,
        layout: PoolLayout,
        total_threads: u16,
        path: Option<&Path>,
    ) -> EngineResult<()> {
        // An engine killed because it ignored a cancel is still in its slot: start a new one.
        if slot_guard
            .as_ref()
            .is_some_and(|engine| !engine.is_poisoned())
        {
            return Ok(());
        }
        *slot_guard = None;
        if self.closed.load(std::sync::atomic::Ordering::Acquire) {
            return Err(EngineError::Cancelled);
        }
        let path = path.ok_or_else(|| {
            EngineError::NotFound("no engine is configured and none was discovered".to_string())
        })?;
        let chosen_path = path.to_path_buf();
        let data = self.state.lock().data_dir.clone();
        let mut path = chosen_path.clone();
        if let Some(data) = data {
            path = crate::engine_path::checked_launch(path, data)
                .await
                .map_err(|error| EngineError::Spawn(error.to_string()))?;
        }
        let (wanted_syzygy, wanted_uci) = self.state.wanted_extra_options();
        let config = EngineConfig {
            path,
            threads: layout.threads_per_worker,
            hash_mb: layout.hash_per_worker,
            options: Vec::new(),
        };
        let engine =
            Engine::start_with_user_options(config, wanted_syzygy.as_deref(), &wanted_uci).await?;
        let name = engine.identity().name.clone();
        self.state
            .set_capabilities(chosen_path.clone(), engine.capabilities().clone());
        let profile = profile_for(engine.identity(), total_threads, self.hash_mb);
        self.state.set_cached_profile_key(
            Some(chosen_path),
            crate::local_cache::profile_cache_key(&profile),
        );
        *self
            .identity
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some((
            engine.identity().clone(),
            total_threads,
            engine.strength_ranges(),
        ));
        self.state.set_running(true, Some(name));
        self.state.set_running_threads(Some(total_threads));
        *slot_guard = Some(engine);
        Ok(())
    }

    async fn recover_slot<T>(&self, slot: &EngineSlot, result: &EngineResult<T>) {
        if let Err(error) = result {
            self.recover_slot_err(slot, error).await;
        }
    }

    async fn recover_slot_err(&self, slot: &EngineSlot, error: &EngineError) {
        if matches!(
            error,
            EngineError::Crashed
                | EngineError::Protocol(_)
                | EngineError::Timeout(_)
                | EngineError::Io(_)
        ) {
            // A dead or confused process must not be reused for the next job.
            *slot.engine.lock().await = None;
            let any_alive = {
                // Never wait here: a leased slot already holds a read guard, so queueing behind a
                // reconfiguration that waits for that lease would deadlock. That reconfiguration
                // resets the identity itself.
                let Ok(guard) = self.inner.try_read() else {
                    return;
                };
                let mut alive = false;
                for candidate in &guard.slots {
                    if let Ok(locked) = candidate.engine.try_lock()
                        && locked.is_some()
                    {
                        alive = true;
                        break;
                    }
                }
                alive
            };
            if !any_alive {
                *self
                    .identity
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = None;
                self.state.set_running(false, None);
            }
        }
    }

    async fn wait_while_paused(
        &self,
        game_id: &str,
        cancel: &mut watch::Receiver<bool>,
    ) -> EngineResult<()> {
        let Some(gate) = self.state.pause_gate() else {
            return Ok(());
        };
        while gate.holds(game_id) {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            tokio::select! {
                () = gate.wait_open_for(game_id) => {}
                changed = cancel.changed() => {
                    if changed.is_err() || *cancel.borrow() {
                        return Err(EngineError::Cancelled);
                    }
                }
            }
        }
        Ok(())
    }

    async fn wait_for_branch_priority(
        &self,
        cancel: &mut watch::Receiver<bool>,
    ) -> EngineResult<()> {
        while self
            .branch_waiting
            .load(std::sync::atomic::Ordering::Acquire)
            > 0
        {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            let notified = self.branch_done.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .branch_waiting
                .load(std::sync::atomic::Ordering::Acquire)
                == 0
            {
                break;
            }
            tokio::select! {
                () = notified => {}
                changed = cancel.changed() => {
                    if changed.is_err() || *cancel.borrow() {
                        return Err(EngineError::Cancelled);
                    }
                }
            }
        }
        Ok(())
    }

    /// Acquire between `1` and `max_engines` slots from the pool under a shared read guard.
    /// Waits for at least one slot if all are currently busy, honouring cancellation. A game
    /// prioritised during a pause shares the slots of the games the pause holds: they search
    /// nothing meanwhile, and the lock on each engine keeps them apart once they go on.
    async fn lease_slots(
        self: &Arc<Self>,
        game_id: &str,
        max_engines: usize,
        path: PathBuf,
        cancel: &mut watch::Receiver<bool>,
    ) -> EngineResult<Vec<SlotLease>> {
        let want = max_engines.max(1);
        loop {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            let notified = self.slot_released.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let guard = Arc::new(self.inner.clone().read_owned().await);
            let layout = guard.layout;
            let total_threads = guard.configured_threads;
            let path = if self.state.is_paused() {
                guard.configured_path.clone().unwrap_or(path.clone())
            } else {
                path.clone()
            };
            let lease = |slot: &Arc<EngineSlot>, shared: bool| SlotLease {
                pool: Arc::clone(self),
                _guard: Arc::clone(&guard),
                slot: Arc::clone(slot),
                shared,
                game_id: game_id.to_string(),
                layout,
                total_threads,
                path: path.clone(),
            };
            let mut acquired = Vec::new();
            for slot in &guard.slots {
                if acquired.len() >= want {
                    break;
                }
                if slot
                    .leased
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::AcqRel,
                        std::sync::atomic::Ordering::Acquire,
                    )
                    .is_ok()
                {
                    acquired.push(lease(slot, false));
                }
            }
            if acquired.is_empty()
                && self
                    .state
                    .pause_gate()
                    .is_some_and(|gate| gate.lets_through(game_id))
            {
                acquired.extend(guard.slots.iter().take(want).map(|slot| lease(slot, true)));
            }
            if !acquired.is_empty() {
                return Ok(acquired);
            }
            drop(guard);
            tokio::select! {
                () = notified => {}
                changed = cancel.changed() => {
                    if changed.is_err() || *cancel.borrow() {
                        return Err(EngineError::Cancelled);
                    }
                }
            }
        }
    }

    async fn ensure_profile(self: &Arc<Self>, path: Option<&Path>) -> Option<EngineProfile> {
        let Some(path) = path else {
            return self.profile();
        };
        // First, so a profile left by a previously chosen engine is never handed out.
        self.reconfigure_if_needed(Some(path)).await;
        if let Some(profile) = self.profile() {
            return Some(profile);
        }
        let guard = self.inner.read().await;
        let slot = guard.slots.first()?.clone();
        let layout = guard.layout;
        let total_threads = guard.configured_threads;
        let mut engine = slot.engine.lock().await;
        let result = if self
            .ensure_slot_started(&mut engine, layout, total_threads, Some(path))
            .await
            .is_ok()
        {
            self.profile()
        } else {
            None
        };
        drop(engine);
        self.slot_idle.notify_waiters();
        result
    }
}

struct BranchWaitGuard {
    pool: Arc<SharedPool>,
}

impl BranchWaitGuard {
    fn enter(pool: &Arc<SharedPool>) -> BranchWaitGuard {
        pool.branch_waiting
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        BranchWaitGuard {
            pool: Arc::clone(pool),
        }
    }
}

impl Drop for BranchWaitGuard {
    fn drop(&mut self) {
        self.pool
            .branch_waiting
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        self.pool.branch_done.notify_waiters();
    }
}

/// RAII lease on one pool slot for game analysis. Releases the slot automatically on drop.
struct SlotLease {
    pool: Arc<SharedPool>,
    _guard: Arc<tokio::sync::OwnedRwLockReadGuard<PoolInner>>,
    slot: Arc<EngineSlot>,
    /// The slot belongs to a game the pause holds, and stays its own afterwards.
    shared: bool,
    game_id: String,
    layout: PoolLayout,
    total_threads: u16,
    path: PathBuf,
}

impl Drop for SlotLease {
    fn drop(&mut self) {
        if !self.shared {
            self.slot
                .leased
                .store(false, std::sync::atomic::Ordering::Release);
        }
        self.pool.slot_released.notify_waiters();
    }
}

impl SlotLease {
    async fn ensure_started(&self) -> EngineResult<()> {
        let mut engine = self.slot.engine.lock().await;
        let result = self
            .pool
            .ensure_slot_started(
                &mut engine,
                self.layout,
                self.total_threads,
                Some(self.path.as_path()),
            )
            .await;
        drop(engine);
        self.pool.slot_idle.notify_waiters();
        result
    }

    async fn start_game(&self) -> EngineResult<()> {
        let result = {
            let mut engine = self.slot.engine.lock().await;
            match self
                .pool
                .ensure_slot_started(
                    &mut engine,
                    self.layout,
                    self.total_threads,
                    Some(self.path.as_path()),
                )
                .await
            {
                Ok(()) => GameEngine::new_game(engine.as_mut().expect("engine started")).await,
                Err(error) => Err(error),
            }
        };
        self.pool.slot_idle.notify_waiters();
        self.pool.recover_slot(&self.slot, &result).await;
        result
    }

    async fn search_one(
        &self,
        fen: &str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &mut watch::Receiver<bool>,
    ) -> EngineResult<PositionEval> {
        loop {
            // A paused queue holds the engine idle between positions; a cancel still gets through.
            self.pool.wait_while_paused(&self.game_id, cancel).await?;
            // Yield at position boundaries if an interactive branch search is waiting for a slot.
            self.pool.wait_for_branch_priority(cancel).await?;

            // Acquire the slot mutex while remaining responsive to cancellation if a branch search
            // currently holds it.
            let mut engine = loop {
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                tokio::select! {
                    locked = self.slot.engine.lock() => break locked,
                    changed = cancel.changed() => {
                        if changed.is_err() || *cancel.borrow() {
                            return Err(EngineError::Cancelled);
                        }
                    }
                }
            };

            if *cancel.borrow() {
                drop(engine);
                self.pool.slot_idle.notify_waiters();
                return Err(EngineError::Cancelled);
            }
            if self
                .pool
                .branch_waiting
                .load(std::sync::atomic::Ordering::Acquire)
                > 0
            {
                drop(engine);
                self.pool.slot_idle.notify_waiters();
                continue;
            }

            let preempt_gen = self
                .slot
                .preempt_gen
                .load(std::sync::atomic::Ordering::Acquire);
            if let Err(error) = self
                .pool
                .ensure_slot_started(
                    &mut engine,
                    self.layout,
                    self.total_threads,
                    Some(self.path.as_path()),
                )
                .await
            {
                drop(engine);
                self.pool.slot_idle.notify_waiters();
                self.pool.recover_slot_err(&self.slot, &error).await;
                return Err(error);
            }

            if self
                .slot
                .preempt_gen
                .load(std::sync::atomic::Ordering::Acquire)
                != preempt_gen
                || self
                    .pool
                    .branch_waiting
                    .load(std::sync::atomic::Ordering::Acquire)
                    > 0
            {
                drop(engine);
                self.pool.slot_idle.notify_waiters();
                continue;
            }

            // Bridge both the game's cancel receiver and interactive branch preemption into one
            // search-scoped cancel signal. If preempted, `Engine::analyse_one` sends `stop`,
            // drains `bestmove`, and we seamlessly retry once the branch search has claimed the
            // slot (with Stockfish's transposition table still warm).
            let (local_tx, mut local_rx) = watch::channel(false);
            let mut game_cancel = cancel.clone();
            let slot_ref = Arc::clone(&self.slot);
            let preempted = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let preempted_flag = Arc::clone(&preempted);
            let watcher = tokio::spawn(async move {
                loop {
                    if *game_cancel.borrow() {
                        let _ = local_tx.send(true);
                        break;
                    }
                    let notified = slot_ref.preempt_notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if slot_ref
                        .preempt_gen
                        .load(std::sync::atomic::Ordering::Acquire)
                        != preempt_gen
                    {
                        preempted_flag.store(true, std::sync::atomic::Ordering::Release);
                        let _ = local_tx.send(true);
                        break;
                    }
                    tokio::select! {
                        () = notified => {
                            if slot_ref
                                .preempt_gen
                                .load(std::sync::atomic::Ordering::Acquire)
                                != preempt_gen
                            {
                                preempted_flag.store(true, std::sync::atomic::Ordering::Release);
                                let _ = local_tx.send(true);
                                break;
                            }
                        }
                        changed = game_cancel.changed() => {
                            if changed.is_err() || *game_cancel.borrow() {
                                let _ = local_tx.send(true);
                                break;
                            }
                        }
                    }
                }
            });

            let result = GameEngine::analyse_one(
                engine.as_mut().expect("engine started"),
                fen,
                limit,
                multipv,
                &mut local_rx,
            )
            .await;
            watcher.abort();
            drop(engine);
            self.pool.slot_idle.notify_waiters();

            if matches!(result, Err(EngineError::Cancelled))
                && preempted.load(std::sync::atomic::Ordering::Acquire)
                && !*cancel.borrow()
            {
                continue;
            }
            self.pool.recover_slot(&self.slot, &result).await;
            return result;
        }
    }
}

impl GameEngine for SlotLease {
    fn new_game<'a>(&'a mut self) -> SearchFuture<'a, EngineResult<()>> {
        Box::pin(self.start_game())
    }

    fn analyse_one<'a>(
        &'a mut self,
        fen: &'a str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &'a mut watch::Receiver<bool>,
    ) -> SearchFuture<'a, EngineResult<PositionEval>> {
        Box::pin(self.search_one(fen, limit, multipv, cancel))
    }
}

#[derive(Clone)]
struct PoolPositionAnalyser {
    pool: Arc<SharedPool>,
}

impl PoolPositionAnalyser {
    /// One bounded position search through the shared pool. `exact` keeps the requested depth
    /// (1..=40) instead of the responsive branch clamp.
    async fn search(&self, fen: &str, depth: u16, exact: bool) -> EngineResult<PositionEval> {
        let fen = fen.to_string();
        self.with_engine(move |engine| {
            Box::pin(async move { bounded_position(engine, &fen, depth, exact).await })
        })
        .await
    }

    /// Run `work` on one engine of the pool, started first when needed.
    async fn with_engine<T: Send>(
        &self,
        work: impl for<'e> FnOnce(&'e mut Engine) -> BoxFuture<'e, EngineResult<T>> + Send,
    ) -> EngineResult<T> {
        let _interactive = self.pool.state.begin_interactive();
        let chosen = self.pool.state.chosen();
        self.pool.reconfigure_if_idle(chosen.as_deref()).await;
        let guard = self.pool.inner.read().await;
        // While games still run on the previous engine, stay on it: one pool never mixes engines.
        let path = guard.configured_path.clone().or(chosen);
        if guard.slots.is_empty() {
            return Err(EngineError::NotFound(
                "no engine worker slot available".to_string(),
            ));
        }
        let layout = guard.layout;
        let total_threads = guard.configured_threads;

        // Claim the first idle worker across the pool (preferring unleased slots, then any
        // slot currently between positions). If every slot is mid-search, cleanly preempt one
        // background worker so interactive branch evaluation responds immediately instead of
        // waiting behind a long depth-24 position.
        let waiting = BranchWaitGuard::enter(&self.pool);
        let mut preempted_once = false;
        let (slot, mut engine) = loop {
            let notified = self.pool.slot_idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            if let Some((slot, engine)) = guard
                .slots
                .iter()
                .filter(|s| !s.leased.load(std::sync::atomic::Ordering::Acquire))
                .find_map(|s| {
                    Arc::clone(&s.engine)
                        .try_lock_owned()
                        .ok()
                        .map(|e| (Arc::clone(s), e))
                })
            {
                break (slot, engine);
            }

            if let Some((slot, engine)) = guard.slots.iter().find_map(|s| {
                Arc::clone(&s.engine)
                    .try_lock_owned()
                    .ok()
                    .map(|e| (Arc::clone(s), e))
            }) {
                break (slot, engine);
            }

            if !preempted_once
                && let Some(target) = guard
                    .slots
                    .iter()
                    .rev()
                    .find(|s| s.leased.load(std::sync::atomic::Ordering::Acquire))
            {
                target
                    .preempt_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                target.preempt_notify.notify_waiters();
                preempted_once = true;
            }

            notified.await;
        };
        drop(waiting);

        let result = match self
            .pool
            .ensure_slot_started(&mut engine, layout, total_threads, path.as_deref())
            .await
        {
            Ok(()) => work(engine.as_mut().expect("engine started")).await,
            Err(error) => Err(error),
        };
        drop(engine);
        self.pool.slot_idle.notify_waiters();
        drop(guard);
        self.pool.recover_slot(&slot, &result).await;
        result
    }
}

impl PositionAnalyser for PoolPositionAnalyser {
    fn analyse_position<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>> {
        Box::pin(self.search(fen, depth, false))
    }

    fn analyse_position_exact<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>> {
        Box::pin(self.search(fen, depth, true))
    }

    fn choose_move<'a>(
        &'a self,
        fen: &'a str,
        limit: SearchLimit,
        strength: Strength,
    ) -> BoxFuture<'a, EngineResult<String>> {
        let fen = fen.to_string();
        Box::pin(self.with_engine(move |engine| {
            Box::pin(async move {
                engine
                    .choose_move(&fen, limit, strength, POSITION_TIMEOUT)
                    .await
            })
        }))
    }

    fn strength_ranges(&self) -> BoxFuture<'_, EngineResult<StrengthRanges>> {
        Box::pin(async move {
            let chosen = self.pool.state.chosen();
            self.pool.reconfigure_if_idle(chosen.as_deref()).await;
            let known = self
                .pool
                .identity
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
                .map(|(_, _, ranges)| *ranges);
            match known {
                Some(ranges) => Ok(ranges),
                None => {
                    self.with_engine(|engine| {
                        let ranges = engine.strength_ranges();
                        Box::pin(async move { Ok(ranges) })
                    })
                    .await
                }
            }
        })
    }

    fn shutdown(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.pool.shutdown())
    }
}

/// Stop and drain a branch search at the timeout so the UCI stream stays synchronized for the
/// queued game. Multi-PV 3 is part of the branch command's contract. `exact` keeps the requested
/// depth (1..=40) for depth studies instead of clamping to the responsive branch bound, and gets
/// a longer budget to finish.
async fn bounded_position(
    engine: &mut Engine,
    fen: &str,
    depth: u16,
    exact: bool,
) -> EngineResult<PositionEval> {
    let (depth, wait) = if exact {
        (
            exact_position_depth(depth),
            std::time::Duration::from_secs(60),
        )
    } else {
        (position_depth(depth), POSITION_TIMEOUT)
    };
    let handle = engine.handle();
    let future = engine.analyse(fen, SearchLimit::Depth(depth), 3);
    tokio::pin!(future);
    tokio::select! {
        result = &mut future => result,
        _ = tokio::time::sleep(wait) => {
            handle.stop();
            match future.await {
                Ok(_) | Err(EngineError::Cancelled) => Err(EngineError::Timeout(wait.as_millis() as u64)),
                Err(error) => Err(error),
            }
        }
    }
}

/// Owns the app's warm UCI engine pool and restarts crashed or reconfigured workers.
pub struct EngineRunner {
    pool: Arc<SharedPool>,
}

impl EngineRunner {
    pub fn new(state: Arc<EngineState>, threads: u16, hash_mb: u32) -> EngineRunner {
        EngineRunner {
            pool: SharedPool::new(state, threads, hash_mb),
        }
    }

    /// A cloneable handle to the same engine pool the queue uses.
    pub fn position_analyser(&self) -> Arc<dyn PositionAnalyser> {
        Arc::new(PoolPositionAnalyser {
            pool: Arc::clone(&self.pool),
        })
    }

    /// Profile of the running engine, if it has started.
    pub fn profile(&self) -> Option<EngineProfile> {
        self.pool.profile()
    }

    pub fn threads(&self) -> u16 {
        self.pool.default_threads
    }

    pub fn hash_mb(&self) -> u32 {
        self.pool.hash_mb
    }
}

impl Runner for EngineRunner {
    fn concurrency(&self) -> usize {
        self.pool.concurrency()
    }

    fn profile_key<'a>(&'a self, engine_path: Option<&'a Path>) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            self.pool
                .ensure_profile(engine_path)
                .await
                .map(|profile| crate::local_cache::profile_cache_key(&profile))
        })
    }

    fn recheck<'a>(
        &'a self,
        request: RecheckRequest<'a>,
        progress: mpsc::UnboundedSender<usize>,
        mut cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, EngineResult<Vec<PositionEval>>> {
        Box::pin(async move {
            let Some(path) = request.engine_path else {
                return Err(EngineError::NotFound(
                    "no engine is configured and none was discovered".to_string(),
                ));
            };
            let workers = request.max_engines.min(request.fens.len());
            let leases = self
                .pool
                .lease_slots(request.game_id, workers, path.to_path_buf(), &mut cancel)
                .await?;
            recheck_positions_parallel_limit(
                leases,
                request.fens,
                request.limit,
                request.multipv,
                cancel,
                |done| {
                    let _ = progress.send(done);
                },
            )
            .await
        })
    }

    fn analyse<'a>(
        &'a self,
        request: AnalyseRequest<'a>,
        progress: mpsc::UnboundedSender<Progress>,
        mut cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, EngineResult<GameEvals>> {
        Box::pin(async move {
            let Some(path) = request.engine_path else {
                return Err(EngineError::NotFound(
                    "no engine is configured and none was discovered".to_string(),
                ));
            };
            tokio::select! {
                biased;
                _ = cancel.wait_for(|cancelled| *cancelled) => return Err(EngineError::Cancelled),
                () = self.pool.reconfigure_if_needed(Some(path)) => {}
            }
            let mut leases = self
                .pool
                .lease_slots(
                    request.game.id.as_str(),
                    request.max_engines.max(1),
                    path.to_path_buf(),
                    &mut cancel,
                )
                .await?;
            leases[0].ensure_started().await?;
            let profile = self
                .profile()
                .ok_or_else(|| EngineError::Spawn("the engine reported no identity".to_string()))?;
            if leases.len() > 1 {
                analyse_game_parallel_with_config(
                    leases,
                    &profile,
                    request.game,
                    request.passes,
                    request.seed,
                    progress,
                    cancel,
                    request.order,
                )
                .await
            } else {
                analyse_game_with_config(
                    &mut leases[0],
                    &profile,
                    request.game,
                    request.passes,
                    request.seed,
                    progress,
                    cancel,
                    request.order,
                )
                .await
            }
        })
    }
}

/// Real-engine tests share this lock: each runs a multi-thread Stockfish, and run side by side
/// they starve one another past the bounded branch search's timeout.
#[cfg(test)]
pub(crate) static REAL_ENGINE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::Backend;
    use openply_engine::analyze::AnalysisOrderConfig;

    fn identity(name: &str) -> EngineIdentity {
        EngineIdentity {
            name: name.to_string(),
            author: "the Stockfish developers".to_string(),
            weights_hash: "abc123".to_string(),
        }
    }

    #[test]
    fn the_default_engine_budget_is_conservative() {
        assert_eq!(default_threads(), 2);
    }

    #[test]
    fn the_thread_budget_leaves_one_core_for_the_ui() {
        assert_eq!(max_threads_for(8), 7);
        assert_eq!(max_threads_for(4), 3);
        assert_eq!(max_threads_for(2), 1);
        assert_eq!(max_threads_for(1), 1, "a single core still gets one thread");
        assert_eq!(max_threads_for(0), 1);
        assert!(max_threads() >= 1);
    }

    #[test]
    fn a_requested_thread_count_is_clamped_to_what_the_machine_can_spare() {
        assert_eq!(
            resolve_threads(None, 7),
            2,
            "two threads unless told otherwise"
        );
        assert_eq!(
            resolve_threads(None, 1),
            1,
            "never more than the machine allows"
        );
        assert_eq!(resolve_threads(Some(4), 7), 4);
        assert_eq!(resolve_threads(Some(0), 7), 1);
        assert_eq!(resolve_threads(Some(64), 7), 7);
        assert_eq!(resolve_threads(Some(3), 0), 1);
    }

    #[test]
    fn the_status_reports_the_running_threads_else_the_wanted_ones() {
        let state = EngineState::new();
        assert_eq!(state.reported_threads(), None);
        state.set_threads(3);
        assert_eq!(state.reported_threads(), Some(3));
        state.set_running_threads(Some(2));
        state.set_running(true, Some("Stockfish 18".into()));
        assert_eq!(
            state.reported_threads(),
            Some(2),
            "a running engine keeps its own count until it is restarted"
        );
        state.set_running(false, None);
        assert_eq!(state.reported_threads(), Some(3));
        assert!(state.status(3, HASH_MB).max_threads >= 1);
    }

    #[test]
    fn pool_layout_partitions_threads_and_hash_without_exceeding_either_budget() {
        assert_eq!(
            pool_layout(1, 512),
            PoolLayout {
                workers: 1,
                threads_per_worker: 1,
                hash_per_worker: 512,
            }
        );
        assert_eq!(
            pool_layout(2, 512),
            PoolLayout {
                workers: 2,
                threads_per_worker: 1,
                hash_per_worker: 256,
            }
        );
        assert_eq!(
            pool_layout(4, 512),
            PoolLayout {
                workers: 4,
                threads_per_worker: 1,
                hash_per_worker: 128,
            }
        );
        assert_eq!(
            pool_layout(16, 512),
            PoolLayout {
                workers: MAX_WORKERS,
                threads_per_worker: 2,
                hash_per_worker: 64,
            }
        );
        for total in [1u16, 2, 3, 4, 7, 8, 12, 16, 32] {
            let layout = pool_layout(total, HASH_MB);
            assert!(layout.workers >= 1 && layout.workers <= MAX_WORKERS);
            assert!(
                layout.workers as u16 * layout.threads_per_worker <= total,
                "total={total} layout={layout:?}"
            );
            assert!(
                layout.workers as u32 * layout.hash_per_worker <= HASH_MB,
                "total={total} layout={layout:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_paused_queue_holds_the_next_search_until_resumed_or_cancelled() {
        let state = Arc::new(EngineState::new());
        let gate = PauseGate::default();
        state.attach_pause(gate.clone());
        let shared = SharedPool::new(state, 2, 16);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        // Open: no waiting.
        assert!(
            shared
                .wait_while_paused("chesscom:a", &mut cancel_rx)
                .await
                .is_ok()
        );

        // Paused: the wait does not return until the gate opens.
        gate.set(true);
        let held = tokio::time::timeout(
            std::time::Duration::from_millis(60),
            shared.wait_while_paused("chesscom:a", &mut cancel_rx),
        )
        .await;
        assert!(held.is_err(), "still waiting while paused");
        let opener = gate.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            opener.set(false);
        });
        assert!(
            shared
                .wait_while_paused("chesscom:a", &mut cancel_rx)
                .await
                .is_ok()
        );

        // Paused and cancelled: the cancel wins.
        gate.set(true);
        cancel_tx.send(true).unwrap();
        assert!(matches!(
            shared.wait_while_paused("chesscom:a", &mut cancel_rx).await,
            Err(EngineError::Cancelled)
        ));
    }

    /// New engine settings wait for the running game, and nothing else waits for them.
    #[tokio::test]
    async fn waiting_for_new_settings_never_blocks_a_branch_search() {
        let soon = std::time::Duration::from_secs(5);
        let state = Arc::new(EngineState::new());
        let gate = PauseGate::default();
        state.attach_pause(gate.clone());
        state.set_threads(1);
        let pool = SharedPool::new(state.clone(), 1, 16);
        let (_cancel, mut cancelled) = watch::channel(false);
        let running = pool
            .lease_slots("chesscom:a", 1, PathBuf::from("engine"), &mut cancelled)
            .await
            .unwrap();

        state.set_threads(2);
        let next_game = tokio::spawn({
            let pool = pool.clone();
            async move { pool.reconfigure_if_needed(None).await }
        });
        tokio::time::sleep(RECONFIGURE_POLL * 2).await;
        assert!(!next_game.is_finished(), "the running game keeps its pool");
        // What a branch search does first.
        let read = tokio::time::timeout(soon, pool.inner.read()).await;
        assert_eq!(read.expect("the pool stays readable").configured_threads, 1);

        drop(running);
        tokio::time::timeout(soon, next_game)
            .await
            .expect("applied once the pool is free")
            .unwrap();
        assert_eq!(pool.inner.read().await.configured_threads, 2);

        // A pause that begins during the wait ends it: the held game would never finish.
        let held = pool
            .lease_slots("chesscom:a", 1, PathBuf::from("engine"), &mut cancelled)
            .await
            .unwrap();
        state.set_threads(1);
        let next_game = tokio::spawn({
            let pool = pool.clone();
            async move { pool.reconfigure_if_needed(None).await }
        });
        tokio::time::sleep(RECONFIGURE_POLL).await;
        gate.set(true);
        tokio::time::timeout(soon, next_game)
            .await
            .expect("not stuck behind the held game")
            .unwrap();
        drop(held);
    }

    #[tokio::test]
    async fn no_engine_starts_after_the_shutdown() {
        let state = Arc::new(EngineState::new());
        state.choose(Some(PathBuf::from("engine")));
        let runner = EngineRunner::new(state, 1, 16);
        let position = runner.position_analyser();
        position.shutdown().await;
        let result = position.analyse_position(openply_core::START_FEN, 1).await;
        assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    }

    #[test]
    fn branch_searches_are_clamped_to_the_bounded_depth() {
        assert_eq!(position_depth(0), 1);
        assert_eq!(position_depth(10), 10);
        assert_eq!(position_depth(20), 20);
        assert_eq!(position_depth(99), 20);
    }

    #[test]
    fn exact_depth_searches_keep_the_requested_depth() {
        assert_eq!(exact_position_depth(0), 1);
        assert_eq!(exact_position_depth(24), 24);
        assert_eq!(exact_position_depth(99), 40);
    }

    #[test]
    fn identity_splits_into_a_profile_stamp() {
        assert_eq!(
            identity_parts("Stockfish 18"),
            ("stockfish".to_string(), "18".to_string())
        );
        assert_eq!(
            identity_parts("Lc0 v0.31.2"),
            ("lc0".to_string(), "v0.31.2".to_string())
        );
        assert_eq!(
            identity_parts("Stockfish dev-2026-01-01"),
            ("stockfish".to_string(), "dev-2026-01-01".to_string())
        );
        assert_eq!(
            identity_parts("Stockfish"),
            ("stockfish".to_string(), "unknown".to_string())
        );
        assert_eq!(
            identity_parts("   "),
            ("engine".to_string(), "unknown".to_string())
        );
    }

    #[test]
    fn slugs_are_safe_for_storage() {
        assert_eq!(slug("Stockfish 18"), "stockfish-18");
        assert_eq!(slug("  Fighter (NNUE)  "), "fighter-nnue");
        assert_eq!(slug(""), "");
    }

    #[test]
    fn the_profile_stamp_is_the_desktop_backend_with_our_thread_and_hash_budget() {
        let profile = profile_for(&identity("Stockfish 18"), 7, HASH_MB);
        assert_eq!(profile.id, "stockfish");
        assert_eq!(profile.version, "18");
        assert_eq!(profile.weights_hash, "abc123");
        assert_eq!(profile.backend, Backend::Desktop);
        assert_eq!(profile.threads, 7);
        assert_eq!(profile.hash_mb, 512);
        assert_eq!(profile.skill_limit, None);
    }

    #[test]
    fn discovery_results_are_offered_in_order_and_the_first_is_chosen() {
        let state = EngineState::new();
        assert_eq!(state.chosen(), None);
        state.set_candidates(vec![
            Candidate {
                path: PathBuf::from("C:/a/stockfish.exe"),
                name: "Stockfish 18".into(),
            },
            Candidate {
                path: PathBuf::from("C:/b/stockfish.exe"),
                name: "Stockfish 17".into(),
            },
        ]);
        assert_eq!(state.chosen(), Some(PathBuf::from("C:/a/stockfish.exe")));
        assert_eq!(state.candidates().len(), 2);
        assert_eq!(state.candidates()[1].name, "Stockfish 17");
    }

    #[test]
    fn an_explicit_choice_survives_rediscovery_and_a_stale_one_does_not() {
        let state = EngineState::new();
        state.set_candidates(vec![Candidate {
            path: PathBuf::from("C:/a/stockfish.exe"),
            name: "Stockfish 18".into(),
        }]);
        state.choose(Some(PathBuf::from("C:/b/stockfish.exe")));
        assert_eq!(state.chosen(), Some(PathBuf::from("C:/b/stockfish.exe")));

        // Rediscovery finds it: the choice is kept.
        state.set_candidates(vec![
            Candidate {
                path: PathBuf::from("C:/a/stockfish.exe"),
                name: "Stockfish 18".into(),
            },
            Candidate {
                path: PathBuf::from("C:/b/stockfish.exe"),
                name: "Stockfish 18".into(),
            },
        ]);
        assert_eq!(state.chosen(), Some(PathBuf::from("C:/b/stockfish.exe")));

        // Rediscovery does not: fall back to the first candidate.
        state.set_candidates(vec![Candidate {
            path: PathBuf::from("C:/a/stockfish.exe"),
            name: "Stockfish 18".into(),
        }]);
        assert_eq!(state.chosen(), Some(PathBuf::from("C:/a/stockfish.exe")));
    }

    #[test]
    fn the_status_reports_only_a_live_engine_as_running() {
        let state = EngineState::new();
        state.set_candidates(vec![Candidate {
            path: PathBuf::from("C:/a/stockfish.exe"),
            name: "Stockfish 18".into(),
        }]);
        let status = state.status(3, HASH_MB);
        assert!(!status.running);
        assert_eq!(status.name, None);
        assert_eq!(status.path.as_deref(), Some("C:/a/stockfish.exe"));
        assert_eq!(status.threads, 3);

        state.set_running(true, Some("Stockfish 18".into()));
        let status = state.status(3, HASH_MB);
        assert!(status.running);
        assert_eq!(status.name.as_deref(), Some("Stockfish 18"));
    }

    #[tokio::test]
    async fn without_an_engine_the_runner_reports_that_plainly() {
        let state = Arc::new(EngineState::new());
        let runner = EngineRunner::new(state.clone(), 2, HASH_MB);
        let game = crate::testing::game();
        let passes = crate::testing::evals(&game);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let request = AnalyseRequest {
            game: &game,
            passes: &[],
            seed: &passes.positions,
            engine_path: None,
            max_engines: 1,
            order: AnalysisOrderConfig::default(),
        };
        let error = runner.analyse(request, tx, cancel_rx).await.unwrap_err();
        assert!(matches!(error, EngineError::NotFound(_)), "{error}");
        assert!(!state.status(1, HASH_MB).running);
    }

    #[tokio::test]
    async fn a_missing_binary_is_not_reported_as_running() {
        let state = Arc::new(EngineState::new());
        let runner = EngineRunner::new(state.clone(), 2, HASH_MB);
        let game = crate::testing::game();
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let request = AnalyseRequest {
            game: &game,
            passes: &[],
            seed: &[],
            engine_path: Some(Path::new("C:/no/such/stockfish.exe")),
            max_engines: 1,
            order: AnalysisOrderConfig::default(),
        };
        assert!(runner.analyse(request, tx, cancel_rx).await.is_err());
        assert!(!state.status(1, HASH_MB).running);
    }

    /// Changing the Threads setting restarts the engine pool between games, and the new
    /// count shows in the status and in the profile stamped on the next analysis.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_thread_count_restarts_the_engine_between_games() {
        use openply_engine::analyze::Pass;
        use openply_engine::process::SearchLimit;

        let Some(path) = std::env::var_os("OPENPLY_TEST_STOCKFISH") else {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            return;
        };
        let _serial = REAL_ENGINE_LOCK.lock().await;
        let path = PathBuf::from(path);
        let state = Arc::new(EngineState::new());
        state.choose(Some(path.clone()));
        state.set_threads(1);
        let runner = EngineRunner::new(state.clone(), 2, 16);
        let game = crate::testing::game();
        let passes = vec![Pass {
            limit: SearchLimit::Depth(6),
            multipv: 1,
        }];
        let mut threads_seen = Vec::new();
        for wanted in [1, 2, 2] {
            state.set_threads(wanted);
            let (tx, _rx) = mpsc::unbounded_channel();
            let (_cancel_tx, cancel_rx) = watch::channel(false);
            let request = AnalyseRequest {
                game: &game,
                passes: &passes,
                seed: &[],
                engine_path: Some(path.as_path()),
                max_engines: usize::from(wanted),
                order: AnalysisOrderConfig::default(),
            };
            let evals = runner.analyse(request, tx, cancel_rx).await.unwrap();
            assert_eq!(evals.profile.threads, wanted, "stamped on the analysis");
            assert_eq!(state.reported_threads(), Some(wanted), "reported to the UI");
            threads_seen.push(evals.profile.threads);
        }
        assert_eq!(threads_seen, vec![1, 2, 2]);
        assert!(state.status(2, 16).running, "the restarted engine is up");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_branch_search_interleaves_with_a_real_game_on_one_two_thread_engine() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use openply_core::START_FEN;
        use openply_engine::analyze::Pass;
        use openply_engine::process::SearchLimit;

        let Some(path) = std::env::var_os("OPENPLY_TEST_STOCKFISH") else {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            return;
        };
        let _serial = REAL_ENGINE_LOCK.lock().await;
        let path = PathBuf::from(path);
        let state = Arc::new(EngineState::new());
        state.choose(Some(path.clone()));
        let runner = EngineRunner::new(state, 2, 32);
        let positions = runner.position_analyser();
        let finished = Arc::new(AtomicBool::new(false));
        let game = crate::testing::game();
        let passes = vec![Pass {
            limit: SearchLimit::Depth(24),
            multipv: 2,
        }];
        let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let done = finished.clone();
        let game_task = tokio::spawn(async move {
            let request = AnalyseRequest {
                game: &game,
                passes: &passes,
                seed: &[],
                engine_path: Some(path.as_path()),
                max_engines: 2,
                order: AnalysisOrderConfig::default(),
            };
            let result = runner.analyse(request, progress_tx, cancel_rx).await;
            done.store(true, Ordering::SeqCst);
            result
        });

        // The first position is done and the depth-24 pass is still running. The branch must get
        // the shared process next, not after the remaining positions, and must be capped at 20.
        let first = tokio::time::timeout(Duration::from_secs(30), progress_rx.recv())
            .await
            .expect("first game progress timed out");
        assert!(first.is_some());
        let branch = tokio::time::timeout(
            Duration::from_secs(20),
            positions.analyse_position(START_FEN, 99),
        )
        .await
        .expect("branch waited for the whole game")
        .unwrap();
        assert!(!finished.load(Ordering::SeqCst));
        assert_eq!(branch.fen, START_FEN);
        assert!(branch.depth <= 20, "branch depth {}", branch.depth);
        assert_eq!(branch.lines.len(), 3, "{branch:?}");

        let game = tokio::time::timeout(Duration::from_secs(90), game_task)
            .await
            .expect("game did not resume after the branch")
            .unwrap()
            .unwrap();
        assert_eq!(game.positions.len(), 5);
        assert!(
            game.positions
                .iter()
                .all(|position| !position.fen.is_empty())
        );
    }

    /// A UCI engine that scores every position `cp`, so a test can tell which one answered.
    #[cfg(unix)]
    fn scripted_engine(dir: &Path, name: &str, cp: i32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nwhile read -r line; do case \"$line\" in\n  uci) echo 'id name {name} 1'; echo uciok ;;\n  isready) echo readyok ;;\n  go*) echo 'info depth 10 multipv 1 score cp {cp} nodes 1 pv e2e4'; echo 'bestmove e2e4' ;;\n  quit) exit 0 ;;\nesac; done\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A UCI engine with Stockfish's strength options that scores 999 while it is limited, so a
    /// test can tell a leaked limit. It dies when it searches at Skill Level 1.
    #[cfg(unix)]
    fn limitable_engine(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("limitable");
        std::fs::write(
            &path,
            r#"#!/bin/sh
elo=false; skill=20
while read -r line; do case "$line" in
  uci) echo 'id name limitable 1'
    echo 'option name Skill Level type spin default 20 min 0 max 20'
    echo 'option name UCI_LimitStrength type check default false'
    echo 'option name UCI_Elo type spin default 1320 min 1320 max 3190'
    echo uciok ;;
  isready) echo readyok ;;
  'setoption name UCI_LimitStrength value '*) elo=${line##* } ;;
  'setoption name Skill Level value '*) skill=${line##* } ;;
  go*) [ "$skill" = 1 ] && exit 1
    if [ "$elo" = true ] || [ "$skill" != 20 ]; then
      echo 'info depth 10 multipv 1 score cp 999 nodes 1 pv e2e4'; echo 'bestmove a2a3'
    else
      echo 'info depth 10 multipv 1 score cp 20 nodes 1 pv e2e4'; echo 'bestmove e2e4'
    fi ;;
  quit) exit 0 ;;
esac; done
"#,
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_limited_opponent_never_reaches_other_searches_of_the_pool() {
        use openply_engine::analyze::Pass;

        let dir = tempfile::tempdir().unwrap();
        let path = limitable_engine(dir.path());
        let state = Arc::new(EngineState::new());
        state.choose(Some(path.clone()));
        // One worker, so every search below runs on the engine the opponent used.
        let runner = EngineRunner::new(state.clone(), 1, 16);
        let position = runner.position_analyser();
        assert_eq!(
            position.strength_ranges().await.unwrap(),
            StrengthRanges {
                elo: Some((1320, 3190)),
                skill: Some((0, 20)),
            }
        );
        let full = openply_core::Score::Cp(20);
        let limit = SearchLimit::MoveTimeMs(100);
        let start = openply_core::START_FEN;
        for strength in [Strength::Elo(1500), Strength::Skill(4)] {
            let chosen = position.choose_move(start, limit, strength).await;
            assert_eq!(chosen.unwrap(), "a2a3", "the limit applies");
            assert_eq!(score_of(&*position).await, full);

            position.choose_move(start, limit, strength).await.unwrap();
            let (tx, _rx) = mpsc::unbounded_channel();
            let (_cancel, cancelled) = watch::channel(false);
            let game = crate::testing::game();
            let request = AnalyseRequest {
                game: &game,
                passes: &[Pass {
                    limit: SearchLimit::Depth(10),
                    multipv: 1,
                }],
                seed: &[],
                engine_path: Some(path.as_path()),
                max_engines: 1,
                order: AnalysisOrderConfig::default(),
            };
            let evals = runner.analyse(request, tx, cancelled).await.unwrap();
            assert!(!evals.positions.is_empty());
            for line in evals.positions.iter().flat_map(|eval| &eval.lines) {
                assert_eq!(line.score, full);
            }
        }
        let chosen = position.choose_move(start, limit, Strength::Full).await;
        assert_eq!(chosen.unwrap(), "e2e4");

        // An engine that dies while it is limited is replaced by a full-strength one.
        let died = position.choose_move(start, limit, Strength::Skill(1)).await;
        assert!(matches!(died, Err(EngineError::Crashed)), "{died:?}");
        assert_eq!(score_of(&*position).await, full);
    }

    #[tokio::test]
    async fn a_real_engine_plays_at_its_limit_and_judges_at_full_strength() {
        let Some(path) = std::env::var_os("OPENPLY_TEST_STOCKFISH") else {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            return;
        };
        let _serial = REAL_ENGINE_LOCK.lock().await;
        let state = Arc::new(EngineState::new());
        state.choose(Some(PathBuf::from(path)));
        let position = EngineRunner::new(state, 1, 16).position_analyser();
        let ranges = position.strength_ranges().await.unwrap();
        let (lowest, highest) = ranges.elo.expect("Stockfish has UCI_Elo");
        assert!(lowest < highest);
        assert_eq!(ranges.skill, Some((0, 20)));
        // White can take a pawn for nothing. The weakest level plays something else about every
        // second time; full strength, on the same process right after, never does. A bigger gain
        // would not do: Stockfish 16 takes a free queen at every level.
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 1";
        let limit = SearchLimit::Depth(6);
        let mut missed = 0;
        for _ in 0..60 {
            let weak = position.choose_move(fen, limit, Strength::Skill(0)).await;
            missed += usize::from(weak.unwrap() != "f3e5");
            let judged = position.analyse_position(fen, 6).await.unwrap();
            assert_eq!(judged.best().expect("a line").uci, "f3e5");
            assert_eq!(judged.lines.len(), 3);
        }
        assert!(missed > 0, "the limit reached the engine");
        for strength in [Strength::Elo(lowest), Strength::Full] {
            position.choose_move(fen, limit, strength).await.unwrap();
        }
    }

    #[cfg(unix)]
    async fn score_of(position: &dyn PositionAnalyser) -> openply_core::Score {
        let eval = position
            .analyse_position(openply_core::START_FEN, 10)
            .await
            .expect("scripted engine answers");
        eval.best().expect("a line").score
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn position_searches_follow_a_changed_engine() {
        let dir = tempfile::tempdir().unwrap();
        let first = scripted_engine(dir.path(), "first", 11);
        let second = scripted_engine(dir.path(), "second", 22);
        let state = Arc::new(EngineState::new());
        state.choose(Some(first));
        let runner = EngineRunner::new(state.clone(), 2, 32);
        let position = runner.position_analyser();
        assert_eq!(score_of(&*position).await, openply_core::Score::Cp(11));

        state.choose(Some(second.clone()));
        assert_eq!(score_of(&*position).await, openply_core::Score::Cp(22));
        assert_eq!(runner.profile().unwrap().id, "second");

        // A game holding the pool keeps its engine; the search neither waits nor mixes engines.
        let (_cancel, mut cancelled) = watch::channel(false);
        let lease = runner
            .pool
            .lease_slots("chesscom:a", 1, second, &mut cancelled)
            .await
            .unwrap();
        state.choose(Some(scripted_engine(dir.path(), "third", 33)));
        assert_eq!(score_of(&*position).await, openply_core::Score::Cp(22));
        drop(lease);
        assert_eq!(score_of(&*position).await, openply_core::Score::Cp(33));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_profile_key_belongs_to_the_engine_that_was_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let first = scripted_engine(dir.path(), "first", 11);
        let second = scripted_engine(dir.path(), "second", 22);
        let runner = EngineRunner::new(Arc::new(EngineState::new()), 1, 32);
        let old = runner.profile_key(Some(&first)).await.expect("a profile");
        let new = runner.profile_key(Some(&second)).await.expect("a profile");
        assert_ne!(old, new, "cached evals of one engine must not seed another");
        assert_eq!(runner.profile().unwrap().id, "second");
    }

    #[tokio::test]
    async fn every_way_out_of_the_startup_scan_lets_jobs_start() {
        let state = Arc::new(EngineState::new());
        state.discovery_finished().await;
        let scan = state.begin_discovery();
        let waiting = state.clone();
        let wait = tokio::spawn(async move { waiting.discovery_finished().await });
        tokio::task::yield_now().await;
        assert!(!wait.is_finished());
        drop(scan);
        wait.await.unwrap();
    }
}
