//! Engine discovery state and the one engine process the app keeps.
//!
//! `openply_engine::discover` probes candidates at startup; the result is kept here so the settings
//! UI can offer it and the worker can start the engine lazily, on the first game that needs one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_core::{Backend, EngineProfile, GameEvals, PositionEval};
use openply_engine::analyze::{GameEngine, Progress, SearchFuture, analyse_game_with};
use openply_engine::discover::Candidate;
use openply_engine::process::{Engine, EngineConfig, EngineIdentity, SearchLimit};
use openply_engine::{EngineError, Result as EngineResult};
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::queue::{AnalyseRequest, BoxFuture, PauseGate, Runner};

/// Hash size for the app's single engine process.
pub const HASH_MB: u32 = 512;

/// Conservative default for the single engine process. Analysis is background work: leave most
/// of the machine available for the webview and everything else the user is doing. Two threads
/// also avoids SMT/logical-core saturation on laptops. A future engine setting can raise it
/// explicitly; never default to all-but-one logical CPU.
pub fn default_threads() -> u16 {
    2
}

/// Most threads the settings may ask for: every logical core but one stays free for the UI.
pub fn max_threads() -> u16 {
    let logical = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    max_threads_for(logical)
}

/// [`max_threads`] for a machine with `logical` logical cores.
pub fn max_threads_for(logical: usize) -> u16 {
    u16::try_from(logical.saturating_sub(1).max(1)).unwrap_or(u16::MAX)
}

/// The thread count the engine should run with: the user's setting clamped to `1..=max`, or the
/// conservative default (never more than the machine allows) when none is set.
pub fn resolve_threads(requested: Option<u16>, max: u16) -> u16 {
    let max = max.max(1);
    requested.unwrap_or_else(default_threads).clamp(1, max)
}

/// Try-a-move searches stay responsive even if a caller asks for a full-game depth.
fn position_depth(depth: u16) -> u16 {
    depth.clamp(1, 20)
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
}

#[derive(Debug, Default)]
struct Inner {
    candidates: Vec<Candidate>,
    /// Explicit setting, else the first discovered candidate.
    chosen: Option<PathBuf>,
    running: bool,
    name: Option<String>,
    /// Threads the next engine start should use (the Threads setting, resolved).
    wanted_threads: Option<u16>,
    /// Threads the running process was started with.
    running_threads: Option<u16>,
    /// Pause switch shared with the queue, once the worker is up.
    pause: Option<PauseGate>,
}

/// Shared engine state: discovery results, the resolved binary, and whether the process is up.
#[derive(Debug, Default)]
pub struct EngineState {
    inner: Mutex<Inner>,
}

impl EngineState {
    pub fn new() -> EngineState {
        EngineState::default()
    }

    /// Replace the discovered candidates and keep an explicit choice if it is still valid.
    pub fn set_candidates(&self, candidates: Vec<Candidate>) {
        let mut inner = self.lock();
        inner.chosen = inner
            .chosen
            .clone()
            .filter(|chosen| candidates.iter().any(|candidate| &candidate.path == chosen))
            .or_else(|| candidates.first().map(|candidate| candidate.path.clone()));
        inner.candidates = candidates;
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

    /// Choose an explicit binary (from settings). `None` falls back to the first candidate.
    pub fn choose(&self, path: Option<PathBuf>) {
        let mut inner = self.lock();
        inner.chosen = path.or_else(|| inner.candidates.first().map(|c| c.path.clone()));
    }

    pub fn chosen(&self) -> Option<PathBuf> {
        self.lock().chosen.clone()
    }

    /// Threads the next engine start uses. A running engine keeps its own count until the worker
    /// restarts it between games.
    pub fn set_threads(&self, threads: u16) {
        self.lock().wanted_threads = Some(threads);
    }

    pub fn wanted_threads(&self) -> Option<u16> {
        self.lock().wanted_threads
    }

    /// What the UI is told: the running process's count, else the one the next start will use.
    pub fn reported_threads(&self) -> Option<u16> {
        let inner = self.lock();
        inner.running_threads.or(inner.wanted_threads)
    }

    fn running_threads(&self) -> Option<u16> {
        self.lock().running_threads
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
        let inner = self.lock();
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
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// The engine's identity split into the profile's `id` and `version` fields.
pub fn identity_parts(name: &str) -> (String, String) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return ("engine".to_string(), "unknown".to_string());
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let id = slug(parts.next().unwrap_or(trimmed));
    let version = parts
        .next()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .unwrap_or("unknown")
        .to_string();
    (id, version)
}

/// Lowercase, with anything that is not a word character collapsed to `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// The profile stamp every analysis this app produces carries.
pub fn profile_for(identity: &EngineIdentity, threads: u16, hash_mb: u32) -> EngineProfile {
    let (id, version) = identity_parts(&identity.name);
    EngineProfile {
        id,
        version,
        weights_hash: identity.weights_hash.clone(),
        backend: Backend::Desktop,
        threads,
        hash_mb,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 1,
    }
}

/// One bounded branch-position search. Implementations share the same UCI process as game analysis.
pub trait PositionAnalyser: Send + Sync {
    fn analyse_position<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>>;
}

const POSITION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// The process behind both queue searches and branch searches. The async lock is acquired for one
/// UCI search at a time, never for a whole game, so queued branch work interleaves at position
/// boundaries without a second engine or overlapping commands on one protocol stream.
#[derive(Clone)]
struct SharedEngine {
    state: Arc<EngineState>,
    /// Threads to use when the settings have not said anything (the constructor's argument).
    threads: u16,
    hash_mb: u32,
    engine: Arc<tokio::sync::Mutex<Option<Engine>>>,
    /// The running process's identity and the thread count it was started with.
    identity: Arc<Mutex<Option<(EngineIdentity, u16)>>>,
}

impl SharedEngine {
    fn new(state: Arc<EngineState>, threads: u16, hash_mb: u32) -> SharedEngine {
        SharedEngine {
            state,
            threads,
            hash_mb,
            engine: Arc::new(tokio::sync::Mutex::new(None)),
            identity: Arc::new(Mutex::new(None)),
        }
    }

    fn profile(&self) -> Option<EngineProfile> {
        self.identity
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|(identity, threads)| profile_for(identity, *threads, self.hash_mb))
    }

    fn wanted_threads(&self) -> u16 {
        self.state.wanted_threads().unwrap_or(self.threads)
    }

    /// Between games: a running engine started with another thread count is shut down cleanly so
    /// the next start picks the new one up. Never called mid-game.
    async fn apply_threads(&self) {
        let wanted = self.wanted_threads();
        let mut slot = self.engine.lock().await;
        if slot.is_none()
            || self
                .state
                .running_threads()
                .is_none_or(|have| have == wanted)
        {
            return;
        }
        if let Some(engine) = slot.take() {
            tracing::info!(
                threads = wanted,
                "restarting the engine with a new thread count"
            );
            let _ = engine.shutdown().await;
        }
        *self
            .identity
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        self.state.set_running(false, None);
    }

    async fn ensure_started(
        &self,
        slot: &mut Option<Engine>,
        path: Option<&Path>,
    ) -> EngineResult<()> {
        if slot.is_some() {
            return Ok(());
        }
        let path = path.ok_or_else(|| {
            EngineError::NotFound("no engine is configured and none was discovered".to_string())
        })?;
        let threads = self.wanted_threads();
        let config = EngineConfig {
            path: path.to_path_buf(),
            threads,
            hash_mb: self.hash_mb,
            options: Vec::new(),
        };
        let engine = Engine::start(config).await?;
        *self
            .identity
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some((engine.identity().clone(), threads));
        self.state
            .set_running(true, Some(engine.identity().name.clone()));
        self.state.set_running_threads(Some(threads));
        *slot = Some(engine);
        Ok(())
    }

    async fn recover<T>(&self, result: &EngineResult<T>) {
        if matches!(
            result,
            Err(EngineError::Crashed
                | EngineError::Protocol(_)
                | EngineError::Timeout(_)
                | EngineError::Io(_))
        ) {
            // A dead or confused process must not be reused for the next job.
            *self.engine.lock().await = None;
            *self
                .identity
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
            self.state.set_running(false, None);
        }
    }

    async fn start_game(&self) -> EngineResult<()> {
        self.apply_threads().await;
        let path = self.state.chosen();
        let result = {
            let mut slot = self.engine.lock().await;
            self.ensure_started(&mut slot, path.as_deref()).await?;
            GameEngine::new_game(slot.as_mut().expect("engine started")).await
        };
        self.recover(&result).await;
        result
    }

    async fn wait_while_paused(&self, cancel: &mut watch::Receiver<bool>) -> EngineResult<()> {
        let Some(gate) = self.state.pause_gate() else {
            return Ok(());
        };
        while gate.is_paused() {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            tokio::select! {
                () = gate.wait_resumed() => {}
                changed = cancel.changed() => {
                    if changed.is_err() || *cancel.borrow() {
                        return Err(EngineError::Cancelled);
                    }
                }
            }
        }
        Ok(())
    }

    async fn search_one(
        &self,
        fen: &str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &mut watch::Receiver<bool>,
    ) -> EngineResult<PositionEval> {
        // A paused queue holds the engine idle between positions; a cancel still gets through.
        self.wait_while_paused(cancel).await?;
        let path = self.state.chosen();
        let result = {
            let mut slot = self.engine.lock().await;
            self.ensure_started(&mut slot, path.as_deref()).await?;
            GameEngine::analyse_one(
                slot.as_mut().expect("engine started"),
                fen,
                limit,
                multipv,
                cancel,
            )
            .await
        };
        self.recover(&result).await;
        result
    }
}

impl GameEngine for SharedEngine {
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

impl PositionAnalyser for SharedEngine {
    fn analyse_position<'a>(
        &'a self,
        fen: &'a str,
        depth: u16,
    ) -> BoxFuture<'a, EngineResult<PositionEval>> {
        Box::pin(async move {
            let path = self.state.chosen();
            let result = {
                let mut slot = self.engine.lock().await;
                self.ensure_started(&mut slot, path.as_deref()).await?;
                bounded_position(slot.as_mut().expect("engine started"), fen, depth).await
            };
            self.recover(&result).await;
            result
        })
    }
}

/// Stop and drain a branch search at the timeout so the UCI stream stays synchronized for the
/// queued game. Multi-PV 3 is part of the branch command's contract.
async fn bounded_position(
    engine: &mut Engine,
    fen: &str,
    depth: u16,
) -> EngineResult<PositionEval> {
    let handle = engine.handle();
    let future = engine.analyse(fen, SearchLimit::Depth(position_depth(depth)), 3);
    tokio::pin!(future);
    tokio::select! {
        result = &mut future => result,
        _ = tokio::time::sleep(POSITION_TIMEOUT) => {
            handle.stop();
            match future.await {
                Ok(_) | Err(EngineError::Cancelled) => Err(EngineError::Timeout(15_000)),
                Err(error) => Err(error),
            }
        }
    }
}

/// Owns the app's single engine process and restarts it after a crash.
pub struct EngineRunner {
    shared: SharedEngine,
}

impl EngineRunner {
    pub fn new(state: Arc<EngineState>, threads: u16, hash_mb: u32) -> EngineRunner {
        EngineRunner {
            shared: SharedEngine::new(state, threads, hash_mb),
        }
    }

    /// A cloneable handle to the same process the queue uses, not a second engine.
    pub fn position_analyser(&self) -> Arc<dyn PositionAnalyser> {
        Arc::new(self.shared.clone())
    }

    /// Profile of the running engine, if it has started.
    pub fn profile(&self) -> Option<EngineProfile> {
        self.shared.profile()
    }

    pub fn threads(&self) -> u16 {
        self.shared.threads
    }

    pub fn hash_mb(&self) -> u32 {
        self.shared.hash_mb
    }
}

impl Runner for EngineRunner {
    fn analyse<'a>(
        &'a mut self,
        request: AnalyseRequest<'a>,
        progress: mpsc::UnboundedSender<Progress>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, EngineResult<GameEvals>> {
        Box::pin(async move {
            let Some(path) = request.engine_path else {
                return Err(EngineError::NotFound(
                    "no engine is configured and none was discovered".to_string(),
                ));
            };
            self.shared.apply_threads().await;
            {
                let mut slot = self.shared.engine.lock().await;
                self.shared.ensure_started(&mut slot, Some(path)).await?;
            }
            let profile = self
                .profile()
                .ok_or_else(|| EngineError::Spawn("the engine reported no identity".to_string()))?;
            let result = analyse_game_with(
                &mut self.shared,
                &profile,
                request.game,
                request.passes,
                request.seed,
                progress,
                cancel,
            )
            .await;
            self.shared.recover(&result).await;
            result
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

    #[tokio::test]
    async fn a_paused_queue_holds_the_next_search_until_resumed_or_cancelled() {
        let state = Arc::new(EngineState::new());
        let gate = PauseGate::default();
        state.attach_pause(gate.clone());
        let shared = SharedEngine::new(state, 2, 16);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        // Open: no waiting.
        assert!(shared.wait_while_paused(&mut cancel_rx).await.is_ok());

        // Paused: the wait does not return until the gate opens.
        gate.set(true);
        let held = tokio::time::timeout(
            std::time::Duration::from_millis(60),
            shared.wait_while_paused(&mut cancel_rx),
        )
        .await;
        assert!(held.is_err(), "still waiting while paused");
        let opener = gate.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            opener.set(false);
        });
        assert!(shared.wait_while_paused(&mut cancel_rx).await.is_ok());

        // Paused and cancelled: the cancel wins.
        gate.set(true);
        cancel_tx.send(true).unwrap();
        assert!(matches!(
            shared.wait_while_paused(&mut cancel_rx).await,
            Err(EngineError::Cancelled)
        ));
    }

    #[test]
    fn branch_searches_are_clamped_to_the_bounded_depth() {
        assert_eq!(position_depth(0), 1);
        assert_eq!(position_depth(10), 10);
        assert_eq!(position_depth(20), 20);
        assert_eq!(position_depth(99), 20);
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
        let mut runner = EngineRunner::new(state.clone(), 2, HASH_MB);
        let game = crate::testing::game();
        let passes = crate::testing::evals(&game);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let request = AnalyseRequest {
            game: &game,
            passes: &[],
            seed: &passes.positions,
            engine_path: None,
        };
        let error = runner.analyse(request, tx, cancel_rx).await.unwrap_err();
        assert!(matches!(error, EngineError::NotFound(_)), "{error}");
        assert!(!state.status(1, HASH_MB).running);
    }

    #[tokio::test]
    async fn a_missing_binary_is_not_reported_as_running() {
        let state = Arc::new(EngineState::new());
        let mut runner = EngineRunner::new(state.clone(), 2, HASH_MB);
        let game = crate::testing::game();
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let request = AnalyseRequest {
            game: &game,
            passes: &[],
            seed: &[],
            engine_path: Some(Path::new("C:/no/such/stockfish.exe")),
        };
        assert!(runner.analyse(request, tx, cancel_rx).await.is_err());
        assert!(!state.status(1, HASH_MB).running);
    }

    /// Changing the Threads setting restarts the one engine process between games, and the new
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
        let mut runner = EngineRunner::new(state.clone(), 2, 16);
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
        let mut runner = EngineRunner::new(state, 2, 32);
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
}
