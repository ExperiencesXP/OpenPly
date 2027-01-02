//! The command surface: one `Backend` value that owns the archive, the settings cache, engine
//! discovery and the analysis queue, and one method per UI command.
//!
//! Everything here is Tauri-free so the whole surface is unit-testable against a temp archive;
//! [`crate::ipc`] is the thin `#[tauri::command]` layer over it.

mod analysis;
mod engine;
mod grading;
mod import_sync;
mod library;
mod link_host;
mod review;
mod settings;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

pub use openply_analysis::grade_context;
use openply_core::archive::Archive;
use openply_puzzles::store::PuzzleStore;

use crate::engine::{
    EngineState, HASH_MB, PositionAnalyser, default_threads, max_threads, resolve_threads,
};
use crate::error::AppError;
use crate::puzzles::DownloadControl;
use crate::queue::{AnalysisQueue, EventSink, Jobs, QueueSnapshot, Runner, Worker};
use crate::settings::QueueOnStart;

pub use analysis::{BatchReport, PositionValidation};
pub use engine::{EngineComparison, EngineComparisonSide, EngineReport};
pub use grading::{GradingStatus, KEY_GRADING_NOTICE_SEEN, RegradeReport};
pub use import_sync::{
    AUTO_SYNC_MAX_MINUTES, AUTO_SYNC_MIN_MINUTES, AccountGameCounts, AccountView, ImportOutcome,
    KEY_AUTO_SYNC, RemoveGames, StoreCounts, SyncOutcome, SyncProgress,
};
pub use library::{EditablePgn, GameListItem, PgnEditOutcome};
pub use link_host::{
    LINK_EXE_ENV, LinkBrowserStatus, LinkCheckReport, LinkHostReport, link_host_path,
    locate_link_binary,
};
pub use review::{BranchGrade, ReviewSeed};
pub use settings::{SettingsCache, SettingsSave};

/// The worker task the app spawns at startup. It owns everything it touches, so it is `'static`.
pub type WorkerFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Forwards queue/sync/progress events to `QueuePublisher` while letting `analysis_partial`
/// reach the raw `EventSink` (the webview or test recorder) without touching `link_queue.rs`.
struct BackendEvents {
    raw: Arc<dyn EventSink>,
    publisher: Arc<crate::link_queue::QueuePublisher>,
}

impl EventSink for BackendEvents {
    fn analysis_progress(&self, progress: &crate::queue::AnalysisProgress) {
        self.publisher.analysis_progress(progress);
    }

    fn analysis_partial(&self, partial: &crate::queue::AnalysisPartial) {
        self.raw.analysis_partial(partial);
    }

    fn queue_changed(&self, snapshot: &QueueSnapshot) {
        self.publisher.queue_changed(snapshot);
    }

    fn queue_resume(&self, state: &crate::queue::ResumeState) {
        self.publisher.queue_resume(state);
    }

    fn sync_progress(&self, progress: &SyncProgress) {
        self.publisher.sync_progress(progress);
    }

    fn continuous_status(&self, status: &crate::continuous::ContinuousStatus) {
        self.raw.continuous_status(status);
    }
}

/// Says that the worker has ended, however it did.
struct WorkerRunning(tokio::sync::watch::Sender<bool>);

impl Drop for WorkerRunning {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

/// Everything the commands need.
pub struct Backend {
    pub(super) archive: Arc<Mutex<Archive>>,
    pub(crate) puzzles: PuzzleStore,
    pub(crate) database_path: PathBuf,
    pub(crate) puzzle_download: Arc<DownloadControl>,
    pub(super) explorer: crate::openings::OpeningExplorerClient,
    pub(super) wikibooks: crate::wikibooks::WikibooksClient,
    pub(crate) translation: crate::opening_translation::TranslationJob,
    pub(crate) library_export: crate::library_export::ExportJobs,
    pub(super) settings: Arc<SettingsCache>,
    pub(super) engine: Arc<EngineState>,
    pub(super) queue: Arc<AnalysisQueue>,
    pub(super) continuous: Arc<crate::continuous::ContinuousDeepener>,
    pub(super) events: Arc<dyn EventSink>,
    publisher: Arc<crate::link_queue::QueuePublisher>,
    pub(super) position: Option<Arc<dyn PositionAnalyser>>,
    /// Whether the future [`Backend::worker`] handed out still exists.
    worker_running: tokio::sync::watch::Sender<bool>,
    runner: Mutex<Option<Arc<dyn Runner>>>,
    jobs: Mutex<Option<Jobs>>,
    pub(super) threads: u16,
    pub(super) hash_mb: u32,
    /// Facts and reports derived from this archive, reused across insights requests while the
    /// games they came from are unchanged.
    pub(crate) insights_cache: openply_insights::FileInsights,
    /// Sidecar position index built in resumable background steps for fast position search.
    pub(crate) position_index: Arc<crate::position_indexer::PositionIndexer>,
    /// One engine comparison at a time: each one starts two engine processes with their own hash.
    pub(super) compare_gate: tokio::sync::Semaphore,
    pub(super) install_gate: tokio::sync::Mutex<()>,
    /// Only the visible board owns an unbounded search.
    pub(super) live_search: tokio::sync::watch::Sender<Option<Arc<u32>>>,
}

impl Backend {
    /// Open the archive at `path` (creating its directory), load settings and wire the queue.
    ///
    /// The worker and engine discovery are started by the caller: [`Backend::worker`] hands out the
    /// worker future, [`Backend::engine`] the discovery state.
    pub fn open(
        path: &Path,
        engine: Arc<EngineState>,
        runner: Box<dyn Runner>,
        threads: u16,
        hash_mb: u32,
        events: Arc<dyn EventSink>,
    ) -> Result<Backend, AppError> {
        Backend::open_with_vault(
            path,
            engine,
            runner,
            threads,
            hash_mb,
            events,
            crate::secrets::SecretVault::for_app(),
        )
    }

    pub fn open_with_vault(
        path: &Path,
        engine: Arc<EngineState>,
        runner: Box<dyn Runner>,
        threads: u16,
        hash_mb: u32,
        events: Arc<dyn EventSink>,
        vault: crate::secrets::SecretVault,
    ) -> Result<Backend, AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        engine.set_data_dir(path.parent().unwrap_or(Path::new(".")).to_path_buf());
        let archive = Archive::open(path)?;
        let reclassified = crate::openings::recompute_openings(&archive)?;
        if reclassified > 0 {
            tracing::info!(games = reclassified, "archive openings recomputed");
        }
        tracing::info!(archive = %path.display(), "archive opened");
        openply_link::redact::protect(archive.list_accounts()?.iter().map(|a| &a.username));
        let puzzles = PuzzleStore::open(path)?;
        puzzles.ensure_starter()?;
        // What the previous run left in the queue; re-queued once the queue exists.
        let mut resume = crate::link_queue::saved_resume_state(&archive);
        let archive = Arc::new(Mutex::new(archive));
        let settings = Arc::new(SettingsCache::load_with(archive.clone(), vault));
        match settings.get().queue_on_start {
            QueueOnStart::Keep => {}
            QueueOnStart::Resume => resume.paused = false,
            QueueOnStart::Pause => resume.paused |= !resume.jobs.is_empty(),
        }
        engine.set_threads(resolve_threads(
            settings.get().engine_threads.or(Some(threads)),
            max_threads(),
        ));
        let initial_settings = settings.get();
        let continuous =
            crate::continuous::ContinuousDeepener::new(initial_settings.infinite_review_enabled());
        engine.set_extra_options(
            initial_settings.engine_syzygy_path,
            initial_settings.engine_uci_options,
        );
        // The Link host (a separate process) reads the queue from the archive to tell the
        // browser extension which games are queued.
        let publisher = Arc::new(crate::link_queue::QueuePublisher::start(
            events.clone(),
            archive.clone(),
        ));
        let events: Arc<dyn EventSink> = Arc::new(BackendEvents {
            raw: events,
            publisher: publisher.clone(),
        });
        let (queue, jobs, _state) = AnalysisQueue::new(events.clone());
        let restored = queue.restore(&resume);
        if restored > 0 {
            tracing::info!(
                games = restored,
                paused = resume.paused,
                "analysis queue restored"
            );
        }
        Ok(Backend {
            archive,
            puzzles,
            database_path: path.to_path_buf(),
            puzzle_download: Arc::new(DownloadControl::default()),
            explorer: crate::openings::OpeningExplorerClient::default(),
            wikibooks: crate::wikibooks::WikibooksClient::default(),
            translation: crate::opening_translation::TranslationJob::default(),
            library_export: crate::library_export::ExportJobs::default(),
            settings,
            engine,
            queue: Arc::new(queue),
            continuous,
            events,
            publisher,
            position: None,
            worker_running: tokio::sync::watch::Sender::new(false),
            runner: Mutex::new(Some(Arc::from(runner))),
            jobs: Mutex::new(Some(jobs)),
            threads,
            hash_mb,
            insights_cache: openply_insights::FileInsights::new(path),
            position_index: crate::position_indexer::PositionIndexer::start(path),
            compare_gate: tokio::sync::Semaphore::new(1),
            install_gate: tokio::sync::Mutex::new(()),
            live_search: tokio::sync::watch::Sender::new(None),
        })
    }

    /// Attach the shared engine's bounded branch-search handle without changing the queue contract.
    pub fn with_position_analyser(mut self, analyser: Arc<dyn PositionAnalyser>) -> Backend {
        self.position = Some(analyser);
        self
    }

    /// The worker future, once. `None` when it was already taken.
    pub fn worker(&self) -> Option<WorkerFuture> {
        let jobs = take(&self.jobs)?;
        let runner = take(&self.runner)?;
        let worker = Worker {
            archive: self.archive.clone(),
            runner: Box::new(Arc::clone(&runner)),
            events: self.events.clone(),
            settings: self.settings.clone(),
            state: self.queue.state(),
            engine: self.engine.clone(),
        }
        .run(jobs);
        let continuous = crate::continuous::run(crate::continuous::ContinuousContext {
            deepener: self.continuous.clone(),
            archive: self.archive.clone(),
            runner,
            events: self.events.clone(),
            settings: self.settings.clone(),
            queue_state: self.queue.state(),
            engine: self.engine.clone(),
            local_cache: self.queue.local_cache(),
            live_search: self.live_search.subscribe(),
        });
        self.worker_running.send_replace(true);
        let running = WorkerRunning(self.worker_running.clone());
        Some(Box::pin(async move {
            let _running = running;
            tokio::join!(worker, continuous);
        }))
    }

    /// Stop everything that works on the archive, in order, when the app closes: the queue and
    /// the live search, then the engines, then the queue's own notes for the next start. Finished
    /// passes are stored on the way. The caller limits how long this may take; the archive is
    /// sound at any moment, and an analysis cut short is taken up again at the next start.
    pub async fn shutdown(&self) {
        self.continuous.close();
        self.queue.close();
        self.live_search.send_replace(None);
        let _ = self
            .worker_running
            .subscribe()
            .wait_for(|running| !running)
            .await;
        self.publisher.flush().await;
        self.position_index.shutdown();
        if let Some(position) = &self.position {
            position.shutdown().await;
        }
    }

    pub fn engine(&self) -> Arc<EngineState> {
        self.engine.clone()
    }

    pub fn archive(&self) -> Arc<Mutex<Archive>> {
        self.archive.clone()
    }

    pub fn queue(&self) -> Arc<AnalysisQueue> {
        self.queue.clone()
    }

    pub(crate) fn cached_json(&self, key: &str) -> Option<serde_json::Value> {
        lock(&self.archive).get_cached_position(key).ok().flatten()
    }

    pub(crate) fn cache_json(&self, key: &str, value: &serde_json::Value) {
        if let Err(error) = lock(&self.archive).put_cached_position(key, value) {
            tracing::debug!(%error, "could not cache an answer");
        }
    }

    /// The folder the archive (and every download) lives in.
    pub fn data_dir(&self) -> PathBuf {
        self.database_path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }
}

/// The app's archive path (from `openply_core::paths`), for callers before the backend exists.
pub fn archive_path() -> PathBuf {
    openply_core::paths::default_archive_path()
}

/// Threads and hash for the single engine process: one core left for the UI, 512 MB.
pub fn engine_budget() -> (u16, u32) {
    (default_threads(), HASH_MB)
}

fn take<T>(slot: &Mutex<Option<T>>) -> Option<T> {
    lock(slot).take()
}

/// Shown when a lookup is refused to keep a screenshot-derived position on this computer.
pub(crate) const LOCAL_ONLY_REFUSAL: &str = "this position matches one read from a screenshot, \
     so it stays on this computer and is not sent to an online service";

/// Refuses a lookup that would send a screenshot-derived position off this computer. A provenance
/// record that cannot be read is an error here too, so the lookup does not happen.
pub(crate) fn refuse_local_only(
    archive: &Archive,
    game_id: Option<&str>,
    fen: &str,
) -> Result<(), AppError> {
    if archive.position_is_local_only(game_id, fen)? {
        return Err(AppError::Invalid(LOCAL_ONLY_REFUSAL.to_string()));
    }
    Ok(())
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use std::time::Duration;

    use crate::engine::PositionAnalyser;
    use crate::queue::{AnalyseRequest, BoxFuture, EventSink, Runner};
    use crate::settings::AnalysisDepth;
    use crate::testing;
    use openply_analysis::RULES_VERSION;
    use openply_core::{Game, GameEvals, Line, Platform, PositionEval, Score};
    use openply_engine::EngineError;
    use openply_engine::analyze::Progress;
    use tokio::sync::{mpsc, watch};

    /// A runner that never analyses: the command tests do not need an engine.
    pub(super) struct IdleRunner;

    impl Runner for IdleRunner {
        fn analyse<'a>(
            &'a self,
            _request: AnalyseRequest<'a>,
            _progress: mpsc::UnboundedSender<Progress>,
            _cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async { Err(EngineError::Cancelled) })
        }
    }

    #[derive(Default)]
    pub(super) struct ScriptedPositions {
        pub(super) calls: Mutex<Vec<(String, u16)>>,
    }

    impl PositionAnalyser for ScriptedPositions {
        fn analyse_position<'a>(
            &'a self,
            fen: &'a str,
            depth: u16,
        ) -> BoxFuture<'a, Result<PositionEval, EngineError>> {
            Box::pin(async move {
                lock(&self.calls).push((fen.to_string(), depth));
                let line = |uci: &str| Line {
                    uci: uci.to_string(),
                    score: Score::Cp(20),
                    pv: vec![uci.to_string()],
                    depth,
                    nodes: None,
                };
                Ok(PositionEval {
                    fen: fen.to_string(),
                    depth,
                    lines: vec![line("e2e4"), line("d2d4"), line("g1f3")],
                    source: Some(openply_core::Backend::Desktop),
                    search_ms: None,
                })
            })
        }
    }

    pub(super) struct Silent;

    impl EventSink for Silent {
        fn analysis_progress(&self, _progress: &crate::queue::AnalysisProgress) {}
    }

    pub(super) fn backend_at(path: &Path) -> Backend {
        Backend::open(
            path,
            Arc::new(EngineState::new()),
            Box::new(IdleRunner),
            default_threads(),
            HASH_MB,
            Arc::new(Silent),
        )
        .expect("backend opens")
    }

    #[test]
    fn the_analysis_queue_survives_a_restart() {
        use crate::queue::{BatchItem, SETTING_QUEUE_RESUME, Size};
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        {
            // No worker runs here, so the games stay queued.
            let backend = backend_at(&path);
            backend.queue().request("chesscom:1", AnalysisDepth::Deep);
            backend.queue().request_batch(
                &[BatchItem {
                    id: "chesscom:2".to_string(),
                    size: Size::default(),
                }],
                AnalysisDepth::Maximum,
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let saved = lock(&backend.archive())
                    .get_setting(SETTING_QUEUE_RESUME)
                    .unwrap();
                if saved.is_some_and(|value| {
                    value["jobs"].as_array().is_some_and(|jobs| jobs.len() == 2)
                }) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the queue was never saved"
                );
                std::thread::yield_now();
            }
        }

        let reopened = backend_at(&path);
        let snapshot = reopened.queue().snapshot();
        let queued: Vec<(&str, AnalysisDepth)> = snapshot
            .queued
            .iter()
            .map(|entry| (entry.id.as_str(), entry.target))
            .collect();
        assert_eq!(
            queued,
            [
                ("chesscom:1", AnalysisDepth::Deep),
                ("chesscom:2", AnalysisDepth::Maximum)
            ]
        );
    }

    /// A backend over a fresh archive in `dir`, without an engine (for other modules' tests).
    pub(crate) fn test_backend(dir: &Path) -> Backend {
        backend_at(&archive_in(dir))
    }

    pub(super) fn backend() -> (tempfile::TempDir, Backend) {
        let dir = tempfile::tempdir().unwrap();
        let backend = backend_at(&archive_in(dir.path()));
        (dir, backend)
    }

    /// The archive file [`backend`] creates inside its temp dir.
    pub(super) fn archive_in(dir: &Path) -> PathBuf {
        dir.join("data").join("openply.sqlite")
    }

    pub(crate) fn with_fixture_game() -> (tempfile::TempDir, Backend, Game) {
        let (dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        backend
            .add_account(Platform::ChessCom, testing::WHITE)
            .unwrap();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            archive.put_evals(&evals).unwrap();
            archive.put_analysis(&analysis).unwrap();
        }
        (dir, backend, game)
    }

    /// Keep the archive locked from another thread until the answer is dropped.
    pub(crate) fn hold_archive(backend: &Backend) -> std::sync::mpsc::Sender<()> {
        let archive = backend.archive();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (locked, is_locked) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _guard = lock(&archive);
            locked.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(20));
        });
        is_locked.recv().unwrap();
        release
    }

    /// Runs `work` while the archive is locked and requires that the async thread stays free.
    pub(crate) async fn stays_responsive<T>(backend: &Backend, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        let held = hold_archive(backend);
        let started = std::time::Instant::now();
        let early = tokio::time::timeout(Duration::from_millis(200), &mut work).await;
        assert!(early.is_err(), "the work needs the archive");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the async thread was blocked"
        );
        drop(held);
        work.await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closing_ends_the_worker_and_the_live_search_and_keeps_the_queue() {
        let (dir, backend) = backend();
        let worker = tokio::spawn(backend.worker().unwrap());
        backend.pause_analysis();
        backend
            .queue()
            .request("chesscom:waiting", AnalysisDepth::Deep);
        let live = backend.run_live_search(1, std::future::pending());
        let close = async {
            while backend.live_search.borrow().is_none() {
                tokio::task::yield_now().await;
            }
            backend.shutdown().await;
        };
        let closed = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(live, close).0
        });
        closed.await.expect("closes promptly").unwrap();
        worker.await.unwrap();
        let saved =
            crate::link_queue::saved_resume_state(&Archive::open(&archive_in(dir.path())).unwrap());
        assert!(saved.paused);
        assert_eq!(saved.jobs.len(), 1);
        assert_eq!(saved.jobs[0].id, "chesscom:waiting");
    }

    #[test]
    fn the_archive_directory_is_created_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("nested")
            .join("deeper")
            .join("openply.sqlite");
        assert!(!path.exists());
        let _backend = backend_at(&path);
        assert!(path.exists());
    }

    #[test]
    fn the_archive_path_matches_the_shared_resolution() {
        assert_eq!(archive_path(), openply_core::paths::default_archive_path());
        let (threads, hash) = engine_budget();
        assert_eq!(threads, default_threads());
        assert_eq!(hash, 512);
    }

    #[test]
    fn the_grade_context_carries_the_ratings_and_the_rules_version() {
        let (game, _evals) = testing::analysed_fixture();
        let context = grade_context(&game);
        assert_eq!(context.white_rating, game.white.rating);
        assert_eq!(context.black_rating, game.black.rating);
        assert_eq!(context.rules_version, RULES_VERSION);
    }

    /// A sink that keeps every event, so a command test can assert what the UI would have seen.
    #[derive(Default)]
    pub(super) struct Recorded {
        analysis: Mutex<Vec<crate::queue::AnalysisProgress>>,
        pub(super) sync: Mutex<Vec<SyncProgress>>,
    }

    impl EventSink for Recorded {
        fn analysis_progress(&self, progress: &crate::queue::AnalysisProgress) {
            lock(&self.analysis).push(progress.clone());
        }

        fn sync_progress(&self, progress: &SyncProgress) {
            lock(&self.sync).push(progress.clone());
        }
    }

    pub(super) fn backend_listening(path: &Path, events: Arc<Recorded>) -> Backend {
        Backend::open(
            path,
            Arc::new(EngineState::new()),
            Box::new(IdleRunner),
            default_threads(),
            HASH_MB,
            events,
        )
        .expect("backend opens")
    }
}
