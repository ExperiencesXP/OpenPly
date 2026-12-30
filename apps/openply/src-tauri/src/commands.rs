//! The command surface: one `Backend` value that owns the archive, the settings cache, engine
//! discovery and the analysis queue, and one method per UI command.
//!
//! Everything here is Tauri-free so the whole surface is unit-testable against a temp archive;
//! [`crate::ipc`] is the thin `#[tauri::command]` layer over it.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use openply_analysis::book::OpeningBook;
use openply_analysis::cause::refresh_blunder_causes;
pub use openply_analysis::grade_context;
use openply_analysis::{GradeOptions, RULES_VERSION, grade_available_plies, grade_game};
use openply_coach::{
    CoachLanguage, CoachNote, CoachVoice, PositionReply, TriedMove, coach_notes_with_evals,
    coach_notes_with_voice, position_talk,
};
use openply_core::archive::{
    AccountSyncCheckpoint, AnalysisStudy, Archive, DecisionEntry, GameQuery, GameSummary,
    ImportMode, OwnerSide, ReviewBookmark, ReviewProgress, ReviewStatus, StaleAnalysisRow,
    TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals, UpsertOutcome, UpsertResult,
    mark_pgn_local_only,
};
use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend as EvalBackend, BlunderCause, Color,
    EngineProfile, Game, GameAnalysis, GameEvals, GameId, GameRatings, GameResult, LinkedAccount,
    MoveClass, MoveRecord, Opening, Platform, Player, PositionEval, Result as CoreResult,
    SideAccuracy, Speed,
};
use openply_import::ImportError;
use openply_import::chesscom::ChessComClient;
use openply_import::lichess::LichessClient;
use openply_link::manifest::{
    BrowserStatus, BrowserTarget, ChromiumExtensionId, Installer, ManifestFormat, NativeHost,
};
use openply_puzzles::store::PuzzleStore;
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, FromSetup, PositionErrorKinds};

use crate::bundle::{ReviewBundle, build_bundle_with_voice};
use crate::puzzles::DownloadControl;
use openply_engine::discover::Candidate;
use openply_engine::process::{Engine, EngineConfig, SearchLimit, Strength, StrengthRanges};

use crate::engine::{
    EngineState, EngineStatus, HASH_MB, PositionAnalyser, default_threads, max_threads,
    resolve_threads,
};
use crate::error::AppError;
use crate::ipc::blocking;
use crate::queue::{
    AnalysisPhase, AnalysisQueue, BatchItem, EventSink, Jobs, QueueSnapshot, RequestOutcome,
    Runner, SettingsSource, Size, Worker,
};
use crate::sealed_live::{SEALED_LIVE_WARNING, SealedLiveWarning, gate};
use crate::settings::{
    AnalysisDepth, QueueOnOpen, QueueOnPause, QueueOnStart, QueuePrioritisePaused, Settings,
};

/// Environment override for the `openply-link` binary the settings can register.
pub const LINK_EXE_ENV: &str = "OPENPLY_LINK_PATH";

/// The worker task the app spawns at startup. It owns everything it touches, so it is `'static`.
pub type WorkerFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// One row of the game list the UI shows (`AppSource.listLibrary`). The first block is what the
/// command has always returned; the second carries the facts the library screen needs, so it no
/// longer has to follow every visible row with `get_game` + `get_analysis` (UI README, "Backend
/// gaps"). Every added field is optional in `appTypes.ts#LibraryRow`, so old and new agree.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameListItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub platform: Platform,
    pub result: String,
    pub speed: Option<String>,
    pub started_at: Option<i64>,
    /// Accuracy of the archive owner's side (white's when the colour is unknown), default method.
    pub accuracy: Option<f64>,
    pub analysed: bool,
    pub white: Player,
    pub black: Player,
    pub user_color: Option<Color>,
    pub owner_side: OwnerSide,
    /// The time control exactly as the source wrote it (`"180+2"`, `"1/86400"`), never re-formatted.
    pub time_control_raw: String,
    pub opening: Option<Opening>,
    /// Where a practice/play-out game was started from, when it came from another game.
    pub origin: Option<openply_core::GameOrigin>,
    pub favourite: bool,
    /// Depth of the best stored analysis; `None` when the game has none.
    pub analysis_depth: Option<u16>,
    /// Plies played (moves, not move pairs).
    pub ply_count: u16,
    /// User's review progress state, distinct from engine analysis coverage.
    pub review_status: ReviewStatus,
    pub review_examined_count: u32,
    pub review_total_count: u32,
}

impl GameListItem {
    /// `analysed` and `analysis_depth` both come from the analysis left join the list query already
    /// makes, so listing a page costs one query instead of one per row.
    pub fn from_summary(summary: &GameSummary) -> GameListItem {
        let opening = summary
            .opening
            .as_ref()
            .map(|opening| opening.name.clone())
            .unwrap_or_else(|| "Game".to_string());
        let subtitle = match &summary.origin {
            Some(origin) if origin.ply > 0 => format!(
                "Ply {} from {} \u{b7} {}",
                origin.ply,
                origin.label,
                summary.result.as_pgn()
            ),
            Some(origin) => format!(
                "Start position of {} \u{b7} {}",
                origin.label,
                summary.result.as_pgn()
            ),
            None => format!("{opening} \u{b7} {}", summary.result.as_pgn()),
        };
        GameListItem {
            id: summary.id.as_str().to_string(),
            title: format!("{} vs {}", summary.white.name, summary.black.name),
            subtitle,
            platform: summary.platform,
            result: summary.result.as_pgn().to_string(),
            speed: speed_wire(summary.speed),
            started_at: summary.started_at,
            accuracy: summary.accuracy,
            analysed: summary.analysis_depth.is_some(),
            white: summary.white.clone(),
            black: summary.black.clone(),
            user_color: summary.user_color,
            owner_side: summary.owner_side,
            time_control_raw: summary.time_control_raw.clone(),
            opening: summary.opening.clone(),
            origin: summary.origin.clone(),
            favourite: summary.favourite,
            analysis_depth: summary.analysis_depth,
            ply_count: summary.ply_count,
            review_status: summary.review_status,
            review_examined_count: summary.review_examined_count,
            review_total_count: summary.review_total_count,
        }
    }
}

/// The text serde writes for a speed (`blitz`, `ultrabullet`, ...), which is what `Speed` in the UI
/// is unioned over.
fn speed_wire(speed: Option<Speed>) -> Option<String> {
    let value = serde_json::to_value(speed?).ok()?;
    value.as_str().map(str::to_string)
}

/// The `sync-progress` event payload: how much of an account sync has landed so far. One event per
/// stored batch, plus a final one with the totals (which is how a sync that found nothing reports).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncProgress {
    pub platform: String,
    pub username: String,
    /// Games the platform returned so far.
    pub fetched: usize,
    pub inserted: usize,
}

#[derive(Debug, Serialize)]
pub struct EditablePgn {
    pgn: String,
    original_pgn: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PgnEditOutcome {
    /// The game has no current analysis until it is analysed again.
    analysis_invalidated: bool,
    original_pgn: Option<String>,
    /// Only clocks, ratings or the time control changed, so the stored engine evaluations still
    /// held and the game was regraded on the spot: the review is current, no engine run needed.
    analysis_regraded: bool,
    /// Plies at the start of the game whose positions the edit left unchanged. When the analysis
    /// was invalidated, their evaluations are kept and the next run searches only the rest.
    preserved_plies: u16,
}

/// What `validate_position` answers: every reason a setup is not a legal standard-chess position.
/// `errors` is empty when `valid` is true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionValidation {
    pub valid: bool,
    pub errors: Vec<String>,
}

/// What `import_pgn` did, per game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportOutcome {
    /// Games the parser returned (parsed or not).
    pub parsed: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    /// The game in the archive the last one was stored as, or was recognised as.
    pub game_id: Option<String>,
    /// Retry an interrupted stream or failed write, even if the error list was truncated.
    #[serde(skip)]
    pub(crate) incomplete: bool,
    /// One line per game that could not be parsed or stored.
    pub errors: Vec<String>,
}

/// What `sync_account` did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncOutcome {
    pub platform: String,
    pub username: String,
    pub fetched: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    /// Newest `started_at` stored during this sync.
    pub synced_until: Option<i64>,
}

/// Archive setting with each linked account's automatic-sync interval in minutes, keyed by
/// [`auto_sync_key`]. An account without an entry is only synced when asked.
pub const KEY_AUTO_SYNC: &str = "accounts.auto_sync";
/// The grading rules version whose update notice the user has already seen.
pub const KEY_GRADING_NOTICE_SEEN: &str = "grading.notice_seen_version";

/// The archive measured against the current grading rules (see [`Backend::grading_status`]).
#[derive(Debug, Clone, Serialize)]
pub struct GradingStatus {
    pub current_version: String,
    pub stale_count: usize,
    /// Stale games whose own engine profile has stored evals and can be regraded locally.
    pub regradable_count: usize,
    pub oldest_version: Option<String>,
    pub notes: Vec<openply_analysis::GradingReleaseNote>,
    pub notice_seen: bool,
}

/// What one batch of [`Backend::regrade_stale_games`] did. `class_deltas` maps a move class to the
/// net change in plies carrying it (e.g. `brilliant: +12`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct RegradeReport {
    pub updated: usize,
    /// Current stale games without evals for their own profile (an archive total, not a batch delta).
    pub skipped: usize,
    pub failed: usize,
    /// `(game_id, profile_id)` rows that failed this batch; callers exclude these keys on the next
    /// call so a bad row is never retried within the same update run.
    pub failed_keys: Vec<(String, String)>,
    pub changed_plies: usize,
    pub class_deltas: BTreeMap<String, i64>,
    /// Stale games still regradable after this batch.
    pub remaining: usize,
}

fn class_key(class: openply_core::MoveClass) -> String {
    serde_json::to_value(class)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{class:?}").to_lowercase())
}
/// Shortest automatic-sync interval accepted, so a typo cannot hammer the platforms' APIs.
pub const AUTO_SYNC_MIN_MINUTES: u32 = 5;
/// Longest automatic-sync interval accepted (a week).
pub const AUTO_SYNC_MAX_MINUTES: u32 = 7 * 24 * 60;

/// A linked account as `list_accounts` sends it: the stored account plus its auto-sync interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountView {
    #[serde(flatten)]
    pub account: LinkedAccount,
    /// Minutes between automatic syncs (the app also syncs the account when it starts), or
    /// `None` when the account is only synced on request.
    pub auto_sync_minutes: Option<u32>,
}

/// `chesscom:alice`: the auto-sync map key, case-insensitive like the account lookups.
fn auto_sync_key(platform: Platform, username: &str) -> String {
    format!("{platform:?}:{}", username.trim()).to_lowercase()
}

/// Engine status plus what the queue is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineReport {
    #[serde(flatten)]
    pub engine: EngineStatus,
    pub configured_unavailable: bool,
    pub queued: usize,
    pub active: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineComparisonSide {
    pub path: String,
    pub name: String,
    pub eval: PositionEval,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineComparison {
    pub fen: String,
    pub depth: u16,
    pub a: EngineComparisonSide,
    pub b: EngineComparisonSide,
}

/// Run one short-lived comparison engine. On timeout, dropping the future drops `Engine`, whose
/// `Drop` implementation kills the child. On every completed search, shut the child down explicitly.
async fn run_engine_once(
    path: PathBuf,
    fen: String,
    depth: u16,
    threads: u16,
    hash_mb: u32,
) -> Result<EngineComparisonSide, AppError> {
    let attempt = async {
        let mut engine = Engine::start(EngineConfig {
            path: path.clone(),
            threads,
            hash_mb,
            options: Vec::new(),
        })
        .await
        .map_err(|error| AppError::Engine(format!("{}: {}", path.display(), error)))?;
        let reported_name = engine.identity().name.trim();
        let name = if reported_name.is_empty() {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown engine".to_string())
        } else {
            reported_name.to_string()
        };
        let eval = engine.analyse(&fen, SearchLimit::Depth(depth), 3).await;
        Ok::<_, AppError>((engine, name, eval))
    };

    match tokio::time::timeout(Duration::from_secs(60), attempt).await {
        Err(_) => Err(AppError::Engine(format!("{}: timed out", path.display()))),
        Ok(Err(error)) => Err(error),
        Ok(Ok((engine, name, eval))) => {
            let _ = engine.shutdown().await;
            let eval =
                eval.map_err(|error| AppError::Engine(format!("{}: {}", path.display(), error)))?;
            Ok(EngineComparisonSide {
                path: path.to_string_lossy().into_owned(),
                name,
                eval,
            })
        }
    }
}

/// What `request_analysis_batch` did: where each of the games went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BatchReport {
    pub queued: usize,
    pub already_queued: usize,
    pub already_running: usize,
    /// Ids that are not in the archive (never queued).
    pub missing: Vec<String>,
}

/// The Ply Link registrations on disk, after an install, an uninstall or a status read.
///
/// The four top-level fields describe the Firefox registration, as they always have; `browsers`
/// lists every supported browser (Firefox first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkHostReport {
    pub installed: bool,
    pub host: String,
    pub manifest_path: String,
    pub registry_key: Option<String>,
    pub browsers: Vec<LinkBrowserStatus>,
    /// The Chromium id of OpenPly's own extension.
    pub pinned_chromium_extension_id: Option<String>,
}

/// One browser's Ply Link registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkBrowserStatus {
    /// `firefox`, `chrome`, `edge`, `brave` or `chromium`.
    pub browser: String,
    pub label: String,
    /// The manifest dialect: `firefox` or `chromium`.
    pub format: String,
    /// The browser has a profile for this user.
    pub detected: bool,
    pub installed: bool,
    pub manifest_path: String,
    pub registry_key: Option<String>,
    /// The optional second client a Chromium manifest allows, else OpenPly's own extension.
    pub extension_id: Option<String>,
    /// Why a manifest that exists is not usable, as a stable code (`openply_link::manifest::Problem`).
    pub problem: Option<String>,
}

/// What the Ply Link connection check found for one browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkCheckReport {
    pub browser: String,
    pub ok: bool,
    /// See `openply_link::check::CheckResult::code`.
    pub code: String,
    /// The operating system's own message, when there is one.
    pub detail: Option<String>,
}

impl From<BrowserStatus> for LinkBrowserStatus {
    fn from(status: BrowserStatus) -> LinkBrowserStatus {
        LinkBrowserStatus {
            browser: status.browser.id().to_string(),
            label: status.browser.label().to_string(),
            format: status.browser.format().id().to_string(),
            detected: status.detected,
            installed: status.installed,
            manifest_path: status.manifest_path.to_string_lossy().to_string(),
            registry_key: status.registry_key,
            extension_id: status.extension_id,
            problem: status.problem.map(|problem| problem.code().to_string()),
        }
    }
}

/// What one batch of stored games did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreCounts {
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    pub failed: usize,
}

impl StoreCounts {
    pub fn total(&self) -> usize {
        self.inserted + self.updated + self.duplicates + self.failed
    }
}

/// Settings cache: the effective values plus the archive they are stored in. API keys and tokens
/// go through the [`SecretVault`](crate::secrets::SecretVault) (the system keychain when there is
/// one) instead of the archive.
pub struct SettingsCache {
    archive: Arc<Mutex<Archive>>,
    vault: crate::secrets::SecretVault,
    inner: RwLock<Settings>,
    saving: Mutex<()>,
}

/// Held from reading the current settings to saving the changed ones, so that two saves at once
/// cannot overwrite each other. See [`SettingsCache::begin_save`].
pub struct SettingsSave<'a>(#[allow(dead_code)] MutexGuard<'a, ()>);

impl SettingsCache {
    pub fn load(archive: Arc<Mutex<Archive>>) -> SettingsCache {
        SettingsCache::load_with(archive, crate::secrets::SecretVault::for_app())
    }

    pub fn load_with(
        archive: Arc<Mutex<Archive>>,
        vault: crate::secrets::SecretVault,
    ) -> SettingsCache {
        let settings = {
            let archive = lock(&archive);
            let mut settings = Settings::load(&archive);
            vault.hydrate(&archive, &mut settings);
            settings
        };
        crate::diagnostics::protect_secrets(&settings);
        SettingsCache {
            archive,
            vault,
            inner: RwLock::new(settings),
            saving: Mutex::new(()),
        }
    }

    /// Start a save: read the settings to change only after this.
    pub fn begin_save(&self) -> SettingsSave<'_> {
        SettingsSave(lock(&self.saving))
    }

    pub fn get(&self) -> Settings {
        self.inner
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Persist and cache. Returns the effective settings read back from the archive, with the
    /// secrets the keychain holds.
    pub fn apply(
        &self,
        _save: &SettingsSave<'_>,
        settings: Settings,
    ) -> Result<Settings, AppError> {
        crate::diagnostics::protect_secrets(&settings);
        let previous = self.get();
        let for_archive = self.vault.persist(&previous, &settings)?;
        let stored = {
            let archive = lock(&self.archive);
            for_archive.save(&archive)?;
            Settings::load(&archive)
        };
        let mut stored = self.vault.restore(stored, &settings);
        stored.coach_ai_key_mismatch =
            previous.coach_ai_key_mismatch && stored.coach_ai_api_key.is_none();
        *self
            .inner
            .write()
            .unwrap_or_else(|error| error.into_inner()) = stored.clone();
        Ok(stored)
    }
}

impl SettingsSource for SettingsCache {
    fn settings(&self) -> Settings {
        self.get()
    }
}

/// Result of grading one branch move through the mainline grading pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchGrade {
    pub analysis: openply_core::PlyAnalysis,
    pub note: Option<CoachNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<Opening>,
    #[serde(default)]
    pub is_last_book: bool,
}

/// Zero-wait partial review hydration returned by `get_review_seed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReviewSeed {
    pub openings: Vec<Option<Opening>>,
    pub positions: BTreeMap<usize, PositionEval>,
    pub grades: BTreeMap<u16, BranchGrade>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<usize, EvalBackend>,
    pub live_count: usize,
    pub total_positions: usize,
}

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
    archive: Arc<Mutex<Archive>>,
    pub(crate) puzzles: PuzzleStore,
    pub(crate) database_path: PathBuf,
    pub(crate) puzzle_download: Arc<DownloadControl>,
    explorer: crate::openings::OpeningExplorerClient,
    wikibooks: crate::wikibooks::WikibooksClient,
    pub(crate) translation: crate::opening_translation::TranslationJob,
    pub(crate) library_export: crate::library_export::ExportJobs,
    settings: Arc<SettingsCache>,
    engine: Arc<EngineState>,
    queue: Arc<AnalysisQueue>,
    events: Arc<dyn EventSink>,
    publisher: Arc<crate::link_queue::QueuePublisher>,
    position: Option<Arc<dyn PositionAnalyser>>,
    /// Whether the future [`Backend::worker`] handed out still exists.
    worker_running: tokio::sync::watch::Sender<bool>,
    runner: Mutex<Option<Box<dyn Runner>>>,
    jobs: Mutex<Option<Jobs>>,
    threads: u16,
    hash_mb: u32,
    /// Facts and reports derived from this archive, reused across insights requests while the
    /// games they came from are unchanged.
    pub(crate) insights_cache: openply_insights::FileInsights,
    /// Sidecar position index built in resumable background steps for fast position search.
    pub(crate) position_index: Arc<crate::position_indexer::PositionIndexer>,
    /// One engine comparison at a time: each one starts two engine processes with their own hash.
    compare_gate: tokio::sync::Semaphore,
    install_gate: tokio::sync::Mutex<()>,
    /// Only the visible board owns an unbounded search.
    live_search: tokio::sync::watch::Sender<Option<Arc<u32>>>,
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
            events,
            publisher,
            position: None,
            worker_running: tokio::sync::watch::Sender::new(false),
            runner: Mutex::new(Some(runner)),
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
            runner,
            events: self.events.clone(),
            settings: self.settings.clone(),
            state: self.queue.state(),
            engine: self.engine.clone(),
        }
        .run(jobs);
        self.worker_running.send_replace(true);
        let running = WorkerRunning(self.worker_running.clone());
        Some(Box::pin(async move {
            let _running = running;
            worker.await;
        }))
    }

    /// Stop everything that works on the archive, in order, when the app closes: the queue and
    /// the live search, then the engines, then the queue's own notes for the next start. Finished
    /// passes are stored on the way. The caller limits how long this may take; the archive is
    /// sound at any moment, and an analysis cut short is taken up again at the next start.
    pub async fn shutdown(&self) {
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

    // ---- games -------------------------------------------------------------------------------

    pub fn list_games(&self, query: Option<GameQuery>) -> Result<Vec<GameListItem>, AppError> {
        let query = query.unwrap_or_default();
        let archive = lock(&self.archive);
        let summaries = archive.list_games(&query)?;
        Ok(summaries.iter().map(GameListItem::from_summary).collect())
    }

    fn refuse_local_only(&self, game_id: Option<&str>, fen: &str) -> Result<(), AppError> {
        refuse_local_only(&lock(&self.archive), game_id, fen)
    }

    /// Record screenshot-derived positions the webview is about to hand to Practice or a
    /// repertoire.
    pub fn mark_local_only_positions(&self, fens: &[String]) -> Result<(), AppError> {
        Ok(lock(&self.archive).mark_local_only_positions(fens)?)
    }

    pub fn game_is_local_only(&self, id: &str) -> Result<bool, AppError> {
        Ok(lock(&self.archive).is_local_only_game(id)?)
    }

    pub fn position_is_local_only(
        &self,
        game_id: Option<&str>,
        fen: &str,
    ) -> Result<bool, AppError> {
        Ok(lock(&self.archive).position_is_local_only(game_id, fen)?)
    }

    pub fn count_games(&self, query: GameQuery) -> Result<u64, AppError> {
        Ok(lock(&self.archive).count_games(&query)?)
    }

    pub async fn review_cloud_eval(
        &self,
        id: &str,
        ply: usize,
    ) -> Result<Option<PositionEval>, AppError> {
        if !self.settings.get().cloud_evals_enabled() {
            return Ok(None);
        }
        let game = self.game(id)?;
        let positions = openply_engine::analyze::game_positions(&game)?;
        let fen = positions
            .get(ply)
            .ok_or_else(|| AppError::Invalid("invalid review ply".into()))?;
        self.refuse_local_only(Some(id), fen)?;
        Ok(crate::cloud::review_position(&self.archive, fen).await)
    }

    /// Lichess cloud evaluation of any position (the analysis board). `None` when cloud evaluations
    /// are off or the cloud has no entry for the position.
    pub async fn cloud_eval_fen(
        &self,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<PositionEval>, AppError> {
        if !self.settings.get().cloud_evals_enabled() {
            return Ok(None);
        }
        let parsed = shakmaty::fen::Fen::from_ascii(fen.trim().as_bytes())
            .map_err(|error| AppError::Invalid(format!("invalid FEN: {error}")))?;
        parsed
            .into_position::<shakmaty::Chess>(shakmaty::CastlingMode::Standard)
            .map_err(|error| AppError::Invalid(format!("invalid chess position: {error}")))?;
        self.refuse_local_only(game_id, fen)?;
        Ok(crate::cloud::review_position(&self.archive, fen.trim()).await)
    }

    pub fn get_game(&self, id: &str) -> Result<Game, AppError> {
        self.game(id)
    }

    pub fn get_editable_pgn(&self, id: &str) -> Result<EditablePgn, AppError> {
        let archive = lock(&self.archive);
        let game = archive
            .get_game(&GameId(id.into()))?
            .ok_or_else(|| AppError::GameNotFound(id.into()))?;
        let local = archive.is_local_only(&game)?;
        Ok(EditablePgn {
            pgn: with_provenance(local, openply_import::pgn::editable_pgn(&game)),
            original_pgn: archive
                .original_pgn(&game.id)?
                .filter(|pgn| !pgn.trim().is_empty())
                .map(|pgn| with_provenance(local, pgn)),
        })
    }

    pub fn save_game_pgn(
        &self,
        id: &str,
        expected_pgn: &str,
        pgn: &str,
    ) -> Result<PgnEditOutcome, AppError> {
        let archive = lock(&self.archive);
        let game = archive
            .get_game(&GameId(id.into()))?
            .ok_or_else(|| AppError::GameNotFound(id.into()))?;
        let local = archive.is_local_only(&game)?;
        let shown = |pgn: &str| with_provenance(local, pgn.to_string());
        if shown(&openply_import::pgn::editable_pgn(&game)) != shown(expected_pgn) {
            return Err(AppError::Invalid(
                "This game changed in the library. Reopen the PGN editor to load the latest version.".into(),
            ));
        }
        let original = archive.original_pgn(&game.id)?.map(|pgn| shown(&pgn));
        if pgn == expected_pgn {
            return Ok(PgnEditOutcome {
                analysis_invalidated: false,
                original_pgn: original.filter(|pgn| !pgn.trim().is_empty()),
                analysis_regraded: false,
                preserved_plies: 0,
            });
        }
        let edited = openply_import::pgn::edit_game_pgn(&game, pgn, crate::now_ms())?;
        // An input edit deletes the analysis rows, including the active profile.
        let profile = archive
            .get_analysis(&game.id, None)
            .ok()
            .flatten()
            .map(|analysis| analysis.profile.id);
        let edit = if game.analysis_inputs_match(&edited) {
            archive.save_game_pgn_with_outcome(&game, &edited)?
        } else {
            let state = self.queue.state();
            let mut state = lock(&state);
            let ids = std::iter::once(game.id.as_str())
                .chain(game.alternate_ids.iter().map(String::as_str));
            if ids
                .clone()
                .any(|id| state.target_of(id).is_some() || state.is_active(id))
            {
                return Err(AppError::Invalid(
                    "Wait for this game's analysis to finish or cancel it before saving these changes.".into(),
                ));
            }
            let edit = archive.save_game_pgn_with_outcome(&game, &edited)?;
            for id in ids {
                state.forget_status(id);
                state.clear_live_evals(id);
            }
            edit
        };
        // Same positions, new clocks or ratings: the stored evals still hold, so grade again now
        // (milliseconds, no engine) instead of sending the user back to the analysis queue.
        let saved = if edit.invalidated && edit.positions_unchanged {
            archive.get_game(&game.id).unwrap_or_else(|error| {
                tracing::warn!(game = %game.id, %error, "could not reload the edited game");
                None
            })
        } else {
            None
        };
        drop(archive);
        self.position_index.notify_changed([game.id.0.clone()]);
        let analysis_regraded = saved.is_some_and(|saved| {
            self.regrade_from_stored_evals(&saved, profile.as_deref())
                .is_some()
        });
        Ok(PgnEditOutcome {
            analysis_invalidated: edit.invalidated && !analysis_regraded,
            original_pgn: original
                .or_else(|| Some(shown(&game.pgn)))
                .filter(|pgn| !pgn.trim().is_empty()),
            analysis_regraded,
            preserved_plies: edit.preserved_plies,
        })
    }

    /// Flip the library star. Any id the game is known under is accepted; a game that is not in the
    /// archive is `GameNotFound` rather than a silent no-op, so the UI can revert the star honestly.
    pub fn set_favourite(&self, id: &str, favourite: bool) -> Result<(), AppError> {
        lock(&self.archive).set_favourite(&GameId(id.to_string()), favourite)?;
        Ok(())
    }

    /// Explicitly mark White, Black, Both, or Neither as the owner for one game (or `None` to
    /// clear the override and return to automatic account matching).
    pub fn set_game_owner_override(
        &self,
        id: &str,
        side: Option<OwnerSide>,
    ) -> Result<OwnerSide, AppError> {
        Ok(lock(&self.archive).set_game_owner_override(&GameId(id.to_string()), side)?)
    }

    /// Every saved review position (bookmarks, notes and named branches), newest first.
    pub fn review_bookmarks(&self) -> Result<Vec<ReviewBookmark>, AppError> {
        Ok(lock(&self.archive).review_bookmarks()?)
    }

    /// Replace the saved review positions with the UI's list, in one archive transaction.
    pub fn save_review_bookmarks(&self, items: &[ReviewBookmark]) -> Result<(), AppError> {
        lock(&self.archive).replace_review_bookmarks(items, crate::now_ms())?;
        Ok(())
    }

    /// Return persisted decision-journal entries (optionally filtered to one game), newest first.
    pub fn list_decision_journal(
        &self,
        game_id: Option<&str>,
    ) -> Result<Vec<DecisionEntry>, AppError> {
        Ok(lock(&self.archive).list_decision_entries(game_id)?)
    }

    /// Persist or update a decision-journal entry.
    pub fn save_decision_entry(&self, entry: &DecisionEntry) -> Result<(), AppError> {
        lock(&self.archive).save_decision_entry(entry, crate::now_ms())?;
        Ok(())
    }

    /// Delete a decision-journal entry by id.
    pub fn delete_decision_entry(&self, id: &str) -> Result<(), AppError> {
        lock(&self.archive).delete_decision_entry(id)?;
        Ok(())
    }

    /// Store one finished drill. `false` when its game has been deleted in the meantime.
    pub fn record_training_result(&self, result: &TrainingResult) -> Result<bool, AppError> {
        Ok(lock(&self.archive).record_training_result(result)?)
    }

    /// Carry over the totals the webview kept before results were stored. Only the first counts.
    pub fn import_training_baseline(
        &self,
        section: TrainingSection,
        baseline: &TrainingBaseline,
    ) -> Result<bool, AppError> {
        Ok(lock(&self.archive).import_training_baseline(section, baseline)?)
    }

    pub fn training_totals(&self, section: TrainingSection) -> Result<TrainingTotals, AppError> {
        Ok(lock(&self.archive).training_totals(section)?)
    }

    pub fn analysis_studies(&self) -> Result<Vec<AnalysisStudy>, AppError> {
        Ok(lock(&self.archive).analysis_studies()?)
    }

    pub fn save_analysis_study(&self, study: &AnalysisStudy) -> Result<(), AppError> {
        Ok(lock(&self.archive).save_analysis_study(study, crate::now_ms())?)
    }

    pub fn delete_analysis_study(&self, id: &str) -> Result<(), AppError> {
        Ok(lock(&self.archive).delete_analysis_study(id)?)
    }

    /// Return one game's persisted review session progress.
    pub fn review_progress(&self, game_id: &str) -> Result<Option<ReviewProgress>, AppError> {
        Ok(lock(&self.archive).get_review_progress(game_id)?)
    }

    /// Return all persisted review sessions, newest first.
    pub fn list_review_progress(&self) -> Result<Vec<ReviewProgress>, AppError> {
        Ok(lock(&self.archive).list_review_progress()?)
    }

    /// Persist or update one game's review session progress.
    pub fn save_review_progress(&self, progress: &ReviewProgress) -> Result<(), AppError> {
        lock(&self.archive).save_review_progress(progress, crate::now_ms())?;
        Ok(())
    }

    /// Reset one game's review session progress back to unreviewed.
    pub fn reset_review_progress(&self, game_id: &str) -> Result<(), AppError> {
        lock(&self.archive).delete_review_progress(game_id)?;
        Ok(())
    }

    /// The insights report for the archive owner's games under `filter`.
    pub fn get_insights(
        &self,
        filter: Option<openply_insights::InsightsFilter>,
    ) -> Result<openply_insights::InsightsReport, AppError> {
        self.insights_with_progress(filter, |_, _| {})
    }

    pub fn get_analysis(&self, id: &str) -> Result<GameAnalysis, AppError> {
        self.analysis(id)
    }

    pub fn archive_opening_explorer(
        &self,
        fen: &str,
    ) -> Result<crate::openings::ArchiveExplorer, AppError> {
        let mut result = crate::openings::archive_opening_explorer(&lock(&self.archive), fen)?;
        result.cached_lichess = self.explorer.cached_lichess(&result.fen);
        Ok(result)
    }

    pub fn lookup_openings(&self, fens: &[String]) -> Vec<Option<Opening>> {
        crate::openings::lookup_openings(fens)
    }

    #[cfg(test)]
    pub(crate) fn with_wikibooks(mut self, client: crate::wikibooks::WikibooksClient) -> Self {
        self.wikibooks = client;
        self
    }

    /// Opt-in English opening note from Wikibooks ("Chess Opening Theory"). Returns `None` when
    /// disabled, for custom FEN / non-book lines, or on network errors; refuses screenshot /
    /// local-only positions so they never leave the computer.
    pub async fn wikibooks_opening_description(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<crate::wikibooks::WikibooksExcerpt>, AppError> {
        if !self.wikibooks_allowed(moves, fen, game_id)? {
            return Ok(None);
        }
        Ok(self.wikibooks.lookup(&self.archive, moves).await)
    }

    /// Whether Wikibooks descriptions are on and `moves` are a known opening that may leave this
    /// computer.
    fn wikibooks_allowed(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<bool, AppError> {
        if !self.settings.get().opening_wikibooks_enabled()
            || moves.is_empty()
            || moves.len() > crate::wikibooks::MAX_MOVES
        {
            return Ok(false);
        }
        self.refuse_local_only(game_id, fen)?;
        let Some(final_fen) = crate::wikibooks::verify_standard_book_line(moves) else {
            return Ok(false);
        };
        self.refuse_local_only(game_id, &final_fen)?;
        Ok(true)
    }

    /// The excerpt already fetched for this opening, under the same conditions. No request.
    pub(crate) fn cached_wikibooks_excerpt(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<crate::wikibooks::WikibooksExcerpt>, AppError> {
        if !self.wikibooks_allowed(moves, fen, game_id)? {
            return Ok(None);
        }
        Ok(crate::wikibooks::cached_excerpt(&self.archive, moves))
    }

    #[cfg(test)]
    pub(crate) fn store_wikibooks_excerpt(&self, moves: &[String], text: &str) {
        crate::wikibooks::store_excerpt(&self.archive, moves, text);
    }

    pub(crate) fn cached_json(&self, key: &str) -> Option<serde_json::Value> {
        lock(&self.archive).get_cached_position(key).ok().flatten()
    }

    pub(crate) fn cache_json(&self, key: &str, value: &serde_json::Value) {
        if let Err(error) = lock(&self.archive).put_cached_position(key, value) {
            tracing::debug!(%error, "could not cache an answer");
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn review_threat(
        &self,
        game_id: Option<&str>,
        ply: Option<usize>,
        fen_before: &str,
        fen_after: &str,
        played_uci: Option<&str>,
        depth: Option<u16>,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::ThreatReport, AppError> {
        crate::review_tools::compute_threat_report(
            self, game_id, ply, fen_before, fen_after, played_uci, depth, language,
        )
        .await
    }

    /// "Why not <move>?": the local engine's verdict on any legal candidate, with its refutation.
    #[allow(clippy::too_many_arguments)]
    pub async fn explain_candidate_move(
        &self,
        fen: &str,
        played_uci: Option<&str>,
        candidate_uci: &str,
        depth: Option<u16>,
        game_id: Option<&str>,
        ply: Option<usize>,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::CandidateExplanation, AppError> {
        crate::review_tools::explain_candidate_move(
            self,
            fen,
            played_uci,
            candidate_uci,
            depth,
            game_id,
            ply,
            language,
        )
        .await
    }

    /// One grounded "Ask Coach" answer (opt-in; refused while Coach AI is off).
    pub async fn coach_ai_chat(
        self: &Arc<Self>,
        request: crate::coach_ai::CoachChatRequest,
        report: impl FnMut(crate::coach_ai::CoachProgress) + Send,
    ) -> Result<crate::coach_ai::CoachChatReply, AppError> {
        crate::coach_ai::chat(self, request, report).await
    }

    /// The models a Coach AI server offers, for Settings to pin.
    pub async fn coach_ai_list_models(
        &self,
        request: crate::coach_ai::ListModelsRequest,
    ) -> Result<crate::coach_ai::ModelList, AppError> {
        crate::coach_ai::list_models(&self.get_settings(), request).await
    }

    /// Whether a Coach AI server answers, for Settings. Sends no chess data.
    pub async fn coach_ai_test_connection(
        &self,
        request: crate::coach_ai::TestConnectionRequest,
    ) -> Result<crate::coach_ai::ConnectionTest, AppError> {
        crate::coach_ai::test_connection(&self.get_settings(), request).await
    }

    pub fn review_find_position(
        &self,
        fen: &str,
        current_game_id: Option<&str>,
        limit: Option<usize>,
    ) -> Result<crate::review_tools::PositionLookupResult, AppError> {
        crate::review_tools::find_position_with_index(
            &self.archive,
            &self.position_index,
            fen,
            current_game_id,
            limit,
        )
    }

    pub fn export_annotated_pgn(
        &self,
        options: &crate::review_tools::ExportPgnOptions,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::AnnotatedPgnExport, AppError> {
        let game = self.game(&options.game_id)?;
        let analysis = match self.analysis(&options.game_id) {
            Ok(analysis) => Some(analysis),
            Err(AppError::NotAnalysed(_)) => None,
            Err(error) => return Err(error),
        };
        let voice = self.settings.get().coach_voice_in(language);
        let coach = analysis
            .as_ref()
            .map(|analysis| coach_notes_with_voice(&game, analysis, voice));
        let mut exported = crate::review_tools::render_annotated_pgn(
            &game,
            analysis.as_ref(),
            coach.as_deref(),
            options,
        );
        if lock(&self.archive).is_local_only(&game)? {
            exported.pgn = mark_pgn_local_only(&exported.pgn);
        }
        Ok(exported)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn export_library_pgn(
        &self,
        id: u64,
        ids: &[String],
        options: &crate::library_export::LibraryPgnExportOptions,
        path: &std::path::Path,
        language: CoachLanguage,
        progress: impl FnMut(usize, usize),
    ) -> Result<crate::library_export::LibraryPgnExportResult, AppError> {
        crate::library_export::export_library_pgn(self, id, ids, options, path, language, progress)
    }

    pub fn cancel_library_pgn_export(&self, id: u64) {
        self.library_export.cancel(id);
    }

    pub async fn opening_explorer(
        &self,
        database: crate::openings::ExplorerDatabase,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<crate::openings::RemoteExplorer, AppError> {
        self.refuse_local_only(game_id, fen)?;
        let token = self.settings.get().lichess_explorer_token;
        self.explorer.lookup(database, fen, token.as_deref()).await
    }

    /// Grade one branch move through the exact mainline pipeline (sacrifice detection, missed
    /// brilliants, coach text). Branch play is not a special case: a brilliant in the review must
    /// also be brilliant when the user tries it. The one-move game is only a grading input; it is
    /// never written to the archive.
    #[allow(clippy::too_many_arguments)]
    pub fn grade_branch_move(
        &self,
        game_id: &str,
        fen_before: String,
        uci: String,
        san: String,
        before: PositionEval,
        after: PositionEval,
        ply: Option<usize>,
        language: CoachLanguage,
    ) -> Result<BranchGrade, AppError> {
        let real_game = self.game(game_id)?;
        let fens = openply_engine::analyze::game_positions(&real_game).ok();
        let matched_ply = ply.filter(|&p| {
            p >= 1
                && p <= real_game.moves.len()
                && real_game.moves[p - 1].uci == uci
                && fens
                    .as_ref()
                    .and_then(|list| list.get(p - 1))
                    .is_some_and(|expected| epd4(expected) == epd4(&fen_before))
        });

        let (clock_ms, think_ms, opening, is_last_book) = if let Some(p) = matched_ply {
            let record = &real_game.moves[p - 1];
            let clocks: Vec<Option<u64>> = real_game.moves.iter().map(|m| m.clock_ms).collect();
            let derived_think = openply_core::timecontrol::think_times(
                &clocks,
                real_game.side_to_move_at_start(),
                &real_game.time_control,
            );
            let think_ms = record
                .think_ms
                .or_else(|| derived_think.get(p - 1).copied().flatten());
            let clock_ms = record.clock_ms;
            let book = openply_analysis::book::OpeningBook::bundled();
            let in_book = fens.as_ref().is_some_and(|list| {
                list.get(p - 1).is_some_and(|b| book.grades_as_book(b))
                    && list.get(p).is_some_and(|a| book.grades_as_book(a))
            });
            let is_last_book = in_book
                && fens.as_ref().is_some_and(|list| {
                    p == real_game.moves.len()
                        || list
                            .get(p + 1)
                            .is_none_or(|next| !book.grades_as_book(next))
                });
            let opening = crate::bundle::opening_history(&real_game)
                .into_iter()
                .take(p + 1)
                .rev()
                .flatten()
                .next();
            (clock_ms, think_ms, opening, is_last_book)
        } else {
            (None, None, None, false)
        };

        let ply_number = matched_ply
            .map(|p| u16::try_from(p).unwrap_or(u16::MAX))
            .unwrap_or(1);

        let mut eval_game = real_game;
        eval_game.initial_fen = fen_before;
        eval_game.moves = vec![MoveRecord {
            ply: ply_number,
            san,
            uci,
            fen_after: after.fen.clone(),
            clock_ms,
            think_ms,
        }];
        eval_game.result = GameResult::Unknown;
        eval_game.termination = None;
        let evals = GameEvals {
            game_id: eval_game.id.clone(),
            profile: openply_core::EngineProfile {
                id: "branch".to_string(),
                version: "local".to_string(),
                weights_hash: String::new(),
                backend: openply_core::Backend::Desktop,
                threads: 2,
                hash_mb: 512,
                skill_limit: None,
                ep_curve_version: "1".to_string(),
                protocol_version: 2,
            },
            positions: vec![before, after],
        };
        let settings = self.settings.get();
        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        let mut analysis = grade_game(
            &eval_game,
            &evals,
            &grade_context(&eval_game),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| AppError::Archive(format!("could not grade the branch move: {error}")))?;
        if let Some(first_ply) = analysis.plies.first_mut() {
            first_ply.ply = ply_number;
        }
        let ply_analysis = analysis
            .plies
            .first()
            .cloned()
            .ok_or_else(|| AppError::Archive("branch grading returned no ply".to_string()))?;
        let note = coach_notes_with_evals(
            &eval_game,
            &analysis,
            Some(&evals),
            settings.coach_voice_in(language),
        )
        .into_iter()
        .next();
        let is_last_book = is_last_book && ply_analysis.class == openply_core::MoveClass::Book;
        Ok(BranchGrade {
            analysis: ply_analysis,
            note,
            opening,
            is_last_book,
        })
    }

    /// The whole review in one round trip. Falls back to the analysis' own best line when the raw
    /// evals are no longer stored.
    pub fn get_bundle(&self, id: &str) -> Result<ReviewBundle, AppError> {
        self.get_bundle_with_owner(id, None)
    }

    /// Build a review bundle with an optional session-only owner override (does not modify the
    /// archive).
    pub fn get_bundle_with_owner(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
    ) -> Result<ReviewBundle, AppError> {
        self.get_bundle_in(id, owner_override, CoachLanguage::En)
    }

    /// The same bundle with the coach speaking `language`.
    pub fn get_bundle_in(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
        language: CoachLanguage,
    ) -> Result<ReviewBundle, AppError> {
        let mut game = self.game(id)?;
        if let Some(side) = owner_override {
            game.user_color = match side {
                OwnerSide::White => Some(Color::White),
                OwnerSide::Black => Some(Color::Black),
                OwnerSide::Both | OwnerSide::Neither => None,
            };
        }
        let analysis = self.analysis(id)?;
        let evals = {
            let archive = lock(&self.archive);
            archive.get_evals(&game.id, None)?
        };
        let voice = self.settings.get().coach_voice_in(language);
        build_bundle_with_voice(&game, &analysis, evals.as_ref(), voice)
    }

    /// Instant, zero-wait partial review seed (<15ms, 0 HTTP calls, no cold engine probe).
    ///
    /// Merges live Pass-0 worker evals, stored evals, retained/server evals, local L1+L2 cache
    /// hits, and cache-only SQLite cloud entries, then grades every available `(i, i + 1)` pair
    /// without writing incomplete `GameAnalysis` rows to SQLite.
    pub fn get_review_seed(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
    ) -> Result<ReviewSeed, AppError> {
        self.get_review_seed_in(id, owner_override, CoachLanguage::En)
    }

    /// [`Self::get_review_seed`] with the coach speaking `language`.
    pub fn get_review_seed_in(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
        language: CoachLanguage,
    ) -> Result<ReviewSeed, AppError> {
        let mut game = self.game(id)?;
        if let Some(side) = owner_override {
            game.user_color = match side {
                OwnerSide::White => Some(Color::White),
                OwnerSide::Black => Some(Color::Black),
                OwnerSide::Both | OwnerSide::Neither => None,
            };
        }
        let fens = openply_engine::analyze::game_positions(&game)?;
        let total_positions = fens.len();
        let settings = self.settings.get();

        let (stored_evals, retained_evals, local_only) = {
            let archive = lock(&self.archive);
            let stored = archive.get_evals(&game.id, None)?;
            let retained = archive.get_retained_evals(&game.id)?;
            let local_only = !matches!(archive.is_local_only(&game), Ok(false));
            (stored, retained, local_only)
        };

        let mut merged: Vec<Option<PositionEval>> = vec![None; total_positions];
        let mut slot_sources: Vec<Option<EvalBackend>> = vec![None; total_positions];

        // 1) Live in-memory Worker `live_evals` (only if game fingerprint matches).
        if let Some(live) = self.queue.live_evals_for(&game)
            && live.len() == total_positions
        {
            for ((slot, src_slot), eval) in merged.iter_mut().zip(&mut slot_sources).zip(live) {
                if let Some(eval) = eval.filter(|e| !e.lines.is_empty())
                    && eval_allowed(eval.source, None, &settings, local_only)
                {
                    *src_slot = Some(effective_eval_source(eval.source, None));
                    *slot = Some(eval);
                }
            }
        }

        // 2) Stored archive.get_evals.
        if let Some(stored) = stored_evals.as_ref()
            && !stored.positions.is_empty()
        {
            let profile_backend =
                is_cloud_source(Some(stored.profile.backend)).then_some(stored.profile.backend);
            fill_seed_slots(
                &mut merged,
                &mut slot_sources,
                &fens,
                &stored.positions,
                true,
                &settings,
                local_only,
                profile_backend,
            );
        }

        // 3) archive.get_retained_evals + openply_import::server_evals.
        if !retained_evals.is_empty() {
            fill_seed_slots(
                &mut merged,
                &mut slot_sources,
                &fens,
                &retained_evals,
                false,
                &settings,
                local_only,
                None,
            );
        }
        if !local_only && settings.cloud_import_evals_enabled() {
            let server = openply_import::server_evals::server_evals(
                &game,
                openply_import::server_evals::SERVER_ANALYSIS_DEPTH,
            );
            if !server.is_empty() {
                fill_seed_slots(
                    &mut merged,
                    &mut slot_sources,
                    &fens,
                    &server,
                    false,
                    &settings,
                    false,
                    Some(EvalBackend::Cloud),
                );
            }
        }

        // 4) Arc<LocalEvalCache> L1 + L2 (cached profile key only, no cold engine probe).
        if merged.iter().any(Option::is_none) {
            let chosen = self.engine.chosen();
            let profile_key = self
                .queue
                .local_cache()
                .cached_profile_key(chosen.as_deref())
                .or_else(|| self.engine.cached_profile_key());
            if let Some(profile_key) = profile_key {
                let cached =
                    self.queue
                        .local_cache()
                        .lookup(&self.archive, &profile_key, &fens, 1, 1);
                if !cached.is_empty() {
                    fill_seed_slots(
                        &mut merged,
                        &mut slot_sources,
                        &fens,
                        &cached,
                        false,
                        &settings,
                        local_only,
                        None,
                    );
                }
            }
        }

        // 5) Cache-only cloud lookup (position_cache "" + "chessdb.cn:", 0 HTTP calls).
        if !local_only
            && merged.iter().any(Option::is_none)
            && (settings.cloud_evals_enabled() || settings.cdb_evals_enabled())
        {
            let cloud = crate::cloud::cached_for_positions_with_sources(
                &self.archive,
                &game,
                &fens,
                &settings,
            );
            if !cloud.is_empty() {
                fill_seed_cloud_slots(&mut merged, &mut slot_sources, &fens, &cloud);
            }
        }

        let mut positions: BTreeMap<usize, PositionEval> = BTreeMap::new();
        let mut sources: BTreeMap<usize, EvalBackend> = BTreeMap::new();
        for (idx, (slot, src)) in merged.iter().zip(slot_sources).enumerate() {
            if let Some(eval) = slot.as_ref().filter(|eval| !eval.lines.is_empty()) {
                positions.insert(idx, eval.clone());
                sources.insert(idx, src.unwrap_or(EvalBackend::Desktop));
            }
        }
        let live_count = positions.len();

        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        let partial = grade_available_plies(
            &game,
            &merged,
            &grade_context(&game),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| AppError::Archive(format!("could not grade review seed: {error}")))?;

        let openings = if game.moves.iter().all(|mv| !mv.fen_after.trim().is_empty()) {
            crate::bundle::opening_history(&game)
        } else {
            partial.openings.clone()
        };

        let grades = build_seed_grades(
            &game,
            &fens,
            &merged,
            &partial.plies,
            &openings,
            settings.coach_voice_in(language),
        );

        Ok(ReviewSeed {
            openings,
            positions,
            grades,
            sources,
            live_count,
            total_positions,
        })
    }

    // ---- settings ----------------------------------------------------------------------------

    pub fn get_settings(&self) -> Settings {
        self.settings.get()
    }

    /// Save settings. Turning `link.sealed_live` on from off needs `acknowledged_warning: true`
    /// (docs/review-spec.md section 8.2); every other save is unaffected by the toggle.
    pub fn set_settings(
        &self,
        incoming: Settings,
        acknowledged_warning: Option<bool>,
    ) -> Result<Settings, AppError> {
        let save = self.settings.begin_save();
        let current = self.settings.get();
        let stored_live = current.sealed_live_enabled();
        let requested_live = incoming.sealed_live.unwrap_or(stored_live);
        gate(
            stored_live,
            requested_live,
            acknowledged_warning == Some(true),
        )
        .map_err(|error| AppError::Settings(error.message().to_string()))?;
        let mut next = incoming;
        next.sealed_live = Some(requested_live);
        // Older UI payloads do not know the cloud switches: absent means unchanged, not off.
        next.cloud_evals = next.cloud_evals.or(current.cloud_evals);
        next.cloud_cdb_evals = next.cloud_cdb_evals.or(current.cloud_cdb_evals);
        next.cloud_import_evals = next.cloud_import_evals.or(current.cloud_import_evals);
        next.opening_wikibooks = next.opening_wikibooks.or(current.opening_wikibooks);
        next.missed_puzzle_delay = next.missed_puzzle_delay.or(current.missed_puzzle_delay);
        // Same for the boundary margin; a value is kept inside the range the grader accepts.
        next.boundary_margin_pct = next
            .boundary_margin_pct
            .or(current.boundary_margin_pct)
            .filter(|pct| pct.is_finite())
            .map(|pct| pct.clamp(0.0, crate::settings::MAX_BOUNDARY_MARGIN_PCT));
        next.lichess_explorer_token = match next.lichess_explorer_token {
            Some(token) => {
                let token = token.trim().to_string();
                (!token.is_empty()).then_some(token)
            }
            None => current.lichess_explorer_token.clone(),
        };
        next.lichess_sync_token = match next.lichess_sync_token {
            Some(token) => {
                let token = token.trim().to_string();
                if !token.bytes().all(|b| b.is_ascii_graphic()) {
                    return Err(AppError::Settings(
                        "the Lichess token cannot contain spaces or line breaks".to_string(),
                    ));
                }
                (!token.is_empty()).then_some(token)
            }
            None => current.lichess_sync_token.clone(),
        };
        next.update_mode = next.update_mode.or(current.update_mode);
        next.update_channel = next.update_channel.or(current.update_channel);
        next.update_branch = match next.update_branch {
            Some(raw) => Some(
                crate::updater::validate_branch_name(&raw)
                    .map_err(|error| AppError::Settings(error.to_string()))?,
            ),
            None => current.update_branch.clone(),
        };
        next.update_check_on_startup = next
            .update_check_on_startup
            .or(current.update_check_on_startup);
        next.update_allow_unprotected = next
            .update_allow_unprotected
            .or(current.update_allow_unprotected);
        next.update_build_dir = next
            .update_build_dir
            .map(|dir| dir.trim().to_string())
            .filter(|dir| !dir.is_empty());
        next.update_github_token = match next.update_github_token {
            Some(token) => {
                let token = token.trim().to_string();
                (!token.is_empty()).then_some(token)
            }
            None => current.update_github_token.clone(),
        };
        crate::coach_ai::merge_settings(&mut next, &current)?;
        // The engine never gets more threads than the machine can spare.
        next.engine_threads = next
            .engine_threads
            .map(|threads| resolve_threads(Some(threads), max_threads()));
        next.engine_syzygy_path = match next.engine_syzygy_path {
            Some(raw) => openply_engine::options::validate_syzygy_path_input(&raw)
                .map_err(AppError::Settings)?,
            None => None,
        };
        let target_engine_path = next
            .engine_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Path::new);
        let caps = self.engine.capabilities_for(target_engine_path);
        let mut cleaned_uci = BTreeMap::new();
        for (raw_name, raw_val) in next.engine_uci_options {
            let canonical = openply_engine::options::canonical_extra_option_name(&raw_name)
                .ok_or_else(|| {
                    AppError::Settings(format!("UCI option {raw_name} is not in the allowed list"))
                })?;
            let value = raw_val.trim();
            if value.is_empty() {
                continue;
            }
            if let Some(ref caps) = caps {
                if let Some(spec) = caps.option(canonical) {
                    let normalized = openply_engine::options::validate_option_value(spec, value)
                        .map_err(AppError::Settings)?;
                    if normalized != spec.default_string() {
                        cleaned_uci.insert(canonical.to_string(), normalized);
                    }
                } else if current
                    .engine_uci_options
                    .get(canonical)
                    .map(String::as_str)
                    != Some(value)
                {
                    return Err(AppError::Settings(format!(
                        "the selected engine does not offer UCI option {canonical}"
                    )));
                } else {
                    cleaned_uci.insert(canonical.to_string(), value.to_string());
                }
            } else {
                if value.chars().any(char::is_control) {
                    return Err(AppError::Settings(format!(
                        "UCI option {canonical} cannot contain control characters"
                    )));
                }
                cleaned_uci.insert(canonical.to_string(), value.to_string());
            }
        }
        next.engine_uci_options = cleaned_uci;
        let stored = self.settings.apply(&save, next)?;
        // Picked up by the engine at the start of the next game (see `EngineRunner`).
        self.engine.set_threads(resolve_threads(
            stored.engine_threads.or(Some(self.threads)),
            max_threads(),
        ));
        let options_changed = stored.engine_syzygy_path != current.engine_syzygy_path
            || stored.engine_uci_options != current.engine_uci_options;
        self.engine.set_extra_options(
            stored.engine_syzygy_path.clone(),
            stored.engine_uci_options.clone(),
        );
        if options_changed {
            self.queue.local_cache().clear_profile_keys();
        }
        Ok(stored)
    }

    pub fn get_sealed_live_warning(&self) -> SealedLiveWarning {
        SealedLiveWarning::new(self.settings.get().sealed_live_enabled())
    }

    pub fn sealed_live_warning_text(&self) -> &'static str {
        SEALED_LIVE_WARNING
    }

    // ---- analysis ----------------------------------------------------------------------------

    /// Queue a game. `target` is how deep to go; `None` means the depth the user chose in the
    /// settings (never deeper). A deepen action passes an explicit target.
    pub fn request_analysis(
        &self,
        id: &str,
        target: Option<AnalysisDepth>,
    ) -> Result<RequestOutcome, AppError> {
        let game = self.game(id)?;
        let settings = self.settings.get();
        let stored = lock(&self.archive)
            .get_analysis(&game.id, None)?
            .map(|analysis| analysis.depth);
        let size = Size {
            positions: game.moves.len() + 1,
            first_rung: first_rung(&settings, stored),
        };
        Ok(self
            .queue
            .request_sized(id, target.unwrap_or(settings.analysis_depth), size))
    }

    /// Give a game priority: `asked` when the user pressed Prioritise, else because its review was
    /// opened. The settings decide what each of them does, above all while the queue is paused.
    /// When `focus_ply` is supplied, updates Pass 0's live target position dynamically. Unless
    /// `asked`, it does only that: stepping through moves must not reorder or resume the queue.
    pub fn prioritise_analysis(&self, id: &str, asked: bool, focus_ply: Option<usize>) -> bool {
        let settings = self.settings.get();
        let focus_applied = self.queue.set_focus(id, focus_ply);
        if !asked && (focus_ply.is_some() || settings.queue_on_open == QueueOnOpen::Keep) {
            return focus_applied;
        }
        if !asked && settings.queue_on_open == QueueOnOpen::Front {
            return self.queue.prioritise(id);
        }
        let priority_applied = match settings.queue_prioritise_paused {
            QueuePrioritisePaused::Run => self.queue.run_next(id),
            QueuePrioritisePaused::Wait => self.queue.prioritise(id),
            QueuePrioritisePaused::Resume => {
                // Released first, so that no other game can start in between.
                let released = self.queue.run_next(id);
                if released && self.queue.snapshot().paused {
                    self.queue.set_paused(false);
                }
                released
            }
        };
        priority_applied || focus_applied
    }

    /// Queue many games with one call. The queue still runs one game at a time, in the order
    /// given; games that are queued or running are skipped, unknown ids are reported back.
    pub fn request_analysis_batch(
        &self,
        ids: &[String],
        target: Option<AnalysisDepth>,
    ) -> Result<BatchReport, AppError> {
        let settings = self.settings.get();
        let known: std::collections::HashMap<String, (usize, Option<u16>)> = lock(&self.archive)
            .list_games(&GameQuery::default())?
            .into_iter()
            .map(|summary| {
                (
                    summary.id.as_str().to_string(),
                    (usize::from(summary.ply_count) + 1, summary.analysis_depth),
                )
            })
            .collect();
        let mut items = Vec::with_capacity(ids.len());
        let mut report = BatchReport::default();
        for id in ids {
            match known.get(id) {
                Some((positions, stored)) => items.push(BatchItem {
                    id: id.clone(),
                    size: Size {
                        positions: *positions,
                        first_rung: first_rung(&settings, *stored),
                    },
                }),
                None => report.missing.push(id.clone()),
            }
        }
        let outcome = self
            .queue
            .request_batch(&items, target.unwrap_or(settings.analysis_depth));
        report.queued = outcome.queued;
        report.already_queued = outcome.already_queued;
        report.already_running = outcome.already_running;
        Ok(report)
    }

    pub fn cancel_analysis(&self, id: &str) -> bool {
        self.queue.cancel(id)
    }

    /// Stop the running game and clear the queue. Returns how many games were stopped.
    pub fn cancel_all_analysis(&self) -> usize {
        self.queue.cancel_all()
    }

    /// Hold the queue: no new game starts and the engine searches no new position.
    pub fn pause_analysis(&self) {
        match self.settings.get().queue_on_pause {
            QueueOnPause::Stop => self.queue.set_paused(true),
            QueueOnPause::Finish => self.queue.pause_after_running(),
        }
    }

    pub fn resume_analysis(&self) {
        self.queue.set_paused(false);
    }

    /// What the queue holds right now (also pushed as the `analysis-queue` event on every change).
    pub fn analysis_queue(&self) -> QueueSnapshot {
        self.queue.snapshot()
    }

    /// Analyse one branch position through the app's shared engine, with scores from the side to move.
    pub async fn analyse_position(&self, fen: &str, depth: u16) -> Result<PositionEval, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.analyse_position(fen, depth).await?)
    }

    /// What the coach says about one position the reader has on the Analysis board, from searches
    /// it already has. Reads nothing and asks no one.
    pub fn position_talk(
        &self,
        eval: &PositionEval,
        before: Option<&PositionEval>,
        uci: Option<&str>,
        language: CoachLanguage,
    ) -> Vec<PositionReply> {
        let tried = before
            .zip(uci)
            .map(|(before, uci)| TriedMove { before, uci });
        position_talk(eval, tried, self.settings.get().coach_voice_in(language))
    }

    pub fn stop_infinite(&self, id: u32) {
        self.live_search.send_if_modified(|active| {
            if active.as_deref() != Some(&id) {
                return false;
            }
            *active = None;
            true
        });
    }

    /// Keep long-running searches off the shared pool so they cannot starve grading.
    /// A None update acknowledges registration, even if engine startup is slow.
    pub async fn analyse_infinite(
        &self,
        id: u32,
        fen: &str,
        publish: impl Fn(Option<PositionEval>) -> bool,
    ) -> Result<(), AppError> {
        let path = self.engine.chosen().ok_or_else(|| {
            AppError::Engine("Choose a local engine in Settings first.".to_string())
        })?;
        let search = async {
            if !publish(None) {
                return Ok(());
            }
            let path = crate::engine_path::checked_launch(path, self.data_dir()).await?;
            let engine = Engine::start(EngineConfig {
                path,
                threads: resolve_threads(self.settings.get().engine_threads, max_threads()),
                hash_mb: self.hash_mb,
                options: Vec::new(),
            })
            .await?;
            engine
                .analyse_infinite(fen, |ev| publish(Some(ev)))
                .await
                .map_err(AppError::from)
        };
        self.run_live_search(id, search).await
    }

    async fn run_live_search(
        &self,
        id: u32,
        search: impl Future<Output = Result<(), AppError>>,
    ) -> Result<(), AppError> {
        // Register before the first await. A reloaded webview can reuse an id, so
        // only this allocation may clear the slot when this future unwinds.
        let token = Arc::new(id);
        self.live_search.send_replace(Some(token.clone()));
        let mut active = self.live_search.subscribe();
        let owns_slot = |slot: &Option<Arc<u32>>| {
            slot.as_ref()
                .is_some_and(|owner| Arc::ptr_eq(owner, &token))
        };
        let result = tokio::select! {
            biased;
            _ = active.wait_for(|current| !owns_slot(current)) => Ok(()),
            result = search => result,
        };
        self.live_search.send_if_modified(|slot| {
            if !owns_slot(slot) {
                return false;
            }
            *slot = None;
            true
        });
        result
    }

    /// The move a practice opponent of this strength plays, through the app's shared engine.
    pub async fn choose_opponent_move(
        &self,
        fen: &str,
        limit: SearchLimit,
        strength: Strength,
    ) -> Result<String, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.choose_move(fen, limit, strength).await?)
    }

    /// The strength limits the shared engine offers.
    pub async fn strength_ranges(&self) -> Result<StrengthRanges, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.strength_ranges().await?)
    }

    /// Exact-depth variant of [`Self::analyse_position`] for depth studies: the requested depth
    /// (1..=40) is kept instead of clamping to the responsive branch bound.
    pub async fn analyse_position_exact(
        &self,
        fen: &str,
        depth: u16,
    ) -> Result<PositionEval, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.analyse_position_exact(fen, depth).await?)
    }

    /// Authoritative position-legality check for the board editor: parses the FEN with shakmaty and
    /// explains every reason the setup is not a legal standard-chess position.
    pub fn validate_position(&self, fen: &str) -> PositionValidation {
        let parsed = match Fen::from_ascii(fen.trim().as_bytes()) {
            Ok(parsed) => parsed,
            Err(error) => {
                return PositionValidation {
                    valid: false,
                    errors: vec![error.to_string()],
                };
            }
        };
        match Chess::from_setup(parsed.into_setup(), CastlingMode::Standard) {
            Ok(_) => PositionValidation {
                valid: true,
                errors: Vec::new(),
            },
            Err(error) => {
                let kinds = error.kinds();
                let mut errors = Vec::new();
                let mut push = |kind: PositionErrorKinds, message: &str| {
                    if kinds.contains(kind) {
                        errors.push(message.to_string());
                    }
                };
                push(PositionErrorKinds::EMPTY_BOARD, "The board is empty.");
                push(PositionErrorKinds::MISSING_KING, "Both sides need a king.");
                push(
                    PositionErrorKinds::TOO_MANY_KINGS,
                    "A side has more than one king.",
                );
                push(
                    PositionErrorKinds::PAWNS_ON_BACKRANK,
                    "Pawns cannot stand on the first or last rank.",
                );
                push(
                    PositionErrorKinds::INVALID_CASTLING_RIGHTS,
                    "Castling rights require the king and rook on their original squares.",
                );
                push(
                    PositionErrorKinds::INVALID_EP_SQUARE,
                    "The en-passant square is not valid for this position.",
                );
                push(
                    PositionErrorKinds::OPPOSITE_CHECK,
                    "The side that just moved cannot leave itself in check.",
                );
                push(
                    PositionErrorKinds::IMPOSSIBLE_CHECK,
                    "The check on the king could not have arisen legally.",
                );
                push(
                    PositionErrorKinds::TOO_MUCH_MATERIAL,
                    "The material on the board cannot arise in a legal game.",
                );
                push(
                    PositionErrorKinds::VARIANT,
                    "This position is not legal in standard chess.",
                );
                if errors.is_empty() {
                    errors.push(format!("{error}"));
                }
                PositionValidation {
                    valid: false,
                    errors,
                }
            }
        }
    }

    /// Queue status, or - for a game that is not queued any more - the stored analysis' status.
    pub fn analysis_status(&self, id: &str) -> Option<AnalysisPhase> {
        let state = self.queue.state();
        if let Some(status) = lock(&state).status(id) {
            return Some(status);
        }
        let stored = lock(&self.archive)
            .get_analysis(&GameId(id.to_string()), None)
            .ok()
            .flatten()?;
        let maximum = self
            .settings
            .get()
            .engine_depths
            .unwrap_or_default()
            .maximum;
        Some(match stored.status {
            openply_core::AnalysisStatus::Complete if stored.depth >= maximum => {
                AnalysisPhase::Complete
            }
            openply_core::AnalysisStatus::Complete | openply_core::AnalysisStatus::Partial => {
                AnalysisPhase::Partial
            }
        })
    }

    // ---- import & sync -----------------------------------------------------------------------

    /// Parse and store every game in `text`. One bad game does not stop the rest.
    pub fn import_pgn(
        &self,
        text: &str,
        platform_hint: Option<Platform>,
    ) -> Result<ImportOutcome, AppError> {
        let parsed = openply_import::pgn::parse_pgn(text, platform_hint, crate::now_ms());
        Ok(self.store_parsed(parsed))
    }

    /// Account for a batch of parse results. Split out so tests exercise the store path without the
    /// PGN parser.
    pub fn store_parsed(&self, parsed: Vec<Result<Game, ImportError>>) -> ImportOutcome {
        self.store_parsed_with_mode(parsed, ImportMode::Manual)
    }

    pub(crate) fn store_parsed_with_mode(
        &self,
        parsed: Vec<Result<Game, ImportError>>,
        mode: ImportMode,
    ) -> ImportOutcome {
        let mut outcome = ImportOutcome {
            parsed: parsed.len(),
            ..ImportOutcome::default()
        };
        for result in parsed {
            match result {
                Ok(game) => match self.store_game(&game, mode) {
                    Ok(stored) => {
                        match stored.outcome {
                            UpsertOutcome::Inserted => outcome.inserted += 1,
                            UpsertOutcome::Updated => outcome.updated += 1,
                            UpsertOutcome::Duplicate => outcome.duplicates += 1,
                        }
                        outcome.game_id = Some(stored.game_id.0);
                    }
                    Err(error) => {
                        outcome.incomplete = true;
                        outcome.errors.push(error.to_string());
                    }
                },
                Err(error) => outcome.errors.push(error.to_string()),
            }
        }
        outcome
    }

    /// Sync a linked account. Uses the import crate's public-API clients; each monthly batch is
    /// stored as it arrives.
    pub async fn sync_account(
        self: &Arc<Self>,
        platform: Platform,
        username: &str,
    ) -> Result<SyncOutcome, AppError> {
        self.sync_account_with_lichess_base(platform, username, None)
            .await
    }

    async fn sync_account_with_lichess_base(
        self: &Arc<Self>,
        platform: Platform,
        username: &str,
        lichess_base: Option<&str>,
    ) -> Result<SyncOutcome, AppError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::Invalid("a username is required".to_string()));
        }
        if matches!(
            platform,
            Platform::Otb | Platform::Unknown | Platform::Practice
        ) {
            return Err(AppError::Invalid(
                "sync is available for chess.com and Lichess accounts".to_string(),
            ));
        }
        openply_link::redact::protect([username]);
        let existing = self.account(platform, username)?;
        let mut account = existing
            .clone()
            .unwrap_or_else(|| unlinked_sync_account(platform, username));
        let previous = lock(&self.archive).account_sync_checkpoint(&account)?;
        let now = crate::now_ms();

        let (batches, stored) = self.store_sync_batches(
            username,
            SyncOutcome {
                platform: format!("{platform:?}").to_lowercase(),
                username: username.to_string(),
                ..SyncOutcome::default()
            },
        );
        // Moved in, so that the writer ends when the last batch is in.
        let mut on_batch = move |games: Vec<Game>| {
            let _ = batches.send(games);
        };

        let fetched = match platform {
            Platform::ChessCom => {
                let previous_scan = previous.as_ref().map(|checkpoint| checkpoint.through_ms);
                ChessComClient::new()
                    .sync_finished_games(username, previous_scan, now, &mut on_batch)
                    .await
                    .map(|_| AccountSyncCheckpoint {
                        through_ms: now,
                        ..AccountSyncCheckpoint::default()
                    })
            }
            Platform::Lichess => {
                // Opt-in: ask Lichess for its own analysis so the import can seed the review, and
                // attach the optional Lichess sync token from the system keychain when saved.
                let settings = self.get_settings();
                let mut client = match lichess_base {
                    Some(base) => LichessClient::with_base_url(base),
                    None => LichessClient::new(),
                }
                .with_evals(settings.cloud_import_evals_enabled());
                if let Some(token) = settings.lichess_sync_token {
                    client = client.with_token(token);
                }
                client
                    .sync_finished_games(username, previous.as_ref(), now, &mut on_batch)
                    .await
            }
            Platform::Otb | Platform::Unknown | Platform::Practice => {
                unreachable!("rejected above")
            }
        };
        // Also after a failed download: what arrived before it is stored.
        drop(on_batch);
        let (outcome, failed) = stored
            .await
            .map_err(|error| AppError::Archive(error.to_string()))?;
        let checkpoint = fetched?;

        account.last_sync_at = Some(now);
        self.finish_account_sync(
            account,
            existing.is_some(),
            previous.as_ref(),
            checkpoint,
            &outcome,
            failed,
        )?;
        // A sync that found nothing still emits the closing totals.
        self.events.sync_progress(&SyncProgress {
            platform: outcome.platform.clone(),
            username: username.to_string(),
            fetched: outcome.fetched,
            inserted: outcome.inserted,
        });
        Ok(outcome)
    }

    pub fn list_accounts(&self) -> Result<Vec<LinkedAccount>, AppError> {
        Ok(lock(&self.archive).list_accounts()?)
    }

    /// The linked accounts with their auto-sync intervals (what the accounts screen lists).
    pub fn list_account_views(&self) -> Result<Vec<AccountView>, AppError> {
        let archive = lock(&self.archive);
        let intervals = auto_sync_map(&archive);
        Ok(archive
            .list_accounts()?
            .into_iter()
            .map(|account| {
                let key = auto_sync_key(account.platform, &account.username);
                AccountView {
                    auto_sync_minutes: intervals.get(&key).copied(),
                    account,
                }
            })
            .collect())
    }

    /// Turn automatic syncing of a linked account on (every `minutes`) or off (`None`). The
    /// interval is stored in the archive's settings, so it survives restarts and travels with
    /// the archive; the UI runs the schedule, each run being an ordinary incremental sync.
    pub fn set_account_auto_sync(
        &self,
        platform: Platform,
        username: &str,
        minutes: Option<u32>,
    ) -> Result<(), AppError> {
        let username = username.trim();
        if let Some(minutes) = minutes
            && !(AUTO_SYNC_MIN_MINUTES..=AUTO_SYNC_MAX_MINUTES).contains(&minutes)
        {
            return Err(AppError::Invalid(format!(
                "auto-sync runs every {AUTO_SYNC_MIN_MINUTES} minutes to {} days",
                AUTO_SYNC_MAX_MINUTES / (24 * 60)
            )));
        }
        let archive = lock(&self.archive);
        let linked = archive.list_accounts()?.into_iter().any(|account| {
            account.platform == platform && account.username.eq_ignore_ascii_case(username)
        });
        if !linked {
            return Err(AppError::Invalid(format!(
                "{username} is not a linked account"
            )));
        }
        let mut intervals = auto_sync_map(&archive);
        let key = auto_sync_key(platform, username);
        match minutes {
            Some(minutes) => intervals.insert(key, minutes),
            None => intervals.remove(&key),
        };
        let value = serde_json::to_value(&intervals)
            .map_err(|error| AppError::Settings(error.to_string()))?;
        archive.set_setting(KEY_AUTO_SYNC, &value)?;
        Ok(())
    }

    pub fn add_account(
        &self,
        platform: Platform,
        username: &str,
    ) -> Result<LinkedAccount, AppError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::Invalid("a username is required".to_string()));
        }
        if matches!(
            platform,
            Platform::Otb | Platform::Unknown | Platform::Practice
        ) {
            return Err(AppError::Invalid(
                "accounts are chess.com or Lichess accounts".to_string(),
            ));
        }
        openply_link::redact::protect([username]);
        if let Some(existing) = self.account(platform, username)? {
            return Ok(existing);
        }
        let account = LinkedAccount {
            platform,
            username: username.to_string(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        };
        {
            let archive = lock(&self.archive);
            archive.upsert_account(&account)?;
        }
        Ok(account)
    }

    pub fn set_account_owner(
        &self,
        platform: Platform,
        username: &str,
        is_owner: bool,
    ) -> Result<(), AppError> {
        lock(&self.archive).set_account_owner(platform, username.trim(), is_owner)?;
        Ok(())
    }

    pub fn remove_account(&self, platform: Platform, username: &str) -> Result<(), AppError> {
        let archive = lock(&self.archive);
        archive.remove_account(platform, username.trim())?;
        // A re-linked account starts with auto-sync off, like any new link.
        let mut intervals = auto_sync_map(&archive);
        if intervals
            .remove(&auto_sync_key(platform, username))
            .is_some()
        {
            let value = serde_json::to_value(&intervals)
                .map_err(|error| AppError::Settings(error.to_string()))?;
            archive.set_setting(KEY_AUTO_SYNC, &value)?;
        }
        Ok(())
    }

    // ---- engine & link host ------------------------------------------------------------------

    /// Persist the first discovery only. A missing configured engine may be back on the
    /// next launch, so the first available alternative is a session-only fallback.
    pub fn adopt_engine(&self, candidates: Vec<Candidate>) -> Option<PathBuf> {
        self.engine.set_candidates(candidates);
        self.finish_adopt_engine()
    }

    /// Like [`adopt_engine`], also retaining the safe UCI capabilities each discovered engine
    /// reported during its startup `uci` probe.
    pub fn adopt_discovered_engines(
        &self,
        discovered: Vec<openply_engine::discover::DiscoveredCandidate>,
    ) -> Option<PathBuf> {
        self.engine.set_discovered(discovered);
        self.finish_adopt_engine()
    }

    fn finish_adopt_engine(&self) -> Option<PathBuf> {
        let save = self.settings.begin_save();
        let mut settings = self.get_settings();
        if let Some(path) = settings.engine_path.as_deref().filter(|s| !s.is_empty()) {
            if self.engine.is_candidate(Path::new(path)) {
                self.engine.choose(Some(PathBuf::from(path)));
            }
        } else if let Some(chosen) = self.engine.chosen() {
            settings.engine_path = Some(chosen.to_string_lossy().into_owned());
            if let Err(error) = self.settings.apply(&save, settings) {
                tracing::warn!(%error, "could not record the discovered engine path");
            }
        }
        self.engine.chosen()
    }

    pub async fn stockfish_releases(
        &self,
        check: bool,
    ) -> Result<Vec<crate::engine_install::Release>, AppError> {
        crate::engine_install::releases(&self.data_dir(), check).await
    }

    /// Install a Stockfish release, or switch to it when it is already installed.
    pub async fn install_stockfish(
        &self,
        version: &str,
        build_id: &str,
        report: impl Fn(crate::engine_install::Progress),
    ) -> Result<EngineReport, AppError> {
        let _guard = self
            .install_gate
            .try_lock()
            .map_err(|_| AppError::Engine("Stockfish installation already in progress".into()))?;
        let candidate =
            crate::engine_install::install(&self.data_dir(), version, build_id, report).await?;
        if let Ok((_, caps)) = crate::engine_path::probe_with_capabilities(&candidate.path).await {
            self.engine.set_capabilities(candidate.path.clone(), caps);
        }
        self.activate_installed(candidate)
    }

    fn activate_installed(&self, candidate: Candidate) -> Result<EngineReport, AppError> {
        {
            let save = self.settings.begin_save();
            let mut settings = self.get_settings();
            settings.engine_path = Some(candidate.path.to_string_lossy().into_owned());
            self.settings.apply(&save, settings)?;
        }
        self.engine.activate(candidate);
        Ok(self.engine_status())
    }

    pub fn engine_status(&self) -> EngineReport {
        let engine = self.engine.status(
            self.engine.reported_threads().unwrap_or(self.threads),
            self.hash_mb,
        );
        let configured_unavailable =
            self.get_settings()
                .engine_path
                .as_deref()
                .is_some_and(|path| {
                    !path.is_empty()
                        && engine.path.as_deref().map(Path::new) != Some(Path::new(path))
                });
        let state = self.queue.state();
        let state = lock(&state);
        EngineReport {
            engine,
            configured_unavailable,
            queued: state.pending(),
            active: state.active().map(str::to_string),
        }
    }

    /// Analyse one position with two independent engines at the same search budget.
    ///
    /// The second engine is the saved comparison engine (or one the discovery scan found). Any
    /// other path is refused: the webview never names a program to run that settings have not
    /// checked (see [`crate::engine_path`]). Comparisons run one at a time.
    pub async fn compare_engines(
        &self,
        fen: &str,
        depth: u16,
        secondary_path: Option<&str>,
    ) -> Result<EngineComparison, AppError> {
        let depth = depth.clamp(1, 40);
        let primary = self.engine.chosen().ok_or_else(|| {
            AppError::Engine(
                "No primary engine is configured. Choose one in Settings → Engine.".to_string(),
            )
        })?;
        let settings = self.settings.get();
        let stored = settings
            .engine_compare_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty());
        let requested = secondary_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .or(stored)
            .ok_or_else(|| {
                AppError::Engine(
                    "No comparison engine is configured. Add one in Settings → Engine.".to_string(),
                )
            })?;
        let secondary = PathBuf::from(requested);
        if !self.engine.is_candidate(&secondary) && stored != Some(requested) {
            return Err(AppError::Engine(
                "Save this comparison engine in Settings → Engine before comparing with it."
                    .to_string(),
            ));
        }
        let _permit = self
            .compare_gate
            .acquire()
            .await
            .map_err(|error| AppError::Engine(error.to_string()))?;
        let (primary, secondary) = tokio::try_join!(
            crate::engine_path::checked_launch(primary, self.data_dir()),
            crate::engine_path::checked_launch(secondary, self.data_dir())
        )?;
        let threads = resolve_threads(settings.engine_threads, max_threads());
        let hash_mb = self.hash_mb;
        let (a, b) = tokio::join!(
            run_engine_once(primary, fen.to_string(), depth, threads, hash_mb),
            run_engine_once(secondary, fen.to_string(), depth, threads, hash_mb),
        );
        Ok(EngineComparison {
            fen: fen.to_string(),
            depth,
            a: a?,
            b: b?,
        })
    }

    /// The folder the archive (and every download) lives in.
    pub fn data_dir(&self) -> PathBuf {
        self.database_path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    /// Save settings that came from the webview. Like [`Backend::set_settings`], plus the checks
    /// a value from an untrusted page needs before the shell acts on it: a new engine path must be
    /// a discovered engine or an executable outside OpenPly's own folders that answers the UCI
    /// handshake, and a new updater build folder must be one the updater may use.
    pub async fn set_settings_from_webview(
        self: &Arc<Self>,
        incoming: Settings,
        acknowledged_warning: Option<bool>,
    ) -> Result<Settings, AppError> {
        let current = self.get_settings();
        let data_dir = self.data_dir();
        for (wanted, stored) in [
            (
                incoming.engine_path.as_deref(),
                current.engine_path.as_deref(),
            ),
            (
                incoming.engine_compare_path.as_deref(),
                current.engine_compare_path.as_deref(),
            ),
        ] {
            let Some(wanted) = wanted.map(str::trim).filter(|path| !path.is_empty()) else {
                continue;
            };
            if stored.map(str::trim) == Some(wanted) {
                continue;
            }
            // Reads all of a Stockfish that OpenPly installed.
            let (wanted, data_dir) = (wanted.to_string(), data_dir.clone());
            let path = blocking(self, move |_| {
                crate::engine_path::check_engine_file(&wanted, &data_dir)
            })
            .await?;
            if !self.engine.is_candidate(&path) {
                let (_, caps) = crate::engine_path::probe_with_capabilities(&path).await?;
                self.engine.set_capabilities(path, caps);
            }
        }
        let stored_build_dir = current.update_build_dir.clone();
        // The system keychain can take a while to answer.
        let stored = blocking(self, move |backend| {
            if let Some(dir) = incoming
                .update_build_dir
                .as_deref()
                .map(str::trim)
                .filter(|dir| !dir.is_empty())
                && stored_build_dir.as_deref().map(str::trim) != Some(dir)
            {
                let default_dir =
                    crate::updater::AppUpdater::default_root(&backend.database_path).join("repo");
                crate::updater::validate_build_dir(Path::new(dir), &default_dir)?;
            }
            backend.set_settings(incoming, acknowledged_warning)
        })
        .await?;
        if stored.engine_path != current.engine_path {
            self.engine.choose(
                stored
                    .engine_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            );
        }
        Ok(stored)
    }

    /// Register the Ply Link native-messaging host for one browser (Firefox when `browser` is
    /// `None`). Only ever called from an explicit user action in settings. `extension_id` is a second
    /// Chromium extension to allow (an OpenSkak build); Firefox ignores it.
    pub fn install_link_host(
        &self,
        browser: Option<&str>,
        extension_id: Option<&str>,
    ) -> Result<LinkHostReport, AppError> {
        let exe = link_host_exe()?;
        install_link_host_with(&Installer::current(), &exe, browser, extension_id)
    }

    /// Remove one browser's registration (Firefox when `browser` is `None`).
    pub fn uninstall_link_host(&self, browser: Option<&str>) -> Result<LinkHostReport, AppError> {
        uninstall_link_host_with(&Installer::current(), browser)
    }

    /// Whether the Ply Link host is registered for this user *right now*, per browser, read back
    /// from disk. Settings could otherwise only show what this session installed.
    pub fn link_host_status(&self) -> LinkHostReport {
        link_host_report(&Installer::current())
    }

    /// Test one browser's registration by starting the host the way the browser does.
    pub fn check_link_host(&self, browser: &str) -> Result<LinkCheckReport, AppError> {
        let result =
            openply_link::check::check(&Installer::current(), link_browser(Some(browser))?);
        Ok(LinkCheckReport {
            browser: browser.to_string(),
            ok: result.ok,
            code: result.code.to_string(),
            detail: result.detail,
        })
    }

    // ---- internals ---------------------------------------------------------------------------

    pub(crate) fn game(&self, id: &str) -> Result<Game, AppError> {
        let archive = lock(&self.archive);
        archive
            .get_game(&GameId(id.to_string()))?
            .ok_or_else(|| AppError::GameNotFound(id.to_string()))
    }

    /// The stored analysis, regraded first when it predates the current grading rules. Every
    /// review read (analysis, bundle) goes through here.
    pub(crate) fn analysis(&self, id: &str) -> Result<GameAnalysis, AppError> {
        let stored = {
            let archive = lock(&self.archive);
            archive
                .get_analysis(&GameId(id.to_string()), None)?
                .ok_or_else(|| AppError::NotAnalysed(id.to_string()))?
        };
        let mut analysis = if stored.grading.rules_version == RULES_VERSION {
            stored
        } else {
            self.regrade(id, stored)
        };
        // Same grade, better reason: the finer causes are read from the stored lines, unsaved.
        if analysis
            .plies
            .iter()
            .any(|ply| ply.blunder_cause == Some(BlunderCause::Other))
            && let Ok(game) = self.game(id)
        {
            refresh_blunder_causes(&game, &mut analysis);
        }
        Ok(analysis)
    }

    /// Re-grade an analysis stored under older rules from its stored evals (no engine run, a few
    /// milliseconds) and keep the result. On any failure the stored analysis is served unchanged:
    /// a review must never stop opening because of a rules upgrade.
    fn regrade(&self, id: &str, stored: GameAnalysis) -> GameAnalysis {
        let Ok(game) = self.game(id) else {
            return stored;
        };
        match self.regrade_from_stored_evals(&game, Some(&stored.profile.id)) {
            Some(regraded) => {
                tracing::info!(
                    game = %id,
                    from = %stored.grading.rules_version,
                    to = RULES_VERSION,
                    "regraded under the current rules"
                );
                regraded
            }
            None => stored,
        }
    }

    /// Grade `game` from the stored evals for `profile_id` with the current settings and store the
    /// result. `None` (logged) when there are no evals, grading fails, the game or its evals
    /// changed meanwhile, or the result cannot be stored. The archive is free while it grades.
    fn regrade_from_stored_evals(
        &self,
        game: &Game,
        profile_id: Option<&str>,
    ) -> Option<GameAnalysis> {
        let (evals, regraded) = self.grade_stored_evals(game, profile_id)?;
        self.store_regrade(game, &evals, &regraded)
            .then_some(regraded)
    }

    fn grade_stored_evals(
        &self,
        game: &Game,
        profile_id: Option<&str>,
    ) -> Option<(GameEvals, GameAnalysis)> {
        let stored = lock(&self.archive).get_evals(&game.id, profile_id);
        let evals = match stored {
            Ok(Some(evals)) => evals,
            Ok(None) => return None,
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "could not read evals to regrade");
                return None;
            }
        };
        let settings = self.settings.get();
        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        match grade_game(
            game,
            &evals,
            &grade_context(game),
            &options,
            crate::now_ms(),
        ) {
            Ok(regraded) => Some((evals, regraded)),
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "regrading from the stored evals failed");
                None
            }
        }
    }

    /// Store a regrade unless the game or the evals it was graded from changed in the meantime.
    fn store_regrade(&self, game: &Game, evals: &GameEvals, regraded: &GameAnalysis) -> bool {
        let archive = lock(&self.archive);
        let stored = (|| -> CoreResult<bool> {
            let current = archive.get_game(&game.id)?;
            if !current.is_some_and(|current| current.analysis_inputs_match(game))
                || archive
                    .get_evals(&game.id, Some(&evals.profile.id))?
                    .as_ref()
                    != Some(evals)
            {
                return Ok(false);
            }
            archive.put_analysis(regraded)?;
            Ok(true)
        })();
        match stored {
            Ok(true) => true,
            Ok(false) => {
                tracing::info!(game = %game.id, "the game changed while it was regraded");
                false
            }
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "could not store the regraded analysis");
                false
            }
        }
    }

    /// Where the archive stands against the current grading rules: how many analysed games still
    /// carry an older `rules_version`, what changed since, and whether the user has already seen
    /// the notice for this version. New users (nothing stale) never get a notice.
    pub fn grading_status(&self) -> Result<GradingStatus, AppError> {
        let archive = lock(&self.archive);
        let stale = archive.list_stale_analyses(RULES_VERSION)?;
        let oldest = stale
            .iter()
            .map(|row| row.rules_version.as_str())
            .min_by_key(|version| {
                version
                    .rsplit('-')
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(0)
            })
            .map(str::to_string);
        let seen = archive
            .get_setting(KEY_GRADING_NOTICE_SEEN)
            .ok()
            .flatten()
            .and_then(|value| value.as_str().map(str::to_string));
        Ok(GradingStatus {
            current_version: RULES_VERSION.to_string(),
            stale_count: stale.len(),
            regradable_count: stale.iter().filter(|row| row.has_evals).count(),
            notes: if stale.is_empty() {
                Vec::new()
            } else {
                openply_analysis::grading_notes_since(oldest.as_deref())
            },
            oldest_version: oldest,
            notice_seen: seen.as_deref() == Some(RULES_VERSION),
        })
    }

    /// Regrade up to `limit` stale games from their own profile's stored evals (newest first) and
    /// report what changed. Call repeatedly until `remaining` is 0; the loop lets the UI draw
    /// progress without an event channel. Games without evals are reported as skipped and excluded
    /// from `remaining`: they need fresh engine analysis, not another local regrade attempt.
    pub fn regrade_stale_games(
        &self,
        limit: usize,
        exclude: &[(String, String)],
    ) -> Result<RegradeReport, AppError> {
        let stale = lock(&self.archive).list_stale_analyses(RULES_VERSION)?;
        let is_excluded = |row: &StaleAnalysisRow| {
            exclude.iter().any(|(game_id, profile_id)| {
                game_id == row.game_id.as_str() && profile_id == &row.profile_id
            })
        };
        let without_evals = stale.iter().filter(|row| !row.has_evals).count();
        let regradable = stale
            .iter()
            .filter(|row| row.has_evals && !is_excluded(row))
            .count();
        let mut report = RegradeReport {
            skipped: without_evals,
            ..RegradeReport::default()
        };
        for row in stale
            .iter()
            .filter(|row| row.has_evals && !is_excluded(row))
            .take(limit.max(1))
        {
            let (game, before) = {
                let archive = lock(&self.archive);
                (
                    archive.get_game(&row.game_id)?,
                    archive.get_analysis(&row.game_id, Some(&row.profile_id))?,
                )
            };
            let Some(game) = game else {
                report.failed += 1;
                report
                    .failed_keys
                    .push((row.game_id.0.clone(), row.profile_id.clone()));
                continue;
            };
            match self.regrade_from_stored_evals(&game, Some(&row.profile_id)) {
                Some(after) => {
                    report.updated += 1;
                    if let Some(before) = before {
                        for (old, new) in before.plies.iter().zip(after.plies.iter()) {
                            let (old, new) = (class_key(old.class), class_key(new.class));
                            if old != new {
                                report.changed_plies += 1;
                                *report.class_deltas.entry(old).or_insert(0) -= 1;
                                *report.class_deltas.entry(new).or_insert(0) += 1;
                            }
                        }
                    }
                }
                None => {
                    report.failed += 1;
                    report
                        .failed_keys
                        .push((row.game_id.0.clone(), row.profile_id.clone()));
                }
            }
        }
        report.class_deltas.retain(|_, delta| *delta != 0);
        // Re-read on every call instead of passing a positional cursor: another process may regrade
        // or delete a row between batches without making us skip an unrelated game.
        report.remaining = regradable.saturating_sub(report.updated + report.failed);
        Ok(report)
    }

    /// Remember that the user has seen the notice for the current grading rules.
    pub fn dismiss_grading_notice(&self) -> Result<(), AppError> {
        let archive = lock(&self.archive);
        archive.set_setting(KEY_GRADING_NOTICE_SEEN, &serde_json::json!(RULES_VERSION))?;
        Ok(())
    }

    fn finish_account_sync(
        &self,
        mut account: LinkedAccount,
        existing: bool,
        previous: Option<&AccountSyncCheckpoint>,
        checkpoint: AccountSyncCheckpoint,
        outcome: &SyncOutcome,
        failed: usize,
    ) -> Result<(), AppError> {
        if failed != 0 {
            return Err(AppError::Archive(format!(
                "could not store {failed} synced games"
            )));
        }
        account.synced_until = account.synced_until.max(outcome.synced_until);
        lock(&self.archive).save_account_sync(&account, existing, previous, &checkpoint)?;
        Ok(())
    }

    fn account(
        &self,
        platform: Platform,
        username: &str,
    ) -> Result<Option<LinkedAccount>, AppError> {
        let archive = lock(&self.archive);
        Ok(archive.list_accounts()?.into_iter().find(|account| {
            account.platform == platform && account.username.eq_ignore_ascii_case(username)
        }))
    }

    fn store_game(&self, game: &Game, mode: ImportMode) -> CoreResult<UpsertResult> {
        let res = lock(&self.archive).import_game(game, mode)?;
        if res.outcome != UpsertOutcome::Duplicate {
            self.position_index.notify_changed([res.game_id.0.clone()]);
        }
        Ok(res)
    }

    fn store_games(&self, games: &[Game]) -> StoreCounts {
        let mut counts = StoreCounts::default();
        for game in games {
            match self
                .store_game(game, ImportMode::Automatic)
                .map(|stored| stored.outcome)
            {
                Ok(UpsertOutcome::Inserted) => counts.inserted += 1,
                Ok(UpsertOutcome::Updated) => counts.updated += 1,
                Ok(UpsertOutcome::Duplicate) => counts.duplicates += 1,
                Err(error) => {
                    tracing::warn!(game = %game.id, error = %error, "could not store a synced game");
                    counts.failed += 1;
                }
            }
        }
        counts
    }

    /// Store the batches of one sync on the blocking pool, in the order they are sent. Ends with
    /// the totals and the number of games that could not be stored once the sender is dropped.
    fn store_sync_batches(
        self: &Arc<Self>,
        username: &str,
        mut outcome: SyncOutcome,
    ) -> (
        std::sync::mpsc::Sender<Vec<Game>>,
        tokio::task::JoinHandle<(SyncOutcome, usize)>,
    ) {
        let (sender, batches) = std::sync::mpsc::channel::<Vec<Game>>();
        let backend = Arc::clone(self);
        let username = username.to_string();
        let stored = tokio::task::spawn_blocking(move || {
            let mut failed = 0;
            for games in batches {
                failed += backend.report_sync_batch(&username, &games, &mut outcome);
            }
            (outcome, failed)
        });
        (sender, stored)
    }

    /// Store one synced batch and report the running totals, so the import screen can count along.
    fn report_sync_batch(
        &self,
        username: &str,
        games: &[Game],
        outcome: &mut SyncOutcome,
    ) -> usize {
        let counts = self.store_games(games);
        outcome.record(counts);
        if let Some(newest) = games.iter().filter_map(|game| game.started_at).max() {
            outcome.synced_until = Some(outcome.synced_until.map_or(newest, |s| s.max(newest)));
        }
        self.events.sync_progress(&SyncProgress {
            platform: outcome.platform.clone(),
            username: username.to_string(),
            fetched: outcome.fetched,
            inserted: outcome.inserted,
        });
        counts.failed
    }
}

fn unlinked_sync_account(platform: Platform, username: &str) -> LinkedAccount {
    LinkedAccount {
        platform,
        username: username.to_string(),
        synced_until: None,
        last_sync_at: None,
        enabled: true,
        // Only the own-accounts screen's add_account path opts a new identity in.
        is_owner: false,
    }
}

impl SyncOutcome {
    fn record(&mut self, counts: StoreCounts) {
        self.fetched += counts.total();
        self.inserted += counts.inserted;
        self.updated += counts.updated;
        self.duplicates += counts.duplicates;
    }
}

/// Every browser's registration as `installer` sees it.
fn link_host_report(installer: &Installer<'_>) -> LinkHostReport {
    let browsers: Vec<LinkBrowserStatus> = installer
        .statuses(NativeHost::OpenPly)
        .into_iter()
        .map(LinkBrowserStatus::from)
        .collect();
    let firefox = browsers
        .iter()
        .find(|status| status.browser == BrowserTarget::Firefox.id())
        .cloned();
    let (installed, manifest_path, registry_key) = match firefox {
        Some(firefox) => (
            firefox.installed,
            firefox.manifest_path,
            firefox.registry_key,
        ),
        None => (false, String::new(), None),
    };
    LinkHostReport {
        installed,
        host: NativeHost::OpenPly.name().to_string(),
        manifest_path,
        registry_key,
        browsers,
        pinned_chromium_extension_id: ChromiumExtensionId::pinned()
            .map(|id| id.as_str().to_string()),
    }
}

/// The browser an IPC call names; `None` keeps the original Firefox-only meaning.
fn link_browser(browser: Option<&str>) -> Result<BrowserTarget, AppError> {
    match browser {
        None => Ok(BrowserTarget::Firefox),
        Some(id) => BrowserTarget::from_id(id)
            .ok_or_else(|| AppError::Link(format!("unknown browser {id:?} for Ply Link"))),
    }
}

fn install_link_host_with(
    installer: &Installer<'_>,
    exe: &Path,
    browser: Option<&str>,
    extension_id: Option<&str>,
) -> Result<LinkHostReport, AppError> {
    let browser = link_browser(browser)?;
    // Firefox has one fixed Gecko id; a Chromium id is validated only where it is used.
    let extension = match (browser.format(), extension_id) {
        (ManifestFormat::Chromium, Some(text)) if !text.trim().is_empty() => {
            Some(ChromiumExtensionId::parse(text)?)
        }
        _ => None,
    };
    installer.install(browser, NativeHost::OpenPly, exe, extension.as_ref())?;
    Ok(link_host_report(installer))
}

fn uninstall_link_host_with(
    installer: &Installer<'_>,
    browser: Option<&str>,
) -> Result<LinkHostReport, AppError> {
    installer.uninstall(link_browser(browser)?, NativeHost::OpenPly)?;
    Ok(link_host_report(installer))
}

/// Where the `openply-link` binary is: the explicit `OPENPLY_LINK_PATH`, else next to this
/// executable.
pub fn link_host_path(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(LINK_EXE_ENV) {
        return Some(PathBuf::from(path));
    }
    exe_dir.map(locate_link_binary)
}

/// Find the host next to the app: `openply-link.exe` on Windows, `openply-link` elsewhere. A missing
/// binary is still named, so the error can point at where it should be.
pub fn locate_link_binary(dir: &Path) -> PathBuf {
    let candidates: [&str; 2] = if cfg!(windows) {
        ["openply-link.exe", "openply-link"]
    } else {
        ["openply-link", "openply-link.exe"]
    };
    for name in candidates {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    dir.join(candidates[0])
}

/// The program a browser starts as the host: a separate `openply-link` when there is one (a
/// development build, or `OPENPLY_LINK_PATH`), else this app, whose `main` runs the host when a
/// browser starts it. An installed app therefore needs no second program.
fn link_host_exe() -> Result<PathBuf, AppError> {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    if let Some(path) = link_host_path(dir) {
        if path.is_file() {
            return Ok(path);
        }
        if std::env::var_os(LINK_EXE_ENV).is_some() {
            return Err(AppError::Link(format!(
                "the Ply Link host binary is missing at {}",
                path.display()
            )));
        }
    }
    // An AppImage runs from a mount that is gone once the app closes; the image itself stays.
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|image| image.is_file())
        .or(exe)
        .ok_or_else(|| AppError::Link("could not locate the running app".to_string()))
}

/// First rung of the pass ladder a game with an analysis stored at depth `stored` still has to run.
fn first_rung(settings: &Settings, stored: Option<u16>) -> usize {
    let Some(stored) = stored else {
        return 0;
    };
    let depths = settings.ladder_depths();
    [depths.fast, depths.deep, depths.maximum]
        .iter()
        .take_while(|depth| stored >= **depth)
        .count()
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

/// The stored auto-sync intervals. An unreadable entry reads as "no account auto-syncs" rather
/// than failing the accounts screen.
fn auto_sync_map(archive: &Archive) -> BTreeMap<String, u32> {
    archive
        .get_setting(KEY_AUTO_SYNC)
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

/// Shown when a lookup is refused to keep a screenshot-derived position on this computer.
pub(crate) const LOCAL_ONLY_REFUSAL: &str = "this position matches one read from a screenshot, \
     so it stays on this computer and is not sent to an online service";

/// Refuses a lookup that would send a screenshot-derived position off this computer. A provenance
/// record that cannot be read is an error here too, so the lookup does not happen.
/// The PGN of a screenshot-derived game says so, also when it was stored without the header.
fn with_provenance(local_only: bool, pgn: String) -> String {
    if local_only && !pgn.trim().is_empty() {
        mark_pgn_local_only(&pgn)
    } else {
        pgn
    }
}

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

fn is_cloud_source(source: Option<EvalBackend>) -> bool {
    matches!(
        source,
        Some(EvalBackend::Cloud | EvalBackend::Lichess | EvalBackend::Cdb)
    )
}

fn eval_allowed(
    eval_source: Option<EvalBackend>,
    default_source: Option<EvalBackend>,
    settings: &Settings,
    local_only: bool,
) -> bool {
    let source = eval_source.or(default_source);
    if local_only && is_cloud_source(source) {
        return false;
    }
    match source {
        Some(EvalBackend::Lichess) => settings.cloud_evals_enabled(),
        Some(EvalBackend::Cdb) => settings.cdb_evals_enabled(),
        Some(EvalBackend::Cloud | EvalBackend::Desktop | EvalBackend::Wasm) | None => true,
    }
}

fn effective_eval_source(
    eval_source: Option<EvalBackend>,
    default_source: Option<EvalBackend>,
) -> EvalBackend {
    if is_cloud_source(eval_source) {
        return eval_source.expect("cloud source is Some");
    }
    if is_cloud_source(default_source) {
        return default_source.expect("default cloud source is Some");
    }
    eval_source
        .or(default_source)
        .unwrap_or(EvalBackend::Desktop)
}

#[allow(clippy::too_many_arguments)]
fn fill_seed_slots(
    merged: &mut [Option<PositionEval>],
    slot_sources: &mut [Option<EvalBackend>],
    fens: &[String],
    source: &[PositionEval],
    aligned: bool,
    settings: &Settings,
    local_only: bool,
    default_source: Option<EvalBackend>,
) {
    if aligned && source.len() == fens.len() {
        for (i, eval) in source.iter().enumerate() {
            if merged[i].is_none()
                && !eval.lines.is_empty()
                && eval_allowed(eval.source, default_source, settings, local_only)
                && epd4(&eval.fen) == epd4(&fens[i])
            {
                let mut cloned = eval.clone();
                cloned.fen = fens[i].clone();
                slot_sources[i] = Some(effective_eval_source(cloned.source, default_source));
                merged[i] = Some(cloned);
            }
        }
        return;
    }

    let mut by_epd: std::collections::HashMap<String, PositionEval> =
        std::collections::HashMap::with_capacity(source.len());
    for eval in source {
        if eval.lines.is_empty() || !eval_allowed(eval.source, default_source, settings, local_only)
        {
            continue;
        }
        let key = epd4(&eval.fen);
        if by_epd
            .get(&key)
            .is_none_or(|existing| eval.depth >= existing.depth)
        {
            by_epd.insert(key, eval.clone());
        }
    }
    for (i, (slot, src_slot)) in merged.iter_mut().zip(slot_sources).enumerate() {
        if slot.is_some() {
            continue;
        }
        if let Some(found) = by_epd.get(&epd4(&fens[i])) {
            let mut cloned = found.clone();
            cloned.fen = fens[i].clone();
            *src_slot = Some(effective_eval_source(cloned.source, default_source));
            *slot = Some(cloned);
        }
    }
}

fn fill_seed_cloud_slots(
    merged: &mut [Option<PositionEval>],
    slot_sources: &mut [Option<EvalBackend>],
    fens: &[String],
    cloud: &[(PositionEval, EvalBackend)],
) {
    let mut by_epd: std::collections::HashMap<String, (PositionEval, EvalBackend)> =
        std::collections::HashMap::with_capacity(cloud.len());
    for (eval, backend) in cloud {
        if eval.lines.is_empty() {
            continue;
        }
        by_epd
            .entry(epd4(&eval.fen))
            .or_insert_with(|| (eval.clone(), *backend));
    }
    for (i, (slot, src_slot)) in merged.iter_mut().zip(slot_sources).enumerate() {
        if slot.is_some() {
            continue;
        }
        if let Some((found, backend)) = by_epd.get(&epd4(&fens[i])) {
            let mut cloned = found.clone();
            cloned.fen = fens[i].clone();
            *src_slot = Some(*backend);
            *slot = Some(cloned);
        }
    }
}

fn build_seed_grades(
    game: &Game,
    fens: &[String],
    merged: &[Option<PositionEval>],
    plies: &BTreeMap<u16, openply_core::PlyAnalysis>,
    openings: &[Option<Opening>],
    voice: CoachVoice,
) -> BTreeMap<u16, BranchGrade> {
    let mut grades = BTreeMap::new();
    if plies.is_empty() {
        return grades;
    }

    let book = OpeningBook::bundled();
    let empty_eval = |fen: &str| PositionEval {
        fen: fen.to_string(),
        depth: 0,
        lines: Vec::new(),
        source: None,
    };
    let seed_profile = EngineProfile {
        id: "review-seed".to_string(),
        version: "local".to_string(),
        weights_hash: String::new(),
        backend: EvalBackend::Desktop,
        threads: 2,
        hash_mb: 512,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 2,
    };
    let empty_accuracy = |method| AccuracyReport {
        method,
        white: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
        black: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
    };

    // Group contiguous graded plies so `coach_notes_with_evals` aligns 1-to-1 with `moves` and
    // `evals.positions` without misindexing across sparse gaps.
    let mut runs: Vec<(usize, Vec<openply_core::PlyAnalysis>)> = Vec::new();
    for (&ply, analysis) in plies {
        let Some(idx) = usize::from(ply).checked_sub(1) else {
            continue;
        };
        if idx >= game.moves.len() {
            continue;
        }
        if let Some((start_idx, list)) = runs.last_mut()
            && *start_idx + list.len() == idx
        {
            list.push(analysis.clone());
        } else {
            runs.push((idx, vec![analysis.clone()]));
        }
    }

    for (start_idx, run_plies) in runs {
        let end_idx = start_idx + run_plies.len();
        let shift = u16::try_from(start_idx).unwrap_or(u16::MAX);
        let original_plies = run_plies;
        let mut local_plies = original_plies.clone();
        let mut run_game = game.clone();
        run_game.initial_fen = fens
            .get(start_idx)
            .cloned()
            .unwrap_or_else(|| game.initial_fen.clone());
        run_game.moves = game.moves[start_idx..end_idx]
            .iter()
            .enumerate()
            .map(|(offset, mv)| {
                let mut record = mv.clone();
                if start_idx > 0 {
                    record.ply = u16::try_from(offset + 1).unwrap_or(u16::MAX);
                }
                if record.fen_after.trim().is_empty()
                    && let Some(fen) = fens.get(start_idx + offset + 1)
                {
                    record.fen_after = fen.clone();
                }
                record
            })
            .collect();
        if start_idx > 0 {
            for (offset, ply_item) in local_plies.iter_mut().enumerate() {
                ply_item.ply = u16::try_from(offset + 1).unwrap_or(u16::MAX);
            }
        }

        let run_evals = GameEvals {
            game_id: game.id.clone(),
            profile: seed_profile.clone(),
            positions: (start_idx..=end_idx)
                .map(|i| {
                    merged
                        .get(i)
                        .and_then(|slot| slot.clone())
                        .unwrap_or_else(|| {
                            empty_eval(fens.get(i).map(String::as_str).unwrap_or(""))
                        })
                })
                .collect(),
        };
        let run_analysis = GameAnalysis {
            game_id: game.id.clone(),
            profile: seed_profile.clone(),
            grading: grade_context(game),
            status: AnalysisStatus::Partial,
            depth: 0,
            plies: local_plies,
            accuracy: empty_accuracy(AccuracyMethod::Lichess),
            alt_accuracy: empty_accuracy(AccuracyMethod::ChessComStyle),
            ratings: GameRatings {
                white: game.white.rating,
                black: game.black.rating,
                method: "acpl-exp-anchored-v1".to_string(),
            },
            phase_starts: [None, None],
            created_at: 0,
        };
        let notes = coach_notes_with_evals(&run_game, &run_analysis, Some(&run_evals), voice);
        for (ply_analysis, mut note) in original_plies.into_iter().zip(notes) {
            if start_idx > 0 {
                note.ply = ply_analysis.ply;
                for reply in &mut note.replies {
                    shift_reply_plies(reply, shift);
                }
            }
            let p = usize::from(ply_analysis.ply);
            let opening = openings.iter().take(p + 1).rev().flatten().next().cloned();
            let in_book = fens
                .get(p.saturating_sub(1))
                .is_some_and(|b| book.grades_as_book(b))
                && fens.get(p).is_some_and(|a| book.grades_as_book(a));
            let is_last_book = ply_analysis.class == MoveClass::Book
                && in_book
                && (p == game.moves.len()
                    || fens
                        .get(p + 1)
                        .is_none_or(|next| !book.grades_as_book(next)));
            grades.insert(
                ply_analysis.ply,
                BranchGrade {
                    analysis: ply_analysis,
                    note: Some(note),
                    opening,
                    is_last_book,
                },
            );
        }
    }

    grades
}

fn shift_reply_plies(reply: &mut openply_coach::CoachReply, shift: u16) {
    if let Some(about) = reply.about.as_mut() {
        about.ply = about.ply.saturating_add(shift);
    }
    for next in &mut reply.next {
        shift_reply_plies(next, shift);
    }
}

fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use crate::engine::PositionAnalyser;
    use crate::queue::{AnalyseRequest, BoxFuture, EventSink, Runner};
    use crate::settings::ThemeName;
    use crate::testing;
    use openply_core::{
        AccuracyMethod, GameEvals, Line, MoveClass, MoveRecord, PositionEval, START_FEN, Score,
    };
    use openply_engine::EngineError;
    use openply_engine::analyze::Progress;
    use openply_link::manifest::{MemoryRegistry, Platform as OsLayout};
    use tokio::sync::{mpsc, watch};

    #[tokio::test]
    async fn live_search_owns_the_board_before_launch_validation() {
        let (_dir, backend) = backend();
        let mut first = std::pin::pin!(backend.run_live_search(1, std::future::pending()));
        let mut second = std::pin::pin!(backend.run_live_search(2, std::future::pending()));
        let mut reload = std::pin::pin!(backend.run_live_search(2, std::future::pending()));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert!(reload.as_mut().poll(&mut cx).is_pending());
        first.await.unwrap();
        second.await.unwrap();
        assert_eq!(backend.live_search.borrow().as_deref(), Some(&2));
        backend.stop_infinite(2);
        reload.await.unwrap();
    }

    /// A runner that never analyses: the command tests do not need an engine.
    struct IdleRunner;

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
    struct ScriptedPositions {
        calls: Mutex<Vec<(String, u16)>>,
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
                })
            })
        }
    }

    struct Silent;

    impl EventSink for Silent {
        fn analysis_progress(&self, _progress: &crate::queue::AnalysisProgress) {}
    }

    fn backend_at(path: &Path) -> Backend {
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

    fn backend() -> (tempfile::TempDir, Backend) {
        let dir = tempfile::tempdir().unwrap();
        let backend = backend_at(&archive_in(dir.path()));
        (dir, backend)
    }

    /// The archive file [`backend`] creates inside its temp dir.
    fn archive_in(dir: &Path) -> PathBuf {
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

    #[tokio::test]
    async fn saving_settings_leaves_the_async_thread_free() {
        let (_dir, backend) = backend();
        let backend = Arc::new(backend);
        let settings = Settings {
            cloud_evals: Some(true),
            ..backend.get_settings()
        };
        let saved = stays_responsive(&backend, backend.set_settings_from_webview(settings, None))
            .await
            .unwrap();
        assert_eq!(saved.cloud_evals, Some(true));
    }

    #[tokio::test]
    async fn synced_batches_are_stored_off_the_async_thread_and_counted() {
        let (_dir, backend) = backend();
        let backend = Arc::new(backend);
        let (batches, stored) = backend.store_sync_batches("Me", SyncOutcome::default());
        let first = testing::game();
        let mut second = first.clone();
        second.id = GameId("chesscom:another".into());
        second.external_id = None;
        second.url = None;
        second.alternate_ids = Vec::new();
        let (outcome, failed) = stays_responsive(&backend, async {
            batches.send(vec![first]).unwrap();
            batches.send(vec![second]).unwrap();
            drop(batches);
            stored.await.unwrap()
        })
        .await;
        assert_eq!(failed, 0);
        assert_eq!(outcome.fetched, 2);
    }

    #[test]
    fn two_saves_at_once_keep_both_changes() {
        let (_dir, backend) = backend();
        for round in 0..40 {
            let on = Some(round % 2 == 0);
            let start = std::sync::Barrier::new(2);
            let save = |change: fn(&mut Settings, Option<bool>)| {
                // Fields left out mean "unchanged".
                let mut settings = Settings {
                    cloud_evals: None,
                    opening_wikibooks: None,
                    ..Settings::default()
                };
                change(&mut settings, on);
                start.wait();
                backend.set_settings(settings, None).unwrap();
            };
            std::thread::scope(|scope| {
                scope.spawn(|| save(|settings, on| settings.cloud_evals = on));
                scope.spawn(|| save(|settings, on| settings.opening_wikibooks = on));
            });
            let stored = backend.get_settings();
            assert_eq!(stored.cloud_evals, on, "round {round}");
            assert_eq!(stored.opening_wikibooks, on, "round {round}");
        }
    }

    #[test]
    fn a_regrade_is_dropped_when_the_game_or_its_evals_changed_meanwhile() {
        let (_dir, backend, _) = with_fixture_game();
        let id = testing::game().id;
        let game = backend.get_game(id.as_str()).unwrap();
        let (evals, regraded) = backend.grade_stored_evals(&game, None).unwrap();
        assert!(backend.store_regrade(&game, &evals, &regraded));

        let mut deeper = evals.clone();
        deeper.positions[0].depth += 6;
        lock(&backend.archive).put_evals(&deeper).unwrap();
        assert!(!backend.store_regrade(&game, &evals, &regraded));
        lock(&backend.archive).put_evals(&evals).unwrap();
        assert!(backend.store_regrade(&game, &evals, &regraded));

        let shown = backend.get_editable_pgn(id.as_str()).unwrap().pgn;
        backend
            .save_game_pgn(id.as_str(), &shown, "1. e4 *")
            .unwrap();
        assert!(!backend.store_regrade(&game, &evals, &regraded));
        assert!(backend.get_analysis(id.as_str()).is_err());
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

    #[tokio::test]
    async fn comparison_requires_a_primary_engine() {
        let (_dir, backend) = backend();
        let error = backend
            .compare_engines(START_FEN, 18, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("primary engine"), "{error}");
    }

    #[tokio::test]
    async fn comparison_refuses_an_engine_path_settings_have_not_saved() {
        let (_dir, backend) = backend();
        backend
            .engine
            .choose(Some(PathBuf::from("C:/fake/engine.exe")));
        let error = backend
            .compare_engines(START_FEN, 18, Some("/bin/sh"))
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("Save this comparison engine"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn webview_settings_refuse_files_in_the_data_folder_and_non_engines() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, backend) = backend();
        let backend = Arc::new(backend);
        let downloaded = dir.path().join("data").join("lichess_db_puzzle.csv.zst");
        std::fs::write(&downloaded, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&downloaded, std::fs::Permissions::from_mode(0o755)).unwrap();
        for field in ["engine_path", "engine_compare_path"] {
            let mut settings = backend.get_settings();
            let value = Some(downloaded.to_string_lossy().into_owned());
            if field == "engine_path" {
                settings.engine_path = value;
            } else {
                settings.engine_compare_path = value;
            }
            let error = backend
                .set_settings_from_webview(settings, None)
                .await
                .unwrap_err();
            assert!(
                error.to_string().contains("data folder"),
                "{field}: {error}"
            );
        }

        // Outside the data and temp folders, but not a UCI engine: refused after the probe.
        let elsewhere = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let script = elsewhere.path().join("not-an-engine");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut settings = backend.get_settings();
        settings.engine_compare_path = Some(script.to_string_lossy().into_owned());
        let error = backend
            .set_settings_from_webview(settings, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("UCI"), "{error}");
        assert_eq!(backend.get_settings().engine_compare_path, None);

        // A real (fake) UCI engine is accepted and stored as typed.
        let engine = crate::engine_path::tests::fake_engine(elsewhere.path());
        let mut settings = backend.get_settings();
        settings.engine_compare_path = Some(engine.to_string_lossy().into_owned());
        let stored = backend
            .set_settings_from_webview(settings, None)
            .await
            .unwrap();
        assert_eq!(
            stored.engine_compare_path.as_deref(),
            Some(engine.to_string_lossy().as_ref())
        );
    }

    #[tokio::test]
    async fn webview_settings_keep_unchanged_paths_and_refuse_missing_build_folders() {
        let (dir, backend) = backend();
        let backend = Arc::new(backend);
        // Stored before checks existed (or by discovery): echoing it back is not a change.
        let mut settings = backend.get_settings();
        settings.engine_path = Some("C:/other/stockfish.exe".to_string());
        backend.set_settings(settings, None).unwrap();
        let echoed = backend.get_settings();
        backend
            .set_settings_from_webview(echoed, None)
            .await
            .unwrap();

        let mut settings = backend.get_settings();
        let missing = dir.path().join("no-such-folder");
        settings.update_build_dir = Some(missing.to_string_lossy().into_owned());
        assert!(
            backend
                .set_settings_from_webview(settings, None)
                .await
                .is_err()
        );
        assert!(!missing.exists());
    }

    #[tokio::test]
    async fn comparison_requires_a_secondary_engine_before_spawning() {
        let (_dir, backend) = backend();
        backend
            .engine
            .choose(Some(PathBuf::from("C:/fake/engine.exe")));
        let error = backend
            .compare_engines(START_FEN, 18, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("comparison engine"), "{error}");
    }

    #[test]
    fn engine_comparison_serializes_the_exact_wire_keys() {
        let eval = PositionEval {
            fen: START_FEN.to_string(),
            depth: 18,
            lines: Vec::new(),
            source: None,
        };
        let side = |path: &str, name: &str| EngineComparisonSide {
            path: path.to_string(),
            name: name.to_string(),
            eval: eval.clone(),
        };
        let comparison = EngineComparison {
            fen: START_FEN.to_string(),
            depth: 18,
            a: side("C:/Chess/stockfish.exe", "Stockfish"),
            b: side("C:/Chess/lc0.exe", "Lc0"),
        };
        let json = serde_json::to_value(comparison).unwrap();
        let mut keys = json.as_object().unwrap().keys().collect::<Vec<_>>();
        keys.sort();
        assert_eq!(keys, ["a", "b", "depth", "fen"]);
        let mut side_keys = json["a"].as_object().unwrap().keys().collect::<Vec<_>>();
        side_keys.sort();
        assert_eq!(side_keys, ["eval", "name", "path"]);
    }

    #[test]
    fn a_clock_or_rating_correction_is_regraded_without_the_engine() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        let before = backend.get_analysis(id).unwrap();

        let mut deeper = testing::analysed_fixture().1;
        deeper.profile.id = "other-profile".into();
        for position in &mut deeper.positions {
            position.depth = 40;
        }
        lock(&backend.archive).put_evals(&deeper).unwrap();

        // Same moves, a corrected rating and clock: the evaluations still hold.
        let corrected = initial
            .pgn
            .replace("1. f3", "1. f3 { [%clk 0:02:58] }")
            .replacen("[Event", "[BlackElo \"2222\"]\n[Event", 1);
        let saved = backend.save_game_pgn(id, &initial.pgn, &corrected).unwrap();
        assert!(saved.analysis_regraded, "{saved:?}");
        assert!(!saved.analysis_invalidated);
        assert_eq!(saved.preserved_plies, 4);
        let after = backend.get_analysis(id).unwrap();
        assert_eq!(after.profile.id, before.profile.id);
        assert_eq!(after.grading.black_rating, Some(2222));
        assert_ne!(after.grading.black_rating, before.grading.black_rating);
        assert_eq!(after.plies.len(), before.plies.len());
    }

    #[test]
    fn the_editable_pgn_of_a_screenshot_game_keeps_its_mark() {
        const MARK: &str = "[OpenPlyLocalOnly \"1\"]";
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.get_editable_pgn(id).unwrap().pgn.contains(MARK));
        {
            // A marked copy of the game arrives, but the stored text stays without the header.
            let archive = lock(&backend.archive);
            let marked = Game {
                pgn: mark_pgn_local_only(&game.pgn),
                ..game.clone()
            };
            archive.upsert_game(&marked).unwrap();
            let stored = archive.get_game(&game.id).unwrap().unwrap();
            assert!(!stored.pgn.contains(MARK));
        }

        let shown = backend.get_editable_pgn(id).unwrap();
        assert!(shown.pgn.contains(MARK), "{}", shown.pgn);
        // Deleting the header does not lift the restriction, and editing goes on working.
        let bare = game.pgn.replace("Qh4#", "Qh4# {Checkmate}");
        let saved = backend.save_game_pgn(id, &shown.pgn, &bare).unwrap();
        assert!(saved.original_pgn.unwrap().contains(MARK));
        let again = bare.replace("Checkmate", "Mate");
        backend.save_game_pgn(id, &bare, &again).unwrap();
        let shown = backend.get_editable_pgn(id).unwrap();
        assert!(shown.pgn.contains(MARK) && shown.pgn.contains("Mate"));
        assert!(shown.original_pgn.unwrap().contains(MARK));
    }

    #[test]
    fn a_late_move_correction_reports_the_kept_prefix() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        let corrected = initial.pgn.replace("Qh4# 0-1", "d6 *");
        let saved = backend.save_game_pgn(id, &initial.pgn, &corrected).unwrap();
        assert!(saved.analysis_invalidated);
        assert!(!saved.analysis_regraded);
        assert_eq!(saved.preserved_plies, 3);
        assert!(backend.get_analysis(id).is_err());
        let archive = lock(&backend.archive);
        assert!(!archive.get_retained_evals(&game.id).unwrap().is_empty());
    }

    #[test]
    fn editing_an_archived_pgn_conflicts_with_stale_edits_and_queued_analysis() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        assert_eq!(initial.pgn, game.pgn);
        assert!(initial.original_pgn.is_none());

        let annotated = initial.pgn.replace("Qh4#", "Qh4# {Checkmate}");
        let saved = backend.save_game_pgn(id, &initial.pgn, &annotated).unwrap();
        assert!(!saved.analysis_invalidated);
        assert_eq!(saved.original_pgn.as_deref(), Some(initial.pgn.as_str()));
        assert!(backend.get_analysis(id).is_ok());
        assert!(backend.save_game_pgn(id, &initial.pgn, "1. e4 *").is_err());

        backend.request_analysis(id, None).unwrap();
        assert!(backend.save_game_pgn(id, &annotated, "1. e4 *").is_err());
        assert!(backend.cancel_analysis(id));
        let changed = backend.save_game_pgn(id, &annotated, "1. e4 *").unwrap();
        assert!(changed.analysis_invalidated);
        assert_eq!(
            backend.get_editable_pgn(id).unwrap().original_pgn,
            Some(initial.pgn)
        );
        assert_eq!(backend.get_game(id).unwrap().moves.len(), 1);
        assert!(backend.analysis_status(id).is_none());
    }

    #[test]
    fn a_branch_move_uses_the_same_brilliant_rules_as_the_review() {
        #[derive(serde::Deserialize)]
        struct Case {
            game: Game,
            evals: GameEvals,
        }
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../spec/grading/chesscom-reference-games.json"
        ))
        .unwrap();
        let case: Case = serde_json::from_value(fixture["cases"][0].clone()).unwrap();
        let (_dir, backend) = backend();
        lock(&backend.archive).upsert_game(&case.game).unwrap();
        // Grading-14's declined-decoy guard keeps Bxf7+ Best rather than Brilliant:
        // Black declines with Ke7 and allows an immediate Qxd8+. A non-Brilliant
        // alternative has no `best_class`; playing the branch must report Best too.
        let review = testing::grade(&case.game, &case.evals);
        let played = &review.plies[14];
        assert_eq!(played.san, "Qxd8+");
        assert_eq!(played.class, openply_core::MoveClass::Miss);
        assert_eq!(played.best_class, None);
        let before = case.evals.positions[14].clone();
        let best = before.lines.first().unwrap();
        assert_eq!(best.uci, "c4f7");
        // Evaluate the position after the branch move, from the new side to move: the negated
        // score of Stockfish's own Bxf7+ line, with the PV that follows it.
        let position = <shakmaty::Chess as shakmaty::FromSetup>::from_setup(
            shakmaty::fen::Fen::from_ascii(before.fen.as_bytes())
                .unwrap()
                .into_setup(),
            shakmaty::CastlingMode::Standard,
        )
        .unwrap();
        let mv = shakmaty::uci::UciMove::from_ascii(b"c4f7")
            .unwrap()
            .to_move(&position)
            .unwrap();
        let after_position = shakmaty::Position::play(position, mv).unwrap();
        let after = openply_core::PositionEval {
            fen: shakmaty::fen::Fen::from_position(&after_position, shakmaty::EnPassantMode::Legal)
                .to_string(),
            depth: before.depth,
            source: before.source,
            lines: vec![openply_core::Line {
                uci: best.pv[1].clone(),
                score: best.score.negate(),
                pv: best.pv[1..].to_vec(),
                depth: before.depth,
                nodes: None,
            }],
        };
        let result = backend
            .grade_branch_move(
                case.game.id.as_str(),
                before.fen.clone(),
                "c4f7".to_string(),
                "Bxf7+".to_string(),
                before,
                after,
                None,
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(result.analysis.class, openply_core::MoveClass::Best);
        assert!(
            result.note.is_some(),
            "the coach must explain the branch move"
        );
        assert!(result.opening.is_none());
        assert!(!result.is_last_book);
    }

    #[test]
    fn branch_grade_with_matched_ply_preserves_opening_last_book_clocks_multipv_and_ply() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Opening Test\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[TimeControl \"180+0\"]\n\n\
                   1. e4 {[%clk 0:03:00]} e5 {[%clk 0:02:59]} 2. h4 {[%clk 0:02:50]} *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();
        let fens = openply_engine::analyze::game_positions(&game).unwrap();

        let mk_eval = |fen: &str, ucis: &[&str]| PositionEval {
            fen: fen.to_string(),
            depth: 20,
            source: Some(openply_core::Backend::Cloud),
            lines: ucis
                .iter()
                .enumerate()
                .map(|(i, u)| Line {
                    uci: (*u).to_string(),
                    score: Score::Cp(25 - i as i32 * 10),
                    pv: vec![(*u).to_string()],
                    depth: 20,
                    nodes: None,
                })
                .collect(),
        };

        // Ply 1 (1. e4): book move, not the last book move because 1...e5 is also book.
        let g1 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[0].clone(),
                "e2e4".to_string(),
                "e4".to_string(),
                mk_eval(&fens[0], &["e2e4", "d2d4"]),
                mk_eval(&fens[1], &["e7e5", "c7c5"]),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g1.analysis.ply, 1);
        assert_eq!(g1.analysis.class, MoveClass::Book);
        assert!(!g1.is_last_book);
        assert!(g1.opening.is_some());
        assert_eq!(g1.note.as_ref().unwrap().ply, 1);

        // Ply 2 (1...e5): last book move because 2. h4 leaves grades_as_book.
        let g2 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[1].clone(),
                "e7e5".to_string(),
                "e5".to_string(),
                mk_eval(&fens[1], &["e7e5", "c7c5"]),
                mk_eval(&fens[2], &["g1f3", "f1c4"]),
                Some(2),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g2.analysis.ply, 2);
        assert_eq!(g2.analysis.class, MoveClass::Book);
        assert!(g2.is_last_book);
        assert!(g2.opening.is_some());
        assert_eq!(g2.note.as_ref().unwrap().ply, 2);
        let g2_json = serde_json::to_value(&g2).unwrap();
        assert_eq!(g2_json["is_last_book"], true);
        assert!(g2_json.get("isLastBook").is_none());
        assert!(g2_json["opening"].is_object());

        // Ply 3 (2. h4): non-book move; derived think_ms (180_000 - 170_000 = 10_000) & MultiPV replies.
        let g3 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[2].clone(),
                "h2h4".to_string(),
                "h4".to_string(),
                mk_eval(&fens[2], &["g1f3", "f1c4", "d2d4"]),
                mk_eval(&fens[3], &["d7d5", "g8f6"]),
                Some(3),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g3.analysis.ply, 3);
        assert_ne!(g3.analysis.class, MoveClass::Book);
        assert!(!g3.is_last_book);
        assert_eq!(g3.analysis.think_ms, Some(10_000));
        let note3 = g3.note.as_ref().unwrap();
        assert_eq!(note3.ply, 3);
        assert!(
            !note3.replies.is_empty(),
            "MultiPV replies should be populated via coach_notes_with_evals"
        );

        // Unnamed master-book position: is_last_book uses grades_as_book, not opening_history[p].is_some().
        let master_fen = "1r1qkb1r/p2bpppp/2n2n2/3p4/3P4/2N1P3/PP3PPP/R1BQKBNR b KQk - 0 7";
        let master_pgn = format!(
            "[Event \"Master Book\"]\n[SetUp \"1\"]\n[FEN \"{master_fen}\"]\n\n7... e5 8. h4 *\n"
        );
        let master_game = openply_import::pgn::parse_pgn(&master_pgn, None, 10)
            .remove(0)
            .expect("master PGN parses");
        lock(&backend.archive).upsert_game(&master_game).unwrap();
        let master_fens = openply_engine::analyze::game_positions(&master_game).unwrap();
        let book = openply_analysis::book::OpeningBook::bundled();
        assert!(book.grades_as_book(&master_fens[0]));
        assert!(book.grades_as_book(&master_fens[1]));
        assert!(!book.grades_as_book(&master_fens[2]));
        assert!(book.at(&master_fens[1]).is_none());

        let gm = backend
            .grade_branch_move(
                master_game.id.as_str(),
                master_fens[0].clone(),
                "e7e5".to_string(),
                "e5".to_string(),
                mk_eval(&master_fens[0], &["e7e5", "e7e6"]),
                mk_eval(&master_fens[1], &["d4e5", "g1f3"]),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(gm.analysis.class, MoveClass::Book);
        assert!(gm.is_last_book);
        assert!(gm.opening.is_none());
    }

    #[test]
    fn branch_grade_with_mismatched_ply_falls_back_to_single_move() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Fallback Test\"]\n\n1. e4 e5 2. Nf3 Nc6 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();
        let fens = openply_engine::analyze::game_positions(&game).unwrap();

        let mk_eval = |fen: &str, uci: &str| PositionEval {
            fen: fen.to_string(),
            depth: 18,
            source: None,
            lines: vec![Line {
                uci: uci.to_string(),
                score: Score::Cp(20),
                pv: vec![uci.to_string()],
                depth: 18,
                nodes: None,
            }],
        };

        // Explore transposition: ply=1 is passed, but fen_before is actually ply 3's position!
        let transposed = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[2].clone(),
                "f1b5".to_string(),
                "Bb5".to_string(),
                mk_eval(&fens[2], "f1b5"),
                mk_eval(&fens[3], "a7a6"),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(transposed.analysis.ply, 1);
        assert_eq!(transposed.note.as_ref().unwrap().ply, 1);
        assert!(transposed.opening.is_none());
        assert!(!transposed.is_last_book);

        // Same fen_before at ply=2, but different UCI move than mainline (1...c5 instead of 1...e5).
        let alt_move = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[1].clone(),
                "c7c5".to_string(),
                "c5".to_string(),
                mk_eval(&fens[1], "c7c5"),
                mk_eval(
                    "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2",
                    "g1f3",
                ),
                Some(2),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(alt_move.analysis.ply, 1);
        assert_eq!(alt_move.note.as_ref().unwrap().ply, 1);
        assert!(alt_move.opening.is_none());
        assert!(!alt_move.is_last_book);
    }

    #[test]
    fn an_analysis_graded_under_older_rules_is_regraded_from_its_evals_on_read() {
        let (_dir, backend, game) = with_fixture_game();
        // Pretend the stored analysis predates the current grading rules.
        {
            let archive = lock(&backend.archive);
            let mut stale = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stale.grading.rules_version = "openply-grading-1".to_string();
            archive.put_analysis(&stale).unwrap();
        }
        let bundle = backend.get_bundle(game.id.as_str()).unwrap();
        assert_eq!(bundle.analysis.grading.rules_version, RULES_VERSION);
        // Kept, so the next read (and the library) sees the new grades without regrading again.
        let stored = lock(&backend.archive)
            .get_analysis(&game.id, None)
            .unwrap()
            .unwrap();
        assert_eq!(stored.grading.rules_version, RULES_VERSION);
        assert_eq!(stored.plies.len(), bundle.analysis.plies.len());
        assert_eq!(stored.depth, bundle.analysis.depth);
        assert_eq!(stored.status, bundle.analysis.status);
    }

    #[test]
    fn stale_games_are_reported_regraded_in_batches_and_the_notice_is_remembered() {
        let (_dir, backend, game) = with_fixture_game();
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
        {
            let archive = lock(&backend.archive);
            let mut stale = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stale.grading.rules_version = "openply-grading-13".to_string();
            stale.plies[0].class = openply_core::MoveClass::Brilliant;
            archive.put_analysis(&stale).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!(status.stale_count, 1);
        assert_eq!(status.regradable_count, 1);
        assert!(!status.notice_seen);
        assert_eq!(status.oldest_version.as_deref(), Some("openply-grading-13"));
        assert!(!status.notes.is_empty());

        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.remaining), (1, 0));
        assert_eq!(report.changed_plies, 1);
        assert_eq!(report.class_deltas.get("brilliant"), Some(&-1));
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);

        backend.dismiss_grading_notice().unwrap();
        assert!(backend.grading_status().unwrap().notice_seen);
    }

    #[test]
    fn stale_games_can_be_regraded_in_multiple_batches() {
        let (_dir, backend, game) = with_fixture_game();
        let (mut other_game, mut other_evals) = testing::analysed_fixture();
        other_game.id = GameId("pgn:second-regrade-game".to_string());
        other_game.alternate_ids.clear();
        other_game.external_id = Some("second-regrade-game".to_string());
        other_game.url = None;
        other_game.started_at = game.started_at.map(|started| started + 1);
        other_evals.game_id = other_game.id.clone();
        let mut other = testing::grade(&other_game, &other_evals);
        other.grading.rules_version = "openply-grading-13".to_string();
        {
            let archive = lock(&backend.archive);
            let mut first = archive.get_analysis(&game.id, None).unwrap().unwrap();
            first.grading.rules_version = "openply-grading-13".to_string();
            archive.put_analysis(&first).unwrap();
            archive.upsert_game(&other_game).unwrap();
            archive.put_evals(&other_evals).unwrap();
            archive.put_analysis(&other).unwrap();
        }
        assert_eq!(backend.grading_status().unwrap().stale_count, 2);

        let first = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((first.updated, first.remaining), (1, 1));
        assert_eq!(backend.grading_status().unwrap().stale_count, 1);
        let second = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((second.updated, second.remaining), (1, 0));
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
    }

    #[test]
    fn a_failed_regrade_is_excluded_by_key_and_never_retried() {
        let (_dir, backend, game) = with_fixture_game();
        let (mut bad_game, mut bad_evals) = testing::analysed_fixture();
        bad_game.id = GameId("pgn:ungradeable-regrade-game".to_string());
        bad_game.alternate_ids.clear();
        bad_game.external_id = Some("ungradeable-regrade-game".to_string());
        bad_game.url = None;
        bad_game.started_at = game.started_at.map(|started| started + 1);
        bad_evals.game_id = bad_game.id.clone();
        let mut bad = testing::grade(&bad_game, &bad_evals);
        bad.grading.rules_version = "openply-grading-13".to_string();
        // `has_evals` is true, but grading cannot succeed with a position-count mismatch.
        bad_evals.positions.pop();
        {
            let archive = lock(&backend.archive);
            let mut first = archive.get_analysis(&game.id, None).unwrap().unwrap();
            first.grading.rules_version = "openply-grading-13".to_string();
            archive.put_analysis(&first).unwrap();
            archive.upsert_game(&bad_game).unwrap();
            archive.put_evals(&bad_evals).unwrap();
            archive.put_analysis(&bad).unwrap();
        }

        let failed = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((failed.updated, failed.failed, failed.remaining), (0, 1, 1));
        assert_eq!(
            failed.failed_keys,
            [(bad_game.id.0.clone(), "stockfish".to_string())]
        );
        let completed = backend.regrade_stale_games(1, &failed.failed_keys).unwrap();
        assert_eq!(
            (completed.updated, completed.failed, completed.remaining),
            (1, 0, 0)
        );
        let not_retried = backend.regrade_stale_games(1, &failed.failed_keys).unwrap();
        assert_eq!(
            (
                not_retried.updated,
                not_retried.failed,
                not_retried.remaining
            ),
            (0, 0, 0)
        );
        assert_eq!(backend.grading_status().unwrap().stale_count, 1);
    }

    #[test]
    fn a_stale_game_without_evals_is_skipped_and_does_not_loop_forever() {
        let (_dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let mut stale = testing::grade(&game, &evals);
        stale.grading.rules_version = "openply-grading-13".to_string();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            archive.put_analysis(&stale).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!((status.stale_count, status.regradable_count), (1, 0));
        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.skipped, report.failed), (0, 1, 0));
        assert_eq!(report.remaining, 0);
    }

    #[test]
    fn bulk_regrade_uses_the_stale_analysis_profile() {
        let (_dir, backend, game) = with_fixture_game();
        {
            let archive = lock(&backend.archive);
            let mut other_evals = archive.get_evals(&game.id, None).unwrap().unwrap();
            other_evals.profile.id = "other-engine".to_string();
            for position in &mut other_evals.positions {
                position.depth = 1;
            }
            let mut other = testing::grade(&game, &other_evals);
            // The stale analysis wins best-row ordering even though its own evals are shallower.
            other.depth = 99;
            other.grading.rules_version = "openply-grading-13".to_string();
            archive.put_evals(&other_evals).unwrap();
            archive.put_analysis(&other).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!((status.stale_count, status.regradable_count), (1, 1));

        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.remaining), (1, 0));
        let archive = lock(&backend.archive);
        let regraded = archive
            .get_analysis(&game.id, Some("other-engine"))
            .unwrap()
            .unwrap();
        assert_eq!(regraded.profile.id, "other-engine");
        assert_eq!(regraded.grading.rules_version, RULES_VERSION);
        drop(archive);
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
    }

    #[test]
    fn an_analysis_without_stored_evals_is_returned_as_stored() {
        let (_dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let mut stale = testing::grade(&game, &evals);
        stale.grading.rules_version = "openply-grading-1".to_string();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            // No evals stored: nothing to regrade from, so the stored grades are served.
            archive.put_analysis(&stale).unwrap();
        }
        let analysis = backend.get_analysis(game.id.as_str()).unwrap();
        assert_eq!(analysis.grading.rules_version, "openply-grading-1");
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
    fn list_games_returns_the_ui_list_shape() {
        let (_dir, backend, game) = with_fixture_game();
        let items = backend.list_games(None).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.id, game.id.as_str());
        assert_eq!(
            item.title,
            format!("{} vs {}", testing::WHITE, testing::BLACK)
        );
        assert!(
            item.subtitle.contains("Game \u{b7} 0-1"),
            "{}",
            item.subtitle
        );
        assert!(item.analysed);
        assert!(item.accuracy.is_some());
        let json = serde_json::to_value(item).unwrap();
        assert_eq!(json["id"], game.id.as_str());
        assert_eq!(
            json["title"],
            format!("{} vs {}", testing::WHITE, testing::BLACK)
        );
    }

    #[test]
    fn list_games_filters_through_the_archive_query() {
        let (_dir, backend, game) = with_fixture_game();
        let hit = GameQuery {
            player: Some("thibault".to_string()),
            ..GameQuery::default()
        };
        assert_eq!(backend.list_games(Some(hit)).unwrap().len(), 1);
        let miss = GameQuery {
            player: Some("nobody".to_string()),
            ..GameQuery::default()
        };
        assert!(backend.list_games(Some(miss)).unwrap().is_empty());
        assert_eq!(game.white.name, testing::WHITE);
    }

    #[test]
    fn a_missing_game_is_reported_as_not_found() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.get_game("chesscom:none"),
            Err(AppError::GameNotFound(_))
        ));
        assert!(matches!(
            backend.get_bundle("chesscom:none"),
            Err(AppError::GameNotFound(_))
        ));
    }

    #[test]
    fn an_unanalysed_game_says_so_instead_of_pretending() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
        }
        assert!(matches!(
            backend.get_analysis(game.id.as_str()),
            Err(AppError::NotAnalysed(_))
        ));
        assert!(matches!(
            backend.get_bundle(game.id.as_str()),
            Err(AppError::NotAnalysed(_))
        ));
        assert!(backend.get_game(game.id.as_str()).is_ok());
        assert!(!backend.list_games(None).unwrap()[0].analysed);
    }

    #[test]
    fn shield_uses_the_owned_mistake_and_the_reviews_coach_note() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let mut analysis = backend.get_analysis(id).unwrap();
        let ply = &mut analysis.plies[2];
        ply.class = openply_core::MoveClass::Blunder;
        ply.ep_loss = 0.4;
        ply.best_uci = Some("e2e4".into());
        ply.best_pv = vec!["e2e4".into()];
        lock(&backend.archive).put_analysis(&analysis).unwrap();

        let drills = backend.blunder_shield(1, CoachLanguage::En).unwrap();
        assert_eq!(drills.len(), 1);
        assert_eq!(drills[0].game_id, id);
        assert_eq!(drills[0].ply, 3);
        assert_eq!(drills[0].trap, "g2g4");
        assert_eq!(drills[0].safe, "e2e4");
        assert_eq!(drills[0].refutation, ["d8h4"]);
        assert_eq!(drills[0].note, backend.get_bundle(id).unwrap().coach[2]);

        backend
            .set_game_owner_override(id, Some(OwnerSide::Black))
            .unwrap();
        assert!(
            backend
                .blunder_shield(100, CoachLanguage::En)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn training_commands_round_trip_through_tauri_and_survive_a_restart() {
        use crate::ipc;
        use serde_json::{Value, json};
        use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};

        let (dir, backend) = backend();
        let app = mock_builder()
            .manage(Arc::new(backend))
            .invoke_handler(tauri::generate_handler![
                ipc::woodpecker_sets,
                ipc::create_woodpecker,
                ipc::save_woodpecker,
                ipc::rename_woodpecker,
                ipc::delete_woodpecker,
                ipc::blunder_shield,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let local = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let invoke = |cmd: &str, body: Value| {
            get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: local.parse().unwrap(),
                    body: body.into(),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .map(|body| body.deserialize::<Value>().unwrap())
        };
        assert_eq!(
            invoke("blunder_shield", json!({"limit": 1})).unwrap(),
            json!([])
        );
        let set = invoke("create_woodpecker", json!({"options": {
            "source": "lichess", "size": 25, "themes": [], "min_rating": null, "max_rating": null
        }})).unwrap();
        let progress = json!({"progress": {
            "set_id": set["id"], "cycle": 1, "slot": 0, "elapsed_ms": 4500, "step": 0, "solved": false
        }});
        let saved = invoke("save_woodpecker", progress.clone()).unwrap();
        assert!(invoke("save_woodpecker", progress).is_err());
        assert_eq!(invoke("woodpecker_sets", json!({})).unwrap()[0], saved);
        let reopened = backend_at(&archive_in(dir.path()));
        let resumed = reopened.woodpecker_sets().unwrap().remove(0);
        assert_eq!(resumed.id, set["id"]);
        assert_eq!(resumed.puzzle.id, saved["puzzle"]["id"]);
        assert_eq!(resumed.cycles[0].elapsed_ms, 4500);
        assert_eq!(resumed.cycles[0].completed, 1);
        assert_eq!(resumed.cycles[0].solved, 0);
        let renamed = invoke(
            "rename_woodpecker",
            json!({"id": set["id"], "name": "Daily tactics"}),
        )
        .unwrap();
        assert_eq!(renamed["options"]["name"], "Daily tactics");
        assert!(invoke("rename_woodpecker", json!({"id": set["id"], "name": "  "})).is_err());
        assert_eq!(
            invoke("delete_woodpecker", json!({"id": set["id"]})).unwrap(),
            json!(true)
        );
        assert!(reopened.woodpecker_sets().unwrap().is_empty());
        assert!(reopened.puzzle_counts().unwrap().total > 0);
        drop(window);
        drop(app);
    }

    #[test]
    fn the_bundle_round_trips_all_five_parts() {
        let (_dir, backend, game) = with_fixture_game();
        let bundle = backend.get_bundle(game.id.as_str()).unwrap();
        assert_eq!(bundle.game.id, game.id);
        assert_eq!(bundle.analysis.plies.len(), game.moves.len());
        assert_eq!(bundle.coach.len(), game.moves.len());
        assert!(!bundle.summary_line.is_empty());
        assert_eq!(bundle.positions.len(), game.moves.len());
    }

    #[test]
    fn the_individual_reads_agree_with_the_bundle() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let bundle = backend.get_bundle(id).unwrap();
        assert_eq!(backend.get_game(id).unwrap(), bundle.game);
        assert_eq!(backend.get_analysis(id).unwrap(), bundle.analysis);
    }

    #[test]
    fn per_game_owner_override_and_coach_addressing_shape_the_review_bundle() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();

        // Fixture links White as owner, so default bundle has user_color = Some(White).
        let default_bundle = backend.get_bundle(id).unwrap();
        assert_eq!(
            default_bundle.game.user_color,
            Some(openply_core::Color::White)
        );

        // Session-only override changes the bundle without mutating the archive.
        let session_bundle = backend
            .get_bundle_with_owner(id, Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(
            session_bundle.game.user_color,
            Some(openply_core::Color::Black)
        );
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::White)
        );

        // Persisted per-game override updates the archive and list_games.
        let effective = backend
            .set_game_owner_override(id, Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(effective, OwnerSide::Black);
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::Black)
        );

        // Clearing override falls back to linked account ownership (White).
        let cleared = backend.set_game_owner_override(id, None).unwrap();
        assert_eq!(cleared, OwnerSide::White);
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::White)
        );

        // Coach addressing setting flows into bundle coach notes.
        let mut settings = backend.get_settings();
        settings.coach_addressing = openply_coach::CoachAddressing::Colors;
        backend.set_settings(settings, None).unwrap();
        let colors_bundle = backend.get_bundle(id).unwrap();
        let notes_text: String = colors_bundle
            .coach
            .iter()
            .flat_map(|note| note.why.iter())
            .filter_map(|span| match span {
                openply_coach::Span::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !notes_text.to_lowercase().contains("your opponent"),
            "colors mode must not use 'your opponent': {notes_text}"
        );

        // So do the personality and the amount of detail.
        let mut settings = backend.get_settings();
        settings.coach_persona = openply_coach::CoachPersona::Mentor;
        settings.coach_detail = openply_coach::CoachDetail::Detailed;
        backend.set_settings(settings, None).unwrap();
        let mentor = backend.get_bundle(id).unwrap();
        assert_ne!(mentor.coach, colors_bundle.coach);
        assert_ne!(mentor.summary_line, colors_bundle.summary_line);
    }

    #[test]
    fn the_page_chooses_the_language_and_the_facts_for_a_model_stay_english() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let english = backend.get_bundle(id).unwrap();
        let everything = |bundle: &ReviewBundle| {
            serde_json::to_string(&(&bundle.coach, &bundle.summary_line, &bundle.talk)).unwrap()
        };
        for language in [CoachLanguage::Es, CoachLanguage::De] {
            let bundle = backend.get_bundle_in(id, None, language).unwrap();
            assert_ne!(everything(&bundle), everything(&english));
            assert_eq!(bundle.coach.len(), english.coach.len());
            for (ours, theirs) in bundle.coach.iter().zip(&english.coach) {
                assert_eq!(ours.arrows, theirs.arrows);
                assert_eq!(ours.class, theirs.class);
            }
            assert_eq!(bundle.analysis, english.analysis);
        }
        // The page asks each time and nothing is kept, so what Ask Coach reads does not change.
        assert_eq!(
            everything(&backend.get_bundle(id).unwrap()),
            everything(&english)
        );
        assert_eq!(
            backend.get_settings().coach_voice().language,
            CoachLanguage::En
        );
    }

    #[test]
    fn settings_are_read_from_the_archive_and_written_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        let mut settings = {
            let backend = backend_at(&path);
            let settings = backend.get_settings();
            assert_eq!(settings.accuracy_method, AccuracyMethod::Lichess);
            settings
        };
        settings.accuracy_method = AccuracyMethod::ChessComStyle;
        settings
            .class_labels
            .insert(MoveClass::Blunder, "Clown".into());
        settings.theme = ThemeName::Light;
        {
            let backend = backend_at(&path);
            backend.set_settings(settings, None).unwrap();
        }

        // A fresh backend on the same file sees every stored value.
        let reopened = backend_at(&path).get_settings();
        assert_eq!(reopened.accuracy_method, AccuracyMethod::ChessComStyle);
        assert_eq!(reopened.theme, ThemeName::Light);
        assert_eq!(
            reopened
                .class_labels
                .get(&MoveClass::Blunder)
                .map(String::as_str),
            Some("Clown")
        );
    }

    #[test]
    fn saving_an_older_settings_payload_preserves_the_cloud_switches() {
        let (_dir, backend) = backend();
        let mut enabled = backend.get_settings();
        enabled.cloud_evals = Some(true);
        enabled.cloud_import_evals = Some(true);
        backend.set_settings(enabled, None).unwrap();

        let mut older_payload = backend.get_settings();
        older_payload.cloud_evals = None;
        older_payload.cloud_import_evals = None;
        older_payload.voice = true;
        let saved = backend.set_settings(older_payload, None).unwrap();
        assert!(saved.cloud_evals_enabled());
        assert!(saved.cloud_import_evals_enabled());
        assert!(saved.voice);
        assert!(backend.get_settings().cloud_evals_enabled());
        assert!(backend.get_settings().cloud_import_evals_enabled());
    }

    #[test]
    fn turning_sealed_live_on_without_acknowledging_is_refused() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        match backend.set_settings(settings.clone(), None) {
            Err(AppError::Settings(message)) => {
                assert!(message.contains("acknowledged_warning"), "{message}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert!(
            !backend.get_settings().sealed_live_enabled(),
            "the stored value did not change"
        );

        let saved = backend.set_settings(settings, Some(true)).unwrap();
        assert!(saved.sealed_live_enabled());
        assert!(backend.get_sealed_live_warning().enabled);
    }

    #[test]
    fn saving_other_settings_is_not_blocked_while_sealed_live_is_on() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();

        // A later save that round-trips the toggle must not need the acknowledgement again.
        let mut later = backend.get_settings();
        later.theme = ThemeName::Light;
        let saved = backend.set_settings(later, None).unwrap();
        assert_eq!(saved.theme, ThemeName::Light);
        assert!(saved.sealed_live_enabled(), "the toggle stays on");
    }

    #[test]
    fn turning_sealed_live_off_never_needs_the_acknowledgement() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();
        let mut off = backend.get_settings();
        off.sealed_live = Some(false);
        assert!(
            !backend
                .set_settings(off, None)
                .unwrap()
                .sealed_live_enabled()
        );
    }

    #[test]
    fn the_warning_command_carries_the_policy_text_and_the_key() {
        let (_dir, backend) = backend();
        let payload = backend.get_sealed_live_warning();
        assert!(!payload.enabled);
        assert_eq!(payload.key, "link.sealed_live");
        assert!(payload.warning.contains("Do not use chess engines"));
        assert_eq!(payload.warning, backend.sealed_live_warning_text());
    }

    #[test]
    fn a_settings_payload_without_the_toggle_leaves_it_alone() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();

        let mut without = backend.get_settings();
        without.sealed_live = None;
        without.voice = true;
        let saved = backend.set_settings(without, None).unwrap();
        assert!(saved.sealed_live_enabled(), "absent means unchanged");
        assert!(saved.voice);
    }

    #[test]
    fn import_accounts_for_parsed_games_without_the_parser() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let outcome = backend.store_parsed(vec![
            Ok(game.clone()),
            Ok(game.clone()),
            Err(ImportError::Format("not a game".to_string())),
        ]);
        assert_eq!(outcome.parsed, 3);
        assert_eq!(outcome.inserted, 1);
        assert_eq!(outcome.duplicates, 1);
        assert_eq!(outcome.updated, 0);
        assert_eq!(outcome.errors.len(), 1);
        assert_eq!(outcome.game_id.as_deref(), Some(game.id.as_str()));
        assert_eq!(backend.list_games(None).unwrap().len(), 1);

        // A copy known under another id names the game that is in the archive.
        let mut copy = game.clone();
        copy.id = GameId("pgn:another-copy".into());
        copy.alternate_ids = vec![game.id.0.clone()];
        let outcome = backend.store_parsed(vec![Ok(copy)]);
        assert_eq!(outcome.game_id.as_deref(), Some(game.id.as_str()));
    }

    #[test]
    fn syncing_a_deleted_game_is_a_successful_no_op() {
        let (_dir, backend) = backend();
        let (game, _) = testing::analysed_fixture();
        backend.store_games(std::slice::from_ref(&game));
        lock(&backend.archive)
            .delete_games(std::slice::from_ref(&game.id))
            .unwrap();
        let counts = backend.store_games(&[game]);
        assert_eq!(
            (counts.inserted, counts.duplicates, counts.failed),
            (0, 1, 0)
        );
        assert_eq!(backend.count_games(Default::default()).unwrap(), 0);
    }

    #[test]
    fn a_richer_copy_of_a_stored_game_counts_as_updated() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        backend.store_parsed(vec![Ok(game.clone())]);
        let mut richer = game.clone();
        richer.moves.truncate(2);
        richer.moves[0].clock_ms = None;
        let outcome = backend.store_parsed(vec![Ok(richer)]);
        assert_eq!(outcome.updated, 1, "{outcome:?}");
        let stored = backend.get_game(game.id.as_str()).unwrap();
        assert_eq!(stored.moves.len(), 4);
        assert_eq!(stored.pgn, game.pgn);
    }

    #[test]
    fn a_new_move_record_is_not_invented_by_the_store() {
        let (_dir, backend) = backend();
        let (mut game, _evals) = testing::analysed_fixture();
        game.moves.push(MoveRecord {
            ply: 5,
            san: "Kf2".to_string(),
            uci: "e1f2".to_string(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        });
        backend.store_parsed(vec![Ok(game.clone())]);
        let stored = backend.get_game(game.id.as_str()).unwrap();
        assert_eq!(stored.moves.len(), 5, "the archive stores what it is given");
    }

    #[test]
    fn synced_batches_are_counted_as_they_arrive() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let counts = backend.store_games(&[game.clone(), game.clone()]);
        assert_eq!(counts.inserted, 1);
        assert_eq!(counts.updated, 0);
        assert_eq!(counts.duplicates, 1);
        assert_eq!(counts.total(), 2);

        let mut outcome = SyncOutcome::default();
        outcome.record(counts);
        outcome.record(counts);
        assert_eq!(outcome.fetched, 4);
        assert_eq!(outcome.inserted, 2);
        assert_eq!(outcome.duplicates, 2);
        assert_eq!(backend.list_games(None).unwrap().len(), 1);
    }

    #[test]
    fn relinking_returns_the_stored_account_with_its_progress() {
        let (_dir, backend) = backend();
        let mut account = backend.add_account(Platform::Lichess, "Alice").unwrap();
        account.synced_until = Some(42);
        account.last_sync_at = Some(64);
        account.enabled = false;
        lock(&backend.archive).upsert_account(&account).unwrap();
        assert_eq!(
            backend.add_account(Platform::Lichess, " aLICE ").unwrap(),
            account
        );
        assert_eq!(backend.list_accounts().unwrap(), [account]);
        backend.remove_account(Platform::Lichess, "ALICE").unwrap();
        assert!(backend.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn accounts_are_added_listed_and_removed() {
        let (_dir, backend) = backend();
        assert!(backend.list_accounts().unwrap().is_empty());
        let account = backend
            .add_account(Platform::ChessCom, "  example_player ")
            .unwrap();
        assert_eq!(account.username, "example_player");
        assert_eq!(backend.list_accounts().unwrap().len(), 1);
        assert!(matches!(
            backend.add_account(Platform::Unknown, "someone"),
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            backend.add_account(Platform::ChessCom, "   "),
            Err(AppError::Invalid(_))
        ));
        backend
            .remove_account(Platform::ChessCom, "example_player")
            .unwrap();
        assert!(backend.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn auto_sync_is_stored_per_account_and_listed_with_it() {
        let (_dir, backend) = backend();
        backend.add_account(Platform::ChessCom, "Alice").unwrap();
        backend.add_account(Platform::Lichess, "Bob").unwrap();
        let interval = |backend: &Backend, name: &str| {
            backend
                .list_account_views()
                .unwrap()
                .into_iter()
                .find(|view| view.account.username == name)
                .unwrap()
                .auto_sync_minutes
        };
        assert_eq!(interval(&backend, "Alice"), None);

        backend
            .set_account_auto_sync(Platform::ChessCom, " alice ", Some(60))
            .unwrap();
        assert_eq!(interval(&backend, "Alice"), Some(60));
        assert_eq!(interval(&backend, "Bob"), None, "only the chosen account");

        let json = serde_json::to_value(&backend.list_account_views().unwrap()[0]).unwrap();
        assert_eq!(json["username"], "Alice", "the account's fields stay flat");
        assert_eq!(json["auto_sync_minutes"], 60);

        assert!(matches!(
            backend.set_account_auto_sync(Platform::ChessCom, "Alice", Some(1)),
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            backend.set_account_auto_sync(Platform::Lichess, "nobody", Some(60)),
            Err(AppError::Invalid(_))
        ));

        backend
            .set_account_auto_sync(Platform::ChessCom, "Alice", None)
            .unwrap();
        assert_eq!(interval(&backend, "Alice"), None);

        backend
            .set_account_auto_sync(Platform::Lichess, "Bob", Some(15))
            .unwrap();
        backend.remove_account(Platform::Lichess, "Bob").unwrap();
        backend.add_account(Platform::Lichess, "Bob").unwrap();
        assert_eq!(
            interval(&backend, "Bob"),
            None,
            "a re-link starts with auto-sync off"
        );
    }

    #[test]
    fn a_sync_batch_reports_the_newest_game_start() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let mut older = game.clone();
        older.started_at = Some(1_700_000_000_000);
        let mut newer = game;
        newer.started_at = Some(1_700_000_600_000);
        let mut outcome = SyncOutcome::default();
        backend.report_sync_batch("alice", &[newer, older.clone()], &mut outcome);
        assert_eq!(outcome.synced_until, Some(1_700_000_600_000));
        backend.report_sync_batch("alice", &[older], &mut outcome);
        assert_eq!(
            outcome.synced_until,
            Some(1_700_000_600_000),
            "never moves back"
        );
        backend.report_sync_batch("alice", &[], &mut outcome);
        assert_eq!(outcome.synced_until, Some(1_700_000_600_000));
    }

    #[test]
    fn failed_batch_storage_leaves_the_sync_checkpoint_eligible_for_retry() {
        let (_dir, backend) = backend();
        let mut account = backend.add_account(Platform::Lichess, "Alice").unwrap();
        let previous = AccountSyncCheckpoint {
            through_ms: 1_700_000_000_000,
            pending_game_ids: ["LateAbCd".into()].into(),
            ..AccountSyncCheckpoint::default()
        };
        lock(&backend.archive)
            .save_account_sync(&account, true, None, &previous)
            .unwrap();
        account.last_sync_at = Some(1_700_600_000_000);
        let next = AccountSyncCheckpoint {
            through_ms: 1_700_599_700_000,
            ..AccountSyncCheckpoint::default()
        };
        let outcome = SyncOutcome::default();
        assert!(
            backend
                .finish_account_sync(
                    account.clone(),
                    true,
                    Some(&previous),
                    next.clone(),
                    &outcome,
                    1,
                )
                .is_err()
        );
        assert_eq!(
            lock(&backend.archive)
                .account_sync_checkpoint(&account)
                .unwrap(),
            Some(previous.clone())
        );
        backend
            .finish_account_sync(
                account.clone(),
                true,
                Some(&previous),
                next.clone(),
                &outcome,
                0,
            )
            .unwrap();
        assert_eq!(
            lock(&backend.archive)
                .account_sync_checkpoint(&account)
                .unwrap(),
            Some(next)
        );
    }

    #[test]
    fn account_owner_flag_is_editable_and_new_sync_only_accounts_are_not_owned() {
        let (_dir, backend) = backend();
        let owned = backend.add_account(Platform::ChessCom, "Alice").unwrap();
        assert!(owned.is_owner);
        backend
            .set_account_owner(Platform::ChessCom, "alice", false)
            .unwrap();
        assert!(!backend.list_accounts().unwrap()[0].is_owner);

        let existing = backend
            .account(Platform::ChessCom, "ALICE")
            .unwrap()
            .unwrap();
        assert!(
            !existing.is_owner,
            "sync preserves the existing account's flag"
        );
        let scouting = unlinked_sync_account(Platform::ChessCom, "Opponent");
        assert!(
            !scouting.is_owner,
            "a direct sync is not an own-account link"
        );
    }

    #[test]
    fn pasted_pgn_matches_owner_accounts_on_the_site_platform() {
        let (_dir, backend) = backend();
        backend.add_account(Platform::ChessCom, "Alice").unwrap();
        let outcome = backend
            .import_pgn(
                "[Event \"Live Chess\"]\n[Site \"https://www.chess.com/game/live/123\"]\n[White \"aLiCe\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0",
                None,
            )
            .unwrap();
        assert_eq!(outcome.errors, Vec::<String>::new());
        let items = backend.list_games(None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].owner_side, OwnerSide::White);
        assert_eq!(items[0].user_color, Some(Color::White));
    }

    #[test]
    fn requesting_analysis_for_a_missing_game_is_refused_before_queueing() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.request_analysis("chesscom:none", None),
            Err(AppError::GameNotFound(_))
        ));
        assert_eq!(lock(&backend.queue.state()).pending(), 0);
    }

    #[test]
    fn validate_position_accepts_the_start_position() {
        let (_dir, backend) = backend();
        let result = backend.validate_position(START_FEN);
        assert!(result.valid, "{:?}", result.errors);
        assert!(result.errors.is_empty());
    }

    #[test]
    fn validate_position_explains_missing_kings_bad_ep_and_parse_errors() {
        let (_dir, backend) = backend();

        let missing =
            backend.validate_position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1");
        assert!(!missing.valid);
        assert!(
            missing
                .errors
                .contains(&"Both sides need a king.".to_string()),
            "{:?}",
            missing.errors
        );

        let bad_ep =
            backend.validate_position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq e3 0 1");
        assert!(!bad_ep.valid);
        assert!(
            bad_ep.errors.iter().any(|e| e.contains("en-passant")),
            "{:?}",
            bad_ep.errors
        );

        let malformed = backend.validate_position("not a fen");
        assert!(!malformed.valid);
        assert_eq!(malformed.errors.len(), 1);
    }

    #[tokio::test]
    async fn analyse_position_returns_the_scripted_engines_side_to_move_lines() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let eval = backend.analyse_position(START_FEN, 10).await.unwrap();

        assert_eq!(eval.fen, START_FEN);
        assert_eq!(eval.depth, 10);
        assert_eq!(eval.lines.len(), 3);
        assert!(eval.lines.iter().all(|line| line.score == Score::Cp(20)));
        assert_eq!(
            lock(&scripted.calls).as_slice(),
            &[(START_FEN.to_string(), 10)]
        );
    }

    #[tokio::test]
    async fn position_talk_answers_from_the_searches_it_is_given_in_the_readers_voice() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());
        let before = backend.analyse_position(START_FEN, 12).await.unwrap();
        let uci = before.lines[0].uci.clone();

        let talk = backend.position_talk(&before, None, None, CoachLanguage::En);
        assert!(!talk.is_empty());
        let named = talk.iter().filter_map(|r| r.about.as_ref()).next();
        assert_eq!(named.unwrap().uci, uci);
        assert!(
            !talk
                .iter()
                .any(|r| r.question == openply_coach::PositionQuestion::Tried)
        );
        // A second search that is not of the position after the move changes nothing.
        assert_eq!(
            backend.position_talk(&before, Some(&before), Some(&uci), CoachLanguage::En),
            talk
        );
        assert_eq!(
            lock(&scripted.calls).len(),
            1,
            "it runs no search of its own"
        );
    }

    /// Side-to-move lines for the start position and the position after 1.g4, nothing else.
    #[derive(Default)]
    struct WhyNotPositions {
        calls: Mutex<Vec<String>>,
    }

    impl PositionAnalyser for WhyNotPositions {
        fn analyse_position<'a>(
            &'a self,
            fen: &'a str,
            depth: u16,
        ) -> BoxFuture<'a, Result<PositionEval, EngineError>> {
            Box::pin(async move {
                lock(&self.calls).push(fen.to_string());
                let line = |uci: &str, cp: i32, pv: &[&str]| Line {
                    uci: uci.to_string(),
                    score: Score::Cp(cp),
                    pv: pv.iter().map(|m| (*m).to_string()).collect(),
                    depth,
                    nodes: None,
                };
                let lines = if fen == START_FEN {
                    vec![
                        line("e2e4", 30, &["e2e4", "e7e5"]),
                        line("d2d4", 25, &["d2d4"]),
                    ]
                } else if fen.starts_with("rnbqkbnr/pppppppp/8/8/6P1/") {
                    vec![line("d7d5", 300, &["d7d5", "h2h3"])]
                } else if fen.starts_with("rnbqkbnr/pppppppp/8/8/3P4/") {
                    vec![line("d7d5", -25, &["d7d5"])]
                } else {
                    return Err(EngineError::Cancelled);
                };
                Ok(PositionEval {
                    fen: fen.to_string(),
                    depth,
                    lines,
                    source: Some(openply_core::Backend::Desktop),
                })
            })
        }
    }

    #[tokio::test]
    async fn explain_candidate_move_uses_the_local_engine_and_never_mutates_the_game() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(WhyNotPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let report = backend
            .explain_candidate_move(
                START_FEN,
                Some("d2d4"),
                "g2g4",
                Some(12),
                None,
                None,
                CoachLanguage::En,
            )
            .await
            .unwrap();

        assert_eq!(report.source, "engine");
        assert_eq!(report.depth, 12);
        assert_eq!(report.best.as_ref().unwrap().uci, "e2e4");
        assert_eq!(report.played.as_ref().unwrap().score, Some(Score::Cp(25)));
        assert_eq!(report.refutation.unwrap().sans, ["g4", "d5", "h3"]);
        assert_eq!(report.class, MoveClass::Blunder);
        let calls = lock(&scripted.calls).clone();
        assert_eq!(
            calls.len(),
            3,
            "before, after the candidate, after the played move: {calls:?}"
        );

        let illegal = backend
            .explain_candidate_move(START_FEN, None, "e1e8", None, None, None, CoachLanguage::En)
            .await;
        assert!(matches!(illegal, Err(AppError::Invalid(_))));
    }

    #[tokio::test]
    async fn analyse_position_exact_keeps_the_requested_depth() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let eval = backend.analyse_position_exact(START_FEN, 24).await.unwrap();

        assert_eq!(eval.depth, 24);
        assert_eq!(
            lock(&scripted.calls).as_slice(),
            &[(START_FEN.to_string(), 24)]
        );
    }

    #[test]
    fn requesting_analysis_queues_a_real_game_and_cancels() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert_eq!(
            backend.request_analysis(id, None).unwrap(),
            RequestOutcome::Queued
        );
        assert_eq!(backend.analysis_status(id), Some(AnalysisPhase::Queued));
        assert!(backend.cancel_analysis(id));
        assert!(!backend.cancel_analysis(id), "already cancelled");
        assert_eq!(backend.analysis_status(id), Some(AnalysisPhase::Cancelled));
    }

    #[test]
    fn prioritising_analysis_only_accepts_a_waiting_game() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.prioritise_analysis(id, false, None));
        backend.request_analysis(id, None).unwrap();

        assert!(backend.prioritise_analysis(id, false, None));
        assert_eq!(backend.analysis_queue().queued[0].id, id);
        assert!(!backend.prioritise_analysis("chesscom:missing", false, None));
        assert!(backend.cancel_analysis(id));
        assert!(!backend.prioritise_analysis(id, false, None));
    }

    #[test]
    fn the_settings_decide_what_priority_means_while_paused() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        backend.request_analysis(id, None).unwrap();
        backend.pause_analysis();
        // (setting for opening, setting for Prioritise, pressed?) -> (changed, let through, paused)
        use QueueOnOpen as Open;
        use QueuePrioritisePaused as Ask;
        for (on_open, on_ask, asked, expected) in [
            (Open::Front, Ask::Run, true, (true, true, true)),
            (Open::Front, Ask::Wait, true, (true, false, true)),
            (Open::Front, Ask::Resume, true, (true, false, false)),
            (Open::Front, Ask::Run, false, (true, false, true)),
            (Open::Prioritise, Ask::Run, false, (true, true, true)),
            (Open::Keep, Ask::Run, false, (false, false, true)),
        ] {
            backend.resume_analysis();
            backend.pause_analysis();
            let mut settings = backend.get_settings();
            settings.queue_on_open = on_open;
            settings.queue_prioritise_paused = on_ask;
            backend.set_settings(settings, None).unwrap();
            let changed = backend.prioritise_analysis(id, asked, None);
            let queue = backend.analysis_queue();
            assert_eq!(
                (changed, queue.let_through == [id], queue.paused),
                expected,
                "{on_open:?} {on_ask:?} {asked}"
            );
        }
    }

    #[test]
    fn a_request_without_a_target_uses_the_depth_the_user_chose() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        // The default setting is Deep: a plain request is queued as Deep, not Maximum.
        backend.request_analysis(id, None).unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Deep)
        );
        assert!(backend.cancel_analysis(id));

        let mut settings = backend.get_settings();
        settings.analysis_depth = AnalysisDepth::Fast;
        backend.set_settings(settings, None).unwrap();
        backend.request_analysis(id, None).unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Fast)
        );
        assert!(backend.cancel_analysis(id));

        // An explicit target (the Deepen button) overrides the setting.
        backend
            .request_analysis(id, Some(AnalysisDepth::Maximum))
            .unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Maximum)
        );
    }

    #[test]
    fn a_batch_request_queues_known_games_and_reports_the_unknown() {
        let (_dir, backend, game) = with_fixture_game();
        let ids = vec![
            game.id.as_str().to_string(),
            "chesscom:nope".to_string(),
            game.id.as_str().to_string(),
        ];
        let report = backend.request_analysis_batch(&ids, None).unwrap();
        assert_eq!(
            report,
            BatchReport {
                queued: 1,
                already_queued: 1,
                already_running: 0,
                missing: vec!["chesscom:nope".to_string()],
            }
        );
        let snapshot = backend.analysis_queue();
        assert_eq!(snapshot.queued_count, 1);
        assert_eq!(snapshot.queued[0].target, AnalysisDepth::Deep);
        assert_eq!(
            snapshot.queued[0].positions,
            game.moves.len() + 1,
            "the size of the game rides along for the ETA"
        );
        // The fixture is stored at depth 12 = the fast rung, so a deep request starts at rung 1.
        assert_eq!(snapshot.queued[0].first_rung, 1);
        assert_eq!(backend.cancel_all_analysis(), 1);
        assert_eq!(backend.analysis_queue().queued_count, 0);
    }

    #[test]
    fn pausing_and_resuming_show_in_the_queue_snapshot() {
        let (_dir, backend) = backend();
        assert!(!backend.analysis_queue().paused);
        backend.pause_analysis();
        assert!(backend.analysis_queue().paused);
        backend.resume_analysis();
        assert!(!backend.analysis_queue().paused);
    }

    #[test]
    fn the_first_rung_follows_the_stored_depth() {
        let settings = Settings::default();
        assert_eq!(first_rung(&settings, None), 0);
        assert_eq!(first_rung(&settings, Some(8)), 0);
        assert_eq!(first_rung(&settings, Some(12)), 1);
        assert_eq!(first_rung(&settings, Some(18)), 2);
        assert_eq!(first_rung(&settings, Some(24)), 3);
    }

    #[test]
    fn the_threads_setting_is_clamped_applied_and_reported() {
        let (_dir, backend) = backend();
        assert_eq!(
            backend.engine_status().engine.threads,
            resolve_threads(None, max_threads()),
            "two threads until the user says otherwise (fewer on a very small machine)"
        );
        let mut settings = backend.get_settings();
        settings.engine_threads = Some(1);
        let stored = backend.set_settings(settings.clone(), None).unwrap();
        assert_eq!(stored.engine_threads, Some(1));
        assert_eq!(backend.engine_status().engine.threads, 1);

        settings.engine_threads = Some(500);
        let stored = backend.set_settings(settings, None).unwrap();
        assert_eq!(
            stored.engine_threads,
            Some(max_threads()),
            "never more than the machine can spare"
        );
        assert_eq!(backend.engine_status().engine.threads, max_threads());
        assert!(backend.engine_status().engine.max_threads >= 1);
    }

    #[test]
    fn a_stored_threads_setting_is_used_when_the_app_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        {
            let backend = backend_at(&path);
            let mut settings = backend.get_settings();
            settings.engine_threads = Some(1);
            backend.set_settings(settings, None).unwrap();
        }
        let reopened = backend_at(&path);
        assert_eq!(reopened.engine_status().engine.threads, 1);
    }

    #[test]
    fn stored_depth_18_is_not_complete_while_the_configured_maximum_is_24() {
        let (_dir, backend, game) = with_fixture_game();
        {
            let archive = lock(&backend.archive);
            let mut stored = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stored.depth = 18;
            stored.status = openply_core::AnalysisStatus::Complete;
            archive.put_analysis(&stored).unwrap();
        }

        assert_eq!(
            backend.analysis_status(game.id.as_str()),
            Some(AnalysisPhase::Partial),
            "the grader's depth-18 completeness is not the configured pass ladder's completeness"
        );

        let mut settings = backend.get_settings();
        settings.engine_depths = Some(crate::settings::EngineDepths {
            fast: 12,
            deep: 18,
            maximum: 18,
        });
        backend.set_settings(settings, None).unwrap();
        assert_eq!(
            backend.analysis_status(game.id.as_str()),
            Some(AnalysisPhase::Complete),
            "a deepest pass skipped as already deep enough is complete"
        );
    }

    #[tokio::test]
    async fn cloud_preview_reads_the_cached_review_position_only_when_enabled() {
        use openply_cloud::{CachedEntry, CloudEval, CloudPv, EvalCache};

        let (_dir, backend, game) = with_fixture_game();
        let fen = openply_engine::analyze::game_positions(&game).unwrap()[0].clone();
        let entry = CachedEntry::hit(
            CloudEval {
                fen: fen.clone(),
                knodes: 12,
                depth: 30,
                pvs: vec![CloudPv {
                    moves: "e2e4".into(),
                    cp: Some(42),
                    mate: None,
                }],
                source: None,
            },
            crate::now_ms(),
        );
        crate::cloud::ArchiveCache::new(backend.archive.clone()).put(&fen, &entry);
        let id = game.id.as_str();
        assert!(backend.review_cloud_eval(id, 0).await.unwrap().is_none());
        let mut settings = backend.get_settings();
        settings.cloud_evals = Some(true);
        backend.set_settings(settings, None).unwrap();
        let preview = backend.review_cloud_eval(id, 0).await.unwrap().unwrap();
        assert_eq!(preview.fen, fen);
        assert_eq!(preview.depth, 30);
        assert!(
            backend
                .review_cloud_eval(id, game.moves.len() + 1)
                .await
                .is_err()
        );
    }

    #[test]
    fn the_engine_report_says_what_is_running_and_what_is_queued() {
        let (_dir, backend, game) = with_fixture_game();
        backend.request_analysis(game.id.as_str(), None).unwrap();
        let report = backend.engine_status();
        assert!(!report.engine.running);
        assert_eq!(report.engine.threads, resolve_threads(None, max_threads()));
        assert_eq!(report.engine.hash_mb, HASH_MB);
        assert_eq!(report.queued, 1);
        assert_eq!(report.active, None);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["queued"], 1);
        assert_eq!(json["hash_mb"], 512);
    }

    fn candidate(path: &str, name: &str) -> Candidate {
        Candidate {
            path: PathBuf::from(path),
            name: name.to_string(),
        }
    }

    #[tokio::test]
    async fn installation_activates_and_persists_only_after_success() {
        let (dir, backend) = backend();
        let original = candidate("/chess/old", "Previous engine");
        backend.adopt_engine(vec![original.clone()]);
        assert!(
            backend
                .install_stockfish("19", "../unknown", |_| panic!("unexpected download"))
                .await
                .is_err()
        );
        assert!(
            backend
                .install_stockfish("../19", "linux-x86-64-universal", |_| panic!(
                    "unexpected download"
                ))
                .await
                .is_err()
        );
        assert_eq!(backend.engine.chosen(), Some(original.path));

        let installed = candidate("/data/managed_engines/stockfish", "Stockfish 18");
        let report = backend.activate_installed(installed.clone()).unwrap();
        assert_eq!(backend.engine.chosen(), Some(installed.path));
        assert_eq!(report.engine.candidates.len(), 2);
        assert_eq!(report.engine.candidates[0].name, "Stockfish 18");
        drop(backend);
        let reopened = backend_at(&archive_in(dir.path()));
        assert_eq!(reopened.get_settings().engine_path, report.engine.path);
    }

    #[test]
    fn discovery_records_the_engine_it_chose_in_the_settings() {
        let (_dir, backend) = backend();
        assert_eq!(backend.get_settings().engine_path, None);
        let chosen = backend.adopt_engine(vec![candidate("C:/sf/stockfish.exe", "Stockfish 19")]);
        assert_eq!(chosen, Some(PathBuf::from("C:/sf/stockfish.exe")));
        assert_eq!(
            backend.get_settings().engine_path.as_deref(),
            Some("C:/sf/stockfish.exe"),
            "the settings must report what will run"
        );
        assert_eq!(
            backend.engine_status().engine.path.as_deref(),
            Some("C:/sf/stockfish.exe")
        );
    }

    #[test]
    fn a_configured_engine_wins_over_the_first_candidate() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.engine_path = Some("C:/other/stockfish.exe".to_string());
        backend.set_settings(settings, None).unwrap();

        let chosen = backend.adopt_engine(vec![
            candidate("C:/sf/stockfish.exe", "Stockfish 19"),
            candidate("C:/other/stockfish.exe", "Stockfish 18"),
        ]);
        assert_eq!(chosen, Some(PathBuf::from("C:/other/stockfish.exe")));
        assert_eq!(
            backend.get_settings().engine_path.as_deref(),
            Some("C:/other/stockfish.exe")
        );
    }

    #[test]
    fn a_missing_configured_engine_returns_after_restart_with_or_without_a_fallback() {
        for fallback in [true, false] {
            let (dir, backend) = backend();
            let saved = candidate("C:/drive/stockfish.exe", "Stockfish 18");
            let other = candidate("C:/sf/stockfish.exe", "Stockfish 19");
            backend.adopt_engine(vec![saved.clone()]);
            let path = backend.adopt_engine(if fallback {
                vec![other.clone()]
            } else {
                vec![]
            });
            assert_eq!(path, fallback.then(|| other.path.clone()));
            assert!(backend.engine_status().configured_unavailable);
            assert_eq!(
                backend.get_settings().engine_path.as_deref(),
                saved.path.to_str()
            );
            drop(backend);

            let reopened = backend_at(&archive_in(dir.path()));
            assert_eq!(
                reopened.adopt_engine(vec![other, saved.clone()]),
                Some(saved.path)
            );
            assert!(!reopened.engine_status().configured_unavailable);
        }
    }

    #[test]
    fn the_link_host_is_looked_up_next_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let expected = dir.path().join("openply-link.exe");
        std::fs::write(&expected, b"").unwrap();
        assert_eq!(locate_link_binary(dir.path()), expected);

        let empty = tempfile::tempdir().unwrap();
        let named = locate_link_binary(empty.path());
        assert_eq!(named.parent(), Some(empty.path()));
        assert!(link_host_path(None).is_none());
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
    struct Recorded {
        analysis: Mutex<Vec<crate::queue::AnalysisProgress>>,
        sync: Mutex<Vec<SyncProgress>>,
    }

    impl EventSink for Recorded {
        fn analysis_progress(&self, progress: &crate::queue::AnalysisProgress) {
            lock(&self.analysis).push(progress.clone());
        }

        fn sync_progress(&self, progress: &SyncProgress) {
            lock(&self.sync).push(progress.clone());
        }
    }

    fn backend_listening(path: &Path, events: Arc<Recorded>) -> Backend {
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

    #[test]
    fn list_games_carries_every_field_the_library_rows_need() {
        let (_dir, backend, game) = with_fixture_game();
        let stored_depth = backend.get_analysis(game.id.as_str()).unwrap().depth;
        let item = backend.list_games(None).unwrap().remove(0);

        assert_eq!(item.white.name, testing::WHITE);
        assert_eq!(item.black.name, testing::BLACK);
        assert_eq!(item.user_color, Some(openply_core::Color::White));
        assert_eq!(
            item.time_control_raw, "180+0",
            "the raw control, not a re-format"
        );
        assert!(!item.favourite);
        assert_eq!(item.ply_count, 4);
        assert!(item.analysed);
        assert_eq!(item.analysis_depth, Some(stored_depth));

        let json = serde_json::to_value(&item).unwrap();
        for key in [
            "white",
            "black",
            "user_color",
            "time_control_raw",
            "opening",
            "favourite",
            "analysis_depth",
            "ply_count",
        ] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
        assert_eq!(json["user_color"], "w");
        assert_eq!(json["ply_count"], 4);
        assert_eq!(json["favourite"], false);
        assert_eq!(json["speed"], "blitz");
        assert_eq!(json["white"]["name"], testing::WHITE);
        assert_eq!(json["white"]["rating"], 1500);
        assert_eq!(json["white"]["title"], serde_json::Value::Null);
    }

    #[test]
    fn an_opening_and_the_star_reach_the_row() {
        let (_dir, backend) = backend();
        let (mut game, _evals) = testing::analysed_fixture();
        game.opening = Some(openply_core::Opening::new(
            Some("C20".into()),
            "King's Pawn Game".into(),
            Some(2),
        ));
        game.favourite = true;
        backend.store_parsed(vec![Ok(game)]);

        let json = serde_json::to_value(&backend.list_games(None).unwrap()[0]).unwrap();
        assert_eq!(json["opening"]["eco"], "C20");
        assert_eq!(json["opening"]["name"], "King's Pawn Game");
        assert_eq!(json["favourite"], true);
    }

    #[test]
    fn a_game_without_analysis_has_no_depth_and_is_not_analysed() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        backend.store_parsed(vec![Ok(game)]);

        let item = &backend.list_games(None).unwrap()[0];
        assert!(!item.analysed);
        assert_eq!(item.analysis_depth, None);
        assert_eq!(item.accuracy, None);
    }

    #[test]
    fn the_star_is_set_and_cleared_through_the_list() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.list_games(None).unwrap()[0].favourite);

        backend.set_favourite(id, true).unwrap();
        assert!(backend.list_games(None).unwrap()[0].favourite);
        assert!(
            backend.get_game(id).unwrap().favourite,
            "the stored game carries the flag too"
        );

        // Any id the archive knows resolves to the same game.
        backend
            .set_favourite(game.alternate_ids[0].as_str(), false)
            .unwrap();
        assert!(!backend.list_games(None).unwrap()[0].favourite);
    }

    #[test]
    fn a_reviewed_error_can_be_added_to_training_once() {
        use crate::puzzles::TrainingStatus;
        let (_dir, backend, game) = with_fixture_game();
        // Make the game's first move a mistake whose best line is another legal first move.
        let mut analysis = backend.get_analysis(game.id.as_str()).unwrap();
        assert_eq!(game.initial_fen, START_FEN);
        let index = 0;
        let alternative = if analysis.plies[0].uci == "g1f3" {
            "d2d4"
        } else {
            "g1f3"
        };
        analysis.plies[index].class = MoveClass::Mistake;
        analysis.plies[index].best_pv = vec![alternative.to_string(), "g8f6".to_string()];
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        let error = analysis.plies[index].clone();
        let added = backend
            .add_training_puzzle(game.id.as_str(), error.ply)
            .unwrap();
        assert_eq!(added.status, TrainingStatus::Added);
        assert!(added.solver_moves >= 1);
        let id = added.puzzle_id.clone().unwrap();
        assert!(backend.puzzles.get(&id).unwrap().is_some());

        let again = backend
            .add_training_puzzle(game.id.as_str(), error.ply)
            .unwrap();
        assert_eq!(again.status, TrainingStatus::AlreadyThere);
        assert_eq!(again.puzzle_id, Some(id));

        let good = analysis
            .plies
            .iter()
            .find(|p| matches!(p.class, MoveClass::Best | MoveClass::Book))
            .unwrap();
        assert_eq!(
            backend
                .add_training_puzzle(game.id.as_str(), good.ply)
                .unwrap()
                .status,
            TrainingStatus::NotAnError
        );
        assert!(matches!(
            backend.add_training_puzzle("chesscom:none", 1),
            Err(AppError::GameNotFound(_))
        ));
    }

    /// Make both of White's moves in the fixture Blunders with different causes.
    fn with_two_causes() -> (tempfile::TempDir, Backend, Game, GameAnalysis) {
        let (dir, backend, game) = with_fixture_game();
        let mut analysis = backend.get_analysis(game.id.as_str()).unwrap();
        for (index, cause, best) in [
            (0, BlunderCause::HungPiece, "e2e4"),
            (2, BlunderCause::AllowedFork, "d2d4"),
        ] {
            let ply = &mut analysis.plies[index];
            ply.class = MoveClass::Blunder;
            ply.blunder_cause = Some(cause);
            ply.best_uci = Some(best.to_string());
            ply.best_pv = vec![best.to_string()];
        }
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        (dir, backend, game, analysis)
    }

    #[test]
    fn cause_training_imports_and_serves_only_the_requested_cause() {
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert_eq!((training.games, training.unavailable), (1, 0));
        let plies: Vec<u16> = training
            .puzzles
            .iter()
            .map(|puzzle| puzzle.origin.as_ref().unwrap().ply)
            .collect();
        assert_eq!(plies, [3]);
        // Imported so an attempt can be recorded, and nothing else came with it.
        assert_eq!(backend.puzzles.counts().unwrap().game, 1);
        backend
            .record_puzzle_attempt(training.puzzles[0].id.clone(), true, "today".into(), false)
            .unwrap();
    }

    #[test]
    fn a_missed_puzzle_returns_after_the_users_days_and_only_a_rated_attempt_moves_the_rating() {
        const DAY: i64 = 86_400_000;
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        let id = training.puzzles[0].id.clone();
        let mut settings = backend.get_settings();
        settings.missed_puzzle_delay = openply_puzzles::model::MissDelay::new(2, None);
        backend.set_settings(settings.clone(), None).unwrap();
        // A payload that does not know the setting leaves it alone.
        settings.missed_puzzle_delay = None;
        backend.set_settings(settings, None).unwrap();

        let miss = |mode: &str, rated| {
            let before = crate::now_ms();
            let outcome = backend
                .record_puzzle_attempt(id.clone(), false, mode.into(), rated)
                .unwrap();
            let due = outcome.due_at.unwrap();
            assert!((before + 2 * DAY..=crate::now_ms() + 2 * DAY).contains(&due));
            outcome.rating
        };
        let start = backend.puzzle_stats().unwrap().rating;
        assert_eq!(miss("mistakes", false), start);
        assert_eq!(backend.puzzle_stats().unwrap().rating, start);
        let lower = miss("mistakes", true).rating;
        assert!(lower < start.rating);
        assert!(miss("rated", false).rating < lower);
        assert_eq!(backend.puzzle_history(None, None).unwrap().len(), 3);
        assert_eq!(backend.puzzle_history(None, Some(true)).unwrap().len(), 2);
    }

    #[test]
    fn cause_training_follows_reanalysis() {
        let (_dir, backend, game, mut analysis) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let count = |cause: &str| backend.cause_training(cause, &ids).unwrap().puzzles.len();
        assert_eq!(count("allowed_fork"), 1);
        analysis.plies[2].class = MoveClass::Good;
        analysis.plies[2].blunder_cause = None;
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        // The puzzle stored a moment ago is still there, but is no longer served for this cause.
        assert_eq!(count("allowed_fork"), 0);
        assert_eq!(count("hung_piece"), 1);
        assert_eq!(backend.puzzles.counts().unwrap().game, 2);
    }

    #[test]
    fn cause_training_refuses_unknown_causes_and_reports_missing_data() {
        let (_dir, backend, game, _) = with_two_causes();
        let id = game.id.as_str().to_string();
        for unknown in ["from_the_future", "", "Allowed_Fork"] {
            assert!(matches!(
                backend.cause_training(unknown, std::slice::from_ref(&id)),
                Err(AppError::Invalid(_))
            ));
        }
        assert_eq!(backend.puzzles.counts().unwrap().game, 0);

        let mut unanalysed = game.clone();
        unanalysed.id = GameId("pgn:not-analysed".to_string());
        unanalysed.alternate_ids.clear();
        unanalysed.external_id = Some("not-analysed".to_string());
        lock(&backend.archive).upsert_game(&unanalysed).unwrap();
        let ids = [
            id.clone(),
            "chesscom:none".to_string(),
            unanalysed.id.as_str().to_string(),
            id,
        ];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert_eq!((training.games, training.unavailable), (3, 2));
        assert_eq!(training.puzzles.len(), 1);

        let empty = backend.cause_training("allowed_fork", &[]).unwrap();
        assert_eq!((empty.games, empty.puzzles.len()), (0, 0));
    }

    #[test]
    fn cause_training_rejects_evaluations_of_another_starting_position() {
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let (_, mut evals) = testing::analysed_fixture();
        evals.positions[0].fen =
            "rnbqkbnr/ppppppp1/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string();
        lock(&backend.archive).put_evals(&evals).unwrap();
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert!(training.puzzles.is_empty());
    }

    #[test]
    fn starring_a_game_that_is_not_stored_is_reported() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.set_favourite("chesscom:none", true),
            Err(AppError::GameNotFound(_))
        ));
    }

    #[test]
    fn review_bookmarks_persist_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.review_bookmarks().unwrap().is_empty());
        let item = ReviewBookmark {
            game_id: "lichess:abc".into(),
            ply: 7,
            position: "Ply 7 · Nf3".into(),
            game: "A – B".into(),
            note: "Why not d4?".into(),
            branches: Some(serde_json::json!([])),
        };
        backend
            .save_review_bookmarks(std::slice::from_ref(&item))
            .unwrap();
        assert_eq!(backend.review_bookmarks().unwrap(), vec![item]);
        backend.save_review_bookmarks(&[]).unwrap();
        assert!(backend.review_bookmarks().unwrap().is_empty());
    }

    #[test]
    fn decision_journal_persists_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.list_decision_journal(None).unwrap().is_empty());
        let entry = DecisionEntry {
            id: "lichess:abc:12".into(),
            game_id: "lichess:abc".into(),
            ply: 12,
            fen: openply_core::START_FEN.into(),
            color: "w".into(),
            user_eval: "better".into(),
            candidate_uci: "e2e4".into(),
            candidate_san: "e4".into(),
            confidence: 4,
            reasoning: "Fight for the center.".into(),
            tags: vec!["defense".into()],
            revealed_at: Some(2_000),
            engine_best_uci: Some("d2d4".into()),
            engine_best_san: Some("d4".into()),
            engine_eval_cp: Some(-110),
            engine_eval_label: Some("worse".into()),
            played_uci: Some("e2e4".into()),
            played_san: Some("e4".into()),
            played_class: Some("mistake".into()),
            coach_summary: Some("Missed defensive resource d4.".into()),
            matched_best: Some(false),
            eval_accurate: Some(false),
            missed_defense: true,
            created_at: 1_000,
            updated_at: 2_000,
        };
        backend.save_decision_entry(&entry).unwrap();
        assert_eq!(
            backend.list_decision_journal(None).unwrap(),
            vec![entry.clone()]
        );
        assert_eq!(
            backend.list_decision_journal(Some("lichess:abc")).unwrap(),
            vec![entry]
        );
        backend.delete_decision_entry("lichess:abc:12").unwrap();
        assert!(backend.list_decision_journal(None).unwrap().is_empty());
    }

    #[test]
    fn training_results_persist_through_the_backend_with_the_ui_field_names() {
        let (_dir, backend) = backend();
        // The JSON the webview sends (`ui/src/data/trainingResults.ts`).
        let result: TrainingResult = serde_json::from_value(serde_json::json!({
            "id": "r1", "section": "clock", "drill_id": "curated:clock-scramble-backrank",
            "game_id": null, "ply": null, "solved": null, "score": 80, "elapsed_ms": null,
            "details": { "move": 100, "time": 60 }, "finished_at": 1_000
        }))
        .unwrap();
        let baseline: TrainingBaseline = serde_json::from_value(serde_json::json!({
            "completed": 3, "score_sum": 150, "best_score": 70,
            "details": { "move": 200, "time": 90 }
        }))
        .unwrap();
        assert!(backend.record_training_result(&result).unwrap());
        assert!(
            backend
                .import_training_baseline(TrainingSection::Clock, &baseline)
                .unwrap()
        );
        let totals = backend.training_totals(TrainingSection::Clock).unwrap();
        assert_eq!((totals.completed, totals.undated), (4, 3));
        assert_eq!((totals.score_sum, totals.best_score), (230.0, 80.0));
        assert_eq!(totals.details["move"], 300.0);
    }

    #[test]
    fn review_progress_persists_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.review_progress("lichess:abc").unwrap().is_none());
        let item = ReviewProgress {
            game_id: "lichess:abc".into(),
            status: ReviewStatus::InReview,
            key_moments_total: 4,
            examined_plies: vec![10, 16],
            examined_variations: vec!["10:best".into()],
            examined_explanations: vec![10],
            last_ply: Some(16),
            updated_at: 1_000,
        };
        backend.save_review_progress(&item).unwrap();
        assert_eq!(
            backend.review_progress("lichess:abc").unwrap(),
            Some(item.clone())
        );
        assert_eq!(backend.list_review_progress().unwrap(), vec![item]);
        backend.reset_review_progress("lichess:abc").unwrap();
        assert!(backend.review_progress("lichess:abc").unwrap().is_none());
    }

    #[test]
    fn sync_batches_report_running_counts() {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(Recorded::default());
        let backend = backend_listening(&archive_in(dir.path()), events.clone());

        let (game, _evals) = testing::analysed_fixture();
        let mut outcome = SyncOutcome {
            platform: "chesscom".to_string(),
            username: "example_player".to_string(),
            ..SyncOutcome::default()
        };
        backend.report_sync_batch("example_player", std::slice::from_ref(&game), &mut outcome);
        backend.report_sync_batch("example_player", std::slice::from_ref(&game), &mut outcome);

        let seen = lock(&events.sync).clone();
        assert_eq!(seen.len(), 2, "one event per stored batch: {seen:?}");
        assert_eq!(
            seen[0],
            SyncProgress {
                platform: "chesscom".to_string(),
                username: "example_player".to_string(),
                fetched: 1,
                inserted: 1,
            }
        );
        assert_eq!(seen[1].fetched, 2);
        assert_eq!(seen[1].inserted, 1, "the second copy is a duplicate");
        assert_eq!(outcome.fetched, 2);
        assert_eq!(outcome.duplicates, 1);
        assert_eq!(backend.list_games(None).unwrap().len(), 1);
    }

    #[test]
    fn the_sync_event_payload_is_the_shape_the_ui_reads() {
        let json = serde_json::to_value(SyncProgress {
            platform: "lichess".to_string(),
            username: "Thibault".to_string(),
            fetched: 12,
            inserted: 3,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "platform": "lichess",
                "username": "Thibault",
                "fetched": 12,
                "inserted": 3
            })
        );
    }

    const DEV_EXTENSION_ID: &str = "abcdefghijklmnopabcdefghijklmnop";

    /// A temp user layout with a host binary, and an installer for `platform` over it.
    fn link_sandbox() -> (tempfile::TempDir, openply_link::manifest::UserDirs, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let dirs = openply_link::manifest::UserDirs::under(dir.path());
        let exe = dir.path().join("openply-link.exe");
        std::fs::write(&exe, b"").unwrap();
        (dir, dirs, exe)
    }

    fn browser<'a>(report: &'a LinkHostReport, id: &str) -> &'a LinkBrowserStatus {
        report
            .browsers
            .iter()
            .find(|status| status.browser == id)
            .unwrap()
    }

    #[test]
    fn the_link_report_lists_every_browser_firefox_first() {
        let (_dir, dirs, _exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let report = link_host_report(&installer);
        let ids: Vec<&str> = report.browsers.iter().map(|b| b.browser.as_str()).collect();
        assert_eq!(ids, ["firefox", "chrome", "edge", "brave", "chromium"]);
        assert!(!report.installed);
        assert_eq!(report.host, "openply_link");
        assert_eq!(report.manifest_path, report.browsers[0].manifest_path);
        assert_eq!(browser(&report, "edge").label, "Microsoft Edge");
        assert_eq!(browser(&report, "edge").format, "chromium");
        assert_eq!(browser(&report, "firefox").format, "firefox");
        assert!(report.browsers.iter().all(|b| !b.installed && !b.detected));
    }

    #[test]
    fn installing_one_browser_reports_it_and_leaves_the_rest() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Windows, dirs, &registry);

        let report =
            install_link_host_with(&installer, &exe, Some("chrome"), Some(DEV_EXTENSION_ID))
                .unwrap();
        let chrome = browser(&report, "chrome");
        assert!(chrome.installed, "{chrome:?}");
        assert_eq!(chrome.extension_id.as_deref(), Some(DEV_EXTENSION_ID));
        assert_eq!(
            chrome.registry_key.as_deref(),
            Some(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\openply_link")
        );
        assert!(!report.installed, "the top-level fields stay Firefox's");
        assert!(!browser(&report, "edge").installed);

        // Same call again: same outcome.
        let again =
            install_link_host_with(&installer, &exe, Some("chrome"), Some(DEV_EXTENSION_ID))
                .unwrap();
        assert_eq!(again, report);

        let firefox = install_link_host_with(&installer, &exe, None, None).unwrap();
        assert!(firefox.installed);
        assert_eq!(
            firefox.registry_key.as_deref(),
            Some(r"HKCU\Software\Mozilla\NativeMessagingHosts\openply_link")
        );
        assert!(browser(&firefox, "chrome").installed);

        let removed = uninstall_link_host_with(&installer, Some("chrome")).unwrap();
        assert!(!browser(&removed, "chrome").installed);
        assert!(removed.installed, "Firefox is untouched");
        let removed_again = uninstall_link_host_with(&installer, Some("chrome")).unwrap();
        assert_eq!(removed_again, removed);

        let none = uninstall_link_host_with(&installer, None).unwrap();
        assert!(none.browsers.iter().all(|b| !b.installed));
        assert!(registry.snapshot().is_empty());
    }

    #[test]
    fn a_chromium_install_validates_the_extension_id() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        for bad in [
            "*",
            "chrome-extension://*/",
            "abc",
            "ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP",
        ] {
            let error =
                install_link_host_with(&installer, &exe, Some("edge"), Some(bad)).unwrap_err();
            assert!(error.to_string().contains("32 letters"), "{bad}: {error}");
        }
        let report = link_host_report(&installer);
        assert!(
            report.browsers.iter().all(|b| !b.installed),
            "nothing was written"
        );
        assert!(
            install_link_host_with(&installer, &exe, None, Some("*")).is_ok(),
            "Firefox has a fixed Gecko id and ignores the Chromium field"
        );
        for blank in [None, Some("  ")] {
            let report = install_link_host_with(&installer, &exe, Some("brave"), blank).unwrap();
            assert_eq!(
                browser(&report, "brave").extension_id,
                report.pinned_chromium_extension_id,
                "OpenPly's own extension needs no id from the user"
            );
        }
    }

    #[test]
    fn an_unknown_browser_is_refused() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let error = install_link_host_with(&installer, &exe, Some("vivaldi"), None).unwrap_err();
        assert!(error.to_string().contains("unknown browser"), "{error}");
        assert!(uninstall_link_host_with(&installer, Some("")).is_err());
    }

    #[test]
    fn a_manifest_without_its_binary_is_not_installed() {
        let (dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        install_link_host_with(&installer, &exe, None, None).unwrap();
        std::fs::remove_file(dir.path().join("openply-link.exe")).unwrap();

        let report = link_host_report(&installer);
        assert!(
            !report.installed,
            "a registration whose executable moved cannot receive links"
        );
        assert_eq!(report.registry_key, None);
        assert_eq!(
            report.browsers[0].problem.as_deref(),
            Some("program_missing")
        );
    }

    #[test]
    fn another_hosts_manifest_is_not_ours() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let path = installer.manifest_path(BrowserTarget::Firefox, NativeHost::OpenPly);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let legacy = openply_link::manifest::HostManifest::new(NativeHost::LegacyCompat, &exe);
        std::fs::write(&path, legacy.to_json_pretty()).unwrap();

        assert!(!link_host_report(&installer).installed);
    }

    #[test]
    fn the_status_command_reads_the_shared_manifest_path() {
        let (_dir, backend) = backend();
        let report = backend.link_host_status();
        assert_eq!(report.host, NativeHost::OpenPly.name());
        assert_eq!(
            report.manifest_path,
            openply_link::manifest::manifest_path(NativeHost::OpenPly).to_string_lossy()
        );
        assert_eq!(report.browsers.len(), BrowserTarget::ALL.len());
    }

    #[test]
    fn the_link_report_serializes_per_browser_status() {
        let (_dir, dirs, _exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::MacOs, dirs, &registry);
        let value = serde_json::to_value(link_host_report(&installer)).unwrap();
        assert_eq!(value["installed"], false);
        assert!(value.get("pinned_chromium_extension_id").is_some());
        let first = &value["browsers"][0];
        for key in [
            "browser",
            "label",
            "format",
            "detected",
            "installed",
            "manifest_path",
            "registry_key",
            "extension_id",
            "problem",
        ] {
            assert!(first.get(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn updater_settings_are_validated_and_preserved_across_partial_saves() {
        let (_dir, backend) = backend();
        let initial = backend.get_settings();
        assert_eq!(
            initial.effective_update_mode(),
            crate::settings::UpdateMode::Releases
        );
        let saved = backend
            .set_settings(
                Settings {
                    update_mode: Some(crate::settings::UpdateMode::Branch),
                    update_channel: Some(crate::settings::UpdateChannel::Prerelease),
                    update_branch: Some("feature/test".into()),
                    update_check_on_startup: Some(true),
                    update_allow_unprotected: Some(true),
                    update_github_token: Some("ghp_token".into()),
                    ..initial
                },
                None,
            )
            .unwrap();
        assert_eq!(
            saved.effective_update_mode(),
            crate::settings::UpdateMode::Branch
        );
        assert_eq!(saved.effective_update_branch(), "feature/test");
        assert!(saved.update_check_on_startup_enabled());
        assert_eq!(saved.update_github_token.as_deref(), Some("ghp_token"));

        // Saving a payload that omits optional updater fields preserves them.
        let preserved = backend
            .set_settings(
                Settings {
                    update_mode: None,
                    update_channel: None,
                    update_branch: None,
                    update_check_on_startup: None,
                    update_allow_unprotected: None,
                    update_github_token: None,
                    ..Settings::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(
            preserved.effective_update_mode(),
            crate::settings::UpdateMode::Branch
        );
        assert_eq!(
            preserved.update_channel,
            Some(crate::settings::UpdateChannel::Prerelease)
        );
        assert_eq!(preserved.effective_update_branch(), "feature/test");
        assert!(preserved.update_check_on_startup_enabled());
        assert!(preserved.update_allow_unprotected_enabled());
        assert_eq!(preserved.update_github_token.as_deref(), Some("ghp_token"));

        // An empty token explicitly clears it; an invalid branch is refused.
        let cleared = backend
            .set_settings(
                Settings {
                    update_github_token: Some(String::new()),
                    ..preserved.clone()
                },
                None,
            )
            .unwrap();
        assert_eq!(cleared.update_github_token, None);

        let err = backend
            .set_settings(
                Settings {
                    update_branch: Some("--upload-pack=bad".into()),
                    ..cleared
                },
                None,
            )
            .unwrap_err();
        assert!(err.to_string().contains("invalid git branch"), "{err}");
    }

    #[test]
    fn get_review_seed_returns_openings_with_zero_evals_and_never_writes_analysis() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Opening Seed\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();

        let seed = backend.get_review_seed(game.id.as_str(), None).unwrap();
        assert_eq!(seed.live_count, 0);
        assert_eq!(seed.total_positions, 5);
        assert!(seed.positions.is_empty());
        assert!(seed.sources.is_empty());
        assert!(seed.grades.is_empty());
        assert_eq!(seed.openings.len(), 5);
        assert!(seed.openings[1].is_some(), "opening detected with 0 evals");
        assert!(
            lock(&backend.archive)
                .get_analysis(&game.id, None)
                .unwrap()
                .is_none(),
            "get_review_seed never persists GameAnalysis"
        );
    }

    #[test]
    fn an_unreadable_analysis_fails_the_annotated_export() {
        let (dir, backend) = backend();
        let (game, evals) = crate::testing::analysed_fixture();
        lock(&backend.archive).upsert_game(&game).unwrap();
        let options = crate::review_tools::ExportPgnOptions {
            game_id: game.id.0.clone(),
            include_grades: true,
            selected_classes: Vec::new(),
            include_evals: true,
            include_clocks: false,
            include_coach_notes: true,
            variations: Vec::new(),
            notes: Vec::new(),
        };
        let export = || backend.export_annotated_pgn(&options, CoachLanguage::En);
        assert!(export().is_ok(), "a game not analysed yet exports plain");

        let analysis = crate::testing::grade(&game, &evals);
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        assert!(export().is_ok());
        crate::testing::damage_records(&archive_in(dir.path()), "analyses");
        assert!(matches!(export(), Err(AppError::Archive(_))));
    }

    /// Store the fixture game with evaluations kept from before a PGN edit.
    fn store_game_with_retained_evals(backend: &Backend) -> Game {
        let (game, evals) = crate::testing::analysed_fixture();
        let archive = lock(&backend.archive);
        archive.upsert_game(&game).unwrap();
        archive.put_evals(&evals).unwrap();
        let edited =
            openply_import::pgn::edit_game_pgn(&game, "1. f3 e6 2. g4 Qh4# 0-1", 1).unwrap();
        let edit = archive.save_game_pgn_with_outcome(&game, &edited).unwrap();
        assert!(edit.retained_positions > 0);
        game
    }

    #[test]
    fn unreadable_kept_evaluations_fail_the_review_seed() {
        let (dir, backend) = backend();
        let game = store_game_with_retained_evals(&backend);
        assert!(backend.get_review_seed(game.id.as_str(), None).is_ok());
        crate::testing::damage_records(&archive_in(dir.path()), "retained_evals");
        assert!(matches!(
            backend.get_review_seed(game.id.as_str(), None),
            Err(AppError::Archive(_))
        ));
    }

    #[test]
    fn get_review_seed_merges_sources_in_priority_order_and_respects_local_only() {
        use openply_cloud::{CachedEntry, CloudEval, CloudPv, EvalCache};
        use openply_core::archive::mark_pgn_local_only;

        let (_dir, backend) = backend();
        let pgn = "[Event \"Priority Merge\"]\n[Site \"https://lichess.org/seedtest1\"]\n\
                   [White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 { [%eval 0.25] } 1... e5 { [%eval 0.20] } 2. Nf3 { [%eval 0.30] } \
                   2... Nc6 { [%eval 0.25] } 3. Bb5 { [%eval 0.35] } *\n";
        let game = openply_import::pgn::parse_pgn(pgn, Some(Platform::Lichess), 10)
            .remove(0)
            .expect("PGN parses");
        let fens = openply_engine::analyze::game_positions(&game).unwrap();
        assert_eq!(fens.len(), 6);

        let mk_eval =
            |fen: &str, uci: &str, depth: u16, source: Option<EvalBackend>| PositionEval {
                fen: fen.to_string(),
                depth,
                source,
                lines: vec![Line {
                    uci: uci.to_string(),
                    score: Score::Cp(25),
                    pv: vec![uci.to_string()],
                    depth,
                    nodes: None,
                }],
            };

        // Enable cloud evals + cdb evals + cloud import evals.
        let mut settings = backend.get_settings();
        settings.cloud_evals = Some(true);
        settings.cloud_cdb_evals = Some(true);
        settings.cloud_import_evals = Some(true);
        backend.set_settings(settings, None).unwrap();

        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();

            // Source 2: stored archive.get_evals (fill positions 0 and 1 only; leave 2..6 empty).
            let mut stored_positions: Vec<PositionEval> = fens
                .iter()
                .map(|fen| PositionEval {
                    fen: fen.clone(),
                    depth: 0,
                    lines: Vec::new(),
                    source: None,
                })
                .collect();
            stored_positions[0] = mk_eval(&fens[0], "d2d4", 12, Some(EvalBackend::Desktop));
            stored_positions[1] = mk_eval(&fens[1], "e7e5", 14, Some(EvalBackend::Desktop));
            archive
                .put_evals(&GameEvals {
                    game_id: game.id.clone(),
                    profile: testing::profile(),
                    positions: stored_positions,
                })
                .unwrap();
        }

        // Source 3: retained_evals (after a simulated move edit retaining positions 0, 1, 2).
        // `put_evals` cleared retained_evals, so insert retained rows directly via save_game_pgn_with_outcome:
        // Actually easier: test retained via an edited game OR test priority 1 -> 2 -> 3b(server) -> 4(local_cache) -> 5(cloud),
        // AND test retained separately below.
        // Source 4: local_cache (record positions 0..=4 with depth 18 and profile_key).
        let profile_key = crate::local_cache::profile_cache_key(&testing::profile());
        backend
            .queue()
            .local_cache()
            .set_profile_key(None, profile_key.clone());
        let local_positions: Vec<PositionEval> = (0..=4)
            .map(|i| mk_eval(&fens[i], &game.moves[i].uci, 18, Some(EvalBackend::Desktop)))
            .collect();
        backend.queue().local_cache().record(
            &backend.archive(),
            &profile_key,
            &local_positions,
            [0, 1, 2, 3, 4],
            1,
        );

        // Source 5: cloud position_cache — Lichess on 0..5, CDB on 5 (with Lichess miss on 5).
        let cloud_cache = crate::cloud::ArchiveCache::new(backend.archive());
        let cdb_cache = crate::cloud::ArchiveCache::cdb(backend.archive());
        for (i, fen) in fens.iter().enumerate() {
            let uci = game.moves.get(i).map(|m| m.uci.as_str()).unwrap_or("a7a6");
            if i == 5 {
                cloud_cache.put(fen, &CachedEntry::miss(1_000));
                cdb_cache.put(
                    fen,
                    &CachedEntry::hit(
                        CloudEval {
                            fen: fen.clone(),
                            knodes: 50,
                            depth: 60,
                            pvs: vec![CloudPv {
                                moves: uci.to_string(),
                                cp: Some(30),
                                mate: None,
                            }],
                            source: None,
                        },
                        1_000,
                    ),
                );
            } else {
                cloud_cache.put(
                    fen,
                    &CachedEntry::hit(
                        CloudEval {
                            fen: fen.clone(),
                            knodes: 50,
                            depth: 60,
                            pvs: vec![CloudPv {
                                moves: uci.to_string(),
                                cp: Some(30),
                                mate: None,
                            }],
                            source: None,
                        },
                        1_000,
                    ),
                );
            }
        }

        // Source 1: live_evals for position 0 ONLY (depth 10, uci "c2c4").
        let mut live = vec![None; fens.len()];
        live[0] = Some(mk_eval(&fens[0], "c2c4", 10, Some(EvalBackend::Desktop)));
        backend.queue().set_live_evals_for_test(&game, live);

        let seed = backend
            .get_review_seed(game.id.as_str(), Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(seed.live_count, 6);
        assert_eq!(seed.total_positions, 6);
        // Position 0: live_evals wins over stored, server, local_cache, cloud.
        assert_eq!(seed.positions[&0].best().unwrap().uci, "c2c4");
        assert_eq!(seed.positions[&0].depth, 10);
        assert_eq!(seed.sources[&0], EvalBackend::Desktop);
        // Position 1: stored archive.get_evals wins over server, local_cache, cloud.
        assert_eq!(seed.positions[&1].depth, 14);
        assert_eq!(seed.sources[&1], EvalBackend::Desktop);
        // Positions 2, 3, 4: server_evals (depth 18, Backend::Cloud, score-only uci=="") wins
        // over local_cache and cloud because priority 3 > priority 4 > priority 5.
        assert_eq!(seed.positions[&2].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.positions[&3].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.positions[&4].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.sources[&2], EvalBackend::Cloud);
        assert_eq!(seed.sources[&3], EvalBackend::Cloud);
        assert_eq!(seed.sources[&4], EvalBackend::Cloud);
        // Position 5: server_evals (for ply 5 fen_after) covers position 5; disable server_evals
        // to also verify priority 4 (local_cache) vs priority 5 (cloud)!
        let mut no_import = backend.get_settings();
        no_import.cloud_import_evals = Some(false);
        backend.set_settings(no_import, None).unwrap();

        let seed_no_import = backend.get_review_seed(game.id.as_str(), None).unwrap();
        // Now position 2..=4 come from LocalEvalCache (depth 18, Desktop) over cloud (depth 60).
        assert_eq!(seed_no_import.positions[&2].depth, 18);
        assert_eq!(
            seed_no_import.positions[&2].source,
            Some(EvalBackend::Desktop)
        );
        assert_eq!(seed_no_import.sources[&2], EvalBackend::Desktop);
        // Position 5 wasn't in local_cache -> falls back to cloud position_cache (depth 60, Cdb)!
        assert_eq!(seed_no_import.positions[&5].depth, 60);
        assert_eq!(seed_no_import.positions[&5].source, Some(EvalBackend::Cdb));
        assert_eq!(seed_no_import.sources[&5], EvalBackend::Cdb);

        // Verify retained_evals (priority 3) beats local_cache (4) and cloud (5) on an edited game:
        let (_, backend_ret, game_ret) = with_fixture_game();
        let editable_ret = backend_ret.get_editable_pgn(game_ret.id.as_str()).unwrap();
        let edited_pgn = editable_ret.pgn.replace("Qh4# 0-1", "d6 *");
        let edit_out = backend_ret
            .save_game_pgn(game_ret.id.as_str(), &editable_ret.pgn, &edited_pgn)
            .unwrap();
        assert!(edit_out.analysis_invalidated);
        let edited_game = backend_ret.get_game(game_ret.id.as_str()).unwrap();
        let edited_fens = openply_engine::analyze::game_positions(&edited_game).unwrap();
        let mut ret_settings = backend_ret.get_settings();
        ret_settings.cloud_evals = Some(true);
        backend_ret.set_settings(ret_settings, None).unwrap();
        // Put a deeper cloud entry on position 2 (retained has depth 12, cloud has depth 60)
        // and a Lichess cloud entry on position 4 (after 2...d6, not in retained_evals).
        let ret_cloud = crate::cloud::ArchiveCache::new(backend_ret.archive());
        ret_cloud.put(
            &edited_fens[2],
            &CachedEntry::hit(
                CloudEval {
                    fen: edited_fens[2].clone(),
                    knodes: 50,
                    depth: 60,
                    pvs: vec![CloudPv {
                        moves: "g2g4".to_string(),
                        cp: Some(10),
                        mate: None,
                    }],
                    source: None,
                },
                1_000,
            ),
        );
        ret_cloud.put(
            &edited_fens[4],
            &CachedEntry::hit(
                CloudEval {
                    fen: edited_fens[4].clone(),
                    knodes: 50,
                    depth: 60,
                    pvs: vec![CloudPv {
                        moves: "e2e4".to_string(),
                        cp: Some(15),
                        mate: None,
                    }],
                    source: None,
                },
                1_000,
            ),
        );
        let ret_seed = backend_ret
            .get_review_seed(edited_game.id.as_str(), None)
            .unwrap();
        assert_eq!(
            ret_seed.positions[&2].depth, 12,
            "retained_evals (priority 3) wins over cloud position_cache (priority 5)"
        );
        assert_eq!(ret_seed.sources[&2], EvalBackend::Desktop);
        assert_eq!(ret_seed.sources[&4], EvalBackend::Lichess);

        // Verify local_only game never surfaces cloud position_cache or server_evals!
        let mut local_game = game.clone();
        local_game.id = GameId("pgn:local-seed-test".to_string());
        local_game.alternate_ids.clear();
        local_game.external_id = None;
        local_game.pgn = mark_pgn_local_only(&local_game.pgn);
        lock(&backend.archive).upsert_game(&local_game).unwrap();
        let mut re_enable_import = backend.get_settings();
        re_enable_import.cloud_import_evals = Some(true);
        backend.set_settings(re_enable_import, None).unwrap();
        let local_seed = backend
            .get_review_seed(local_game.id.as_str(), None)
            .unwrap();
        // Position 5 had ONLY cloud + server_evals -> must NOT appear on local_only game!
        assert!(!local_seed.positions.contains_key(&5));
        assert!(local_seed.openings[1].is_some());

        // Toggling cloud_evals / cloud_cdb_evals off filters Lichess / Cdb entries even from
        // live_evals, stored evals, and retained evals!
        let mut cloud_live = vec![None; fens.len()];
        cloud_live[0] = Some(mk_eval(&fens[0], "e2e4", 60, Some(EvalBackend::Lichess)));
        cloud_live[1] = Some(mk_eval(&fens[1], "e7e5", 30, Some(EvalBackend::Cdb)));
        backend.queue().set_live_evals_for_test(&game, cloud_live);
        let mut cloud_off = backend.get_settings();
        cloud_off.cloud_evals = Some(false);
        cloud_off.cloud_cdb_evals = Some(false);
        cloud_off.cloud_import_evals = Some(false);
        backend.set_settings(cloud_off, None).unwrap();
        let filtered_seed = backend.get_review_seed(game.id.as_str(), None).unwrap();
        assert_eq!(filtered_seed.sources[&0], EvalBackend::Desktop);
        assert_eq!(filtered_seed.sources[&1], EvalBackend::Desktop);
        assert!(!filtered_seed.positions.contains_key(&5));
    }

    #[test]
    fn get_review_seed_sparse_run_preserves_full_game_plies_and_move_numbers() {
        let pgn = "[Event \"Sparse Run\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 b5 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        let fens = openply_engine::analyze::game_positions(&game).unwrap();
        let openings = crate::bundle::opening_history(&game);

        let mut merged: Vec<Option<PositionEval>> = vec![None; fens.len()];
        let mut plies = BTreeMap::new();
        for idx in 2..6 {
            let ply = u16::try_from(idx + 1).unwrap();
            let mv = &game.moves[idx];
            merged[idx] = Some(PositionEval {
                fen: fens[idx].clone(),
                depth: 18,
                source: Some(EvalBackend::Desktop),
                lines: vec![Line {
                    uci: "d2d4".to_string(),
                    score: Score::Cp(50),
                    pv: vec!["d2d4".to_string()],
                    depth: 18,
                    nodes: None,
                }],
            });
            let is_white_err = ply == 3 || ply == 5;
            plies.insert(
                ply,
                openply_core::PlyAnalysis {
                    ply,
                    color: if idx % 2 == 0 {
                        Color::White
                    } else {
                        Color::Black
                    },
                    san: mv.san.clone(),
                    uci: mv.uci.clone(),
                    phase: openply_core::Phase::Opening,
                    score_before: Score::Cp(30),
                    score_after: Score::Cp(if is_white_err { -200 } else { 30 }),
                    ep_before: 0.55,
                    ep_after: if is_white_err { 0.25 } else { 0.55 },
                    ep_loss: if is_white_err { 0.30 } else { 0.0 },
                    class: if is_white_err {
                        MoveClass::Blunder
                    } else {
                        MoveClass::Best
                    },
                    overridden_band: None,
                    turning_point: false,
                    best_uci: Some(if is_white_err {
                        "d2d4".to_string()
                    } else {
                        mv.uci.clone()
                    }),
                    best_pv: vec![if is_white_err {
                        "d2d4".to_string()
                    } else {
                        mv.uci.clone()
                    }],
                    ep_if_best: Some(0.55),
                    think_ms: None,
                    pressure: None,
                    motifs: Vec::new(),
                    blunder_cause: is_white_err.then_some(BlunderCause::HungPiece),
                    sacrificed_material: 0,
                    best_class: None,
                    move_accuracy: if is_white_err { 40.0 } else { 100.0 },
                    boundary: None,
                },
            );
        }

        let grades = build_seed_grades(
            &game,
            &fens,
            &merged,
            &plies,
            &openings,
            openply_coach::CoachVoice::default(),
        );
        assert_eq!(grades.keys().copied().collect::<Vec<_>>(), vec![3, 4, 5, 6]);
        for (&ply, grade) in &grades {
            assert_eq!(grade.analysis.ply, ply);
            assert_eq!(grade.note.as_ref().unwrap().ply, ply);
        }
        let note5 = grades[&5].note.as_ref().unwrap();
        let aside_text = crate::review_tools::spans_text(&note5.aside);
        assert!(
            aside_text.contains("move 2"),
            "expected move 2 (not shifted to move 3) in repeat aside: {aside_text:?}"
        );
        assert!(
            !aside_text.contains("move 3"),
            "move number must not be double-counted: {aside_text:?}"
        );
        if let Some(seen) = note5
            .replies
            .iter()
            .find(|r| r.question == openply_coach::CoachQuestion::SeenBefore)
            && let Some(about) = seen.about.as_ref()
        {
            assert_eq!(about.ply, 3, "SeenBefore about.ply must be full-game ply 3");
        }
    }

    #[test]
    fn prioritise_analysis_preserves_asked_and_updates_dynamic_focus_ply() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        backend.request_analysis(id, None).unwrap();
        backend.pause_analysis();

        // `asked: false` with `QueueOnOpen::Keep` does not release or move the waiting game.
        let mut settings = backend.get_settings();
        settings.queue_on_open = QueueOnOpen::Keep;
        backend.set_settings(settings, None).unwrap();
        assert!(!backend.prioritise_analysis(id, false, Some(3)));
        assert!(backend.analysis_queue().let_through.is_empty());

        // Neither does stepping through its moves under the other settings.
        for on_open in [QueueOnOpen::Front, QueueOnOpen::Prioritise] {
            for on_ask in [QueuePrioritisePaused::Run, QueuePrioritisePaused::Resume] {
                let mut settings = backend.get_settings();
                settings.queue_on_open = on_open;
                settings.queue_prioritise_paused = on_ask;
                backend.set_settings(settings, None).unwrap();
                assert!(!backend.prioritise_analysis(id, false, Some(2)));
                assert!(backend.analysis_queue().let_through.is_empty());
                assert!(backend.analysis_queue().paused);
                assert_eq!(backend.queue().pending_focus_for_test(id), Some(2));
            }
        }
        let mut settings = backend.get_settings();
        settings.queue_prioritise_paused = QueuePrioritisePaused::Run;
        backend.set_settings(settings, None).unwrap();

        // `asked: true` with `QueuePrioritisePaused::Run` releases the waiting game and records focus_ply.
        assert!(backend.prioritise_analysis(id, true, Some(3)));
        assert_eq!(backend.analysis_queue().let_through, [id]);
        assert_eq!(backend.queue().pending_focus_for_test(id), Some(3));
    }

    #[test]
    fn syzygy_folder_and_extra_uci_options_are_validated_reported_and_invalidate_cache_key() {
        use openply_engine::options::{EngineCapabilities, SyzygyFolderStatus};

        let dir = tempfile::tempdir().unwrap();
        let engine_state = Arc::new(EngineState::new());
        let engine_path = dir.path().join("fake-stockfish.exe");
        let mut caps = EngineCapabilities::default();
        caps.record_uci_option("SyzygyPath", "string", Some("<empty>"), None, None, &[]);
        caps.record_uci_option(
            "SyzygyProbeDepth",
            "spin",
            Some("1"),
            Some(1),
            Some(100),
            &[],
        );
        caps.record_uci_option("Syzygy50MoveRule", "check", Some("true"), None, None, &[]);
        caps.record_uci_option(
            "Analysis Contempt",
            "combo",
            Some("Both"),
            None,
            None,
            &["Off".into(), "White".into(), "Black".into(), "Both".into()],
        );
        engine_state.set_discovered(vec![openply_engine::discover::DiscoveredCandidate {
            candidate: Candidate {
                path: engine_path.clone(),
                name: "Fake Stockfish".into(),
            },
            capabilities: caps,
        }]);

        let backend = Backend::open(
            &dir.path().join("openply.sqlite"),
            engine_state.clone(),
            Box::new(IdleRunner),
            2,
            32,
            Arc::new(Silent),
        )
        .unwrap();

        let status = backend.engine_status();
        assert!(status.engine.syzygy_supported);
        assert_eq!(status.engine.syzygy_status, SyzygyFolderStatus::Unset);
        assert_eq!(status.engine.uci_options.len(), 3);

        // Relative path and file path are rejected for Syzygy.
        let mut bad = backend.get_settings();
        bad.engine_syzygy_path = Some("relative/syzygy".into());
        assert!(backend.set_settings(bad, None).is_err());

        // Missing folder is accepted and clearly reported as Missing.
        let tb_dir = dir.path().join("syzygy");
        let mut s = backend.get_settings();
        s.engine_syzygy_path = Some(tb_dir.to_string_lossy().into_owned());
        backend.set_settings(s, None).unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Missing
        );

        // Empty folder is reported as Empty; adding tablebase files makes it Ready.
        std::fs::create_dir(&tb_dir).unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Empty
        );
        std::fs::write(tb_dir.join("KQvK.rtbw"), b"wdl").unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Ready {
                wdl_files: 1,
                dtz_files: 0,
            }
        );

        // Dangerous or unoffered UCI options are rejected.
        for forbidden in ["Debug Log File", "EvalFile", "BookFile", "Move Overhead"] {
            let mut bad_opt = backend.get_settings();
            bad_opt
                .engine_uci_options
                .insert(forbidden.into(), "10".into());
            assert!(
                backend.set_settings(bad_opt, None).is_err(),
                "{forbidden} must be rejected"
            );
        }

        // Out-of-range spin and invalid combo are rejected.
        let mut bad_range = backend.get_settings();
        bad_range
            .engine_uci_options
            .insert("SyzygyProbeDepth".into(), "101".into());
        assert!(backend.set_settings(bad_range, None).is_err());

        // Seed a cached profile key, then change a valid option and verify cache key is cleared.
        backend
            .queue()
            .local_cache()
            .set_profile_key(Some(&engine_path), "stockfish:18:base".into());
        assert!(
            backend
                .queue()
                .local_cache()
                .cached_profile_key(Some(&engine_path))
                .is_some()
        );

        let mut valid = backend.get_settings();
        valid
            .engine_uci_options
            .insert("SyzygyProbeDepth".into(), "6".into());
        valid
            .engine_uci_options
            .insert("Syzygy50MoveRule".into(), "true".into()); // default -> normalized out
        valid
            .engine_uci_options
            .insert("Analysis Contempt".into(), "white".into());
        let saved = backend.set_settings(valid, None).unwrap();
        assert_eq!(
            saved
                .engine_uci_options
                .get("SyzygyProbeDepth")
                .map(String::as_str),
            Some("6")
        );
        assert_eq!(saved.engine_uci_options.get("Syzygy50MoveRule"), None);
        assert_eq!(
            saved
                .engine_uci_options
                .get("Analysis Contempt")
                .map(String::as_str),
            Some("White")
        );
        assert_eq!(
            backend
                .queue()
                .local_cache()
                .cached_profile_key(Some(&engine_path)),
            None,
            "changing engine options must clear cached profile keys"
        );
    }

    #[tokio::test]
    async fn lichess_sync_uses_keychain_token_when_set_and_handles_removal_and_rejection() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        const FAKE_TOKEN: &str = "test-lichess-sync-token-42";
        const BAD_TOKEN: &str = "test-lichess-revoked-token-99";
        const GAME_LINE: &str = r#"{"id":"AbCdEfGh","rated":true,"variant":"standard","speed":"blitz","createdAt":1795458521054,"status":"resign","players":{"white":{"user":{"name":"alice"},"rating":1700},"black":{"user":{"name":"bob"},"rating":1680}},"pgn":"[Event \"Rated blitz game\"]\n[Site \"https://lichess.org/AbCdEfGh\"]\n[White \"alice\"]\n[Black \"bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0\n"}"#;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_auth: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let seen_for_server = Arc::clone(&seen_auth);
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let seen = Arc::clone(&seen_for_server);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf);
                    let target = head
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("");
                    let auth = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("authorization")
                            .then(|| value.trim().to_string())
                    });
                    seen.lock().unwrap().push(auth.clone());

                    let (status, body) = if auth.as_deref() == Some(&format!("Bearer {BAD_TOKEN}"))
                    {
                        ("401 Unauthorized", String::new())
                    } else if target.contains("finished=false") {
                        ("200 OK", String::new())
                    } else {
                        ("200 OK", format!("{GAME_LINE}\n"))
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.flush().await;
                });
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("openply.sqlite");
        let store = Arc::new(crate::secrets::MemoryStore::default());
        let backend = Arc::new(
            Backend::open_with_vault(
                &db,
                Arc::new(EngineState::new()),
                Box::new(IdleRunner),
                1,
                16,
                Arc::new(Silent),
                crate::secrets::SecretVault::with_store(Box::new(store.clone())),
            )
            .unwrap(),
        );
        let base = format!("http://{addr}");

        // 1. Sync without a token works as before and sends no Authorization header.
        let outcome = backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        assert_eq!(outcome.inserted, 1);
        assert!(
            seen_auth
                .lock()
                .unwrap()
                .drain(..)
                .all(|auth| auth.is_none())
        );

        // 2. Rejects whitespace in a pasted token without saving it.
        let mut bad_format = backend.get_settings();
        bad_format.lichess_sync_token = Some("lip_has space".into());
        assert!(backend.set_settings(bad_format, None).is_err());
        assert_eq!(store.value(crate::settings::KEY_LICHESS_SYNC_TOKEN), None);

        // 3. Saving a token stores it only in the keychain and sends it on Lichess sync.
        let mut settings = backend.get_settings();
        settings.lichess_sync_token = Some(FAKE_TOKEN.into());
        backend.set_settings(settings, None).unwrap();
        assert_eq!(
            store
                .value(crate::settings::KEY_LICHESS_SYNC_TOKEN)
                .as_deref(),
            Some(FAKE_TOKEN)
        );
        assert!(
            !String::from_utf8_lossy(&std::fs::read(&db).unwrap()).contains(FAKE_TOKEN),
            "token must never be written into openply.sqlite"
        );
        backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        let headers: Vec<_> = seen_auth.lock().unwrap().drain(..).collect();
        assert!(!headers.is_empty());
        assert!(
            headers
                .iter()
                .all(|auth| auth.as_deref() == Some(&format!("Bearer {FAKE_TOKEN}")))
        );

        // 4. An invalid or revoked token yields a clear error without leaking the token.
        let mut revoked = backend.get_settings();
        revoked.lichess_sync_token = Some(BAD_TOKEN.into());
        backend.set_settings(revoked, None).unwrap();
        let err = backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("invalid or revoked"), "{msg}");
        assert!(!msg.contains(BAD_TOKEN), "{msg}");
        seen_auth.lock().unwrap().clear();

        // 5. Removing the token deletes it from the keychain and resumes anonymous sync.
        let mut cleared = backend.get_settings();
        cleared.lichess_sync_token = Some(String::new());
        backend.set_settings(cleared, None).unwrap();
        assert_eq!(store.value(crate::settings::KEY_LICHESS_SYNC_TOKEN), None);
        backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        assert!(
            seen_auth
                .lock()
                .unwrap()
                .drain(..)
                .all(|auth| auth.is_none())
        );

        server.abort();
    }
}
