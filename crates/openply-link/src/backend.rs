//! The shipped backend: the archive of record, the configured engines, the sealed live store and
//! the app's deep-link handler.
//!
//! Engine launch data comes from `<data dir>/engines.json`, in OpenSkak's desktop `config.json`
//! shape, so an existing profile list can be reused verbatim. The host never takes an executable
//! from the wire.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::archive::{Archive, GameQuery, ImportMode};
use openply_core::{
    Backend as ProfileBackend, CoreError, EngineProfile, Game, GameEvals, GradingContext,
    PositionEval,
};
use openply_engine::EngineError;
use openply_engine::analyze::{GameEngine, Pass, Progress, analyse_game, default_passes};
use openply_engine::process::{Engine, EngineConfig, SearchLimit};
use openply_engine::sealed::{SealError, SealedStore};
use serde::Deserialize;
use serde_json::Value;
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Position};
use tokio::sync::{mpsc, watch};

use crate::protocol::{
    self, AnalysisDone, AnalysisPayload, AnalysisUpdate, ConfigError, ErrorCode, GamePresence,
    GameState, GameStatus, HostDescription, InsightClaim, InsightCounts, InsightRecord,
    InsightSummary, LivePly, PrincipalVariation, PushResult, RequestError,
};
use crate::queue_marker::{QueueMarker, SETTING_ANALYSIS_QUEUE};
use crate::server::{AnalyzeJob, Backend};

/// How many live games may be tracked at once.
pub const MAX_LIVE_GAMES: usize = 4;
/// Live entries older than this are dropped without being revealed.
pub const LIVE_MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
/// Setting key that opts into sealed live analysis (off unless explicitly enabled).
pub const SETTING_SEALED_LIVE: &str = "link.sealed_live";
/// Setting key naming the default engine profile id.
pub const SETTING_ENGINE_PROFILE: &str = "engine.profile_id";
/// Setting key of the accuracy method the user picked in the app (`lichess` by default).
pub const SETTING_ACCURACY_METHOD: &str = "accuracy_method";
/// How long a computed insights report is reused while the archive's counts do not move.
pub const INSIGHTS_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// Most engine processes v1 `analyze` runs at once. Further requests (up to the protocol's
/// in-flight limit) wait for a slot, so a burst of requests cannot start dozens of full-strength
/// engines; a waiting request can still be cancelled.
pub const MAX_ANALYZE_ENGINES: usize = 2;
/// Most whole-game reviews (queued by `live.end`) analysed at once; the rest wait their turn.
pub const MAX_REVIEW_ENGINES: usize = 1;
/// While live games are tracked, how often the sealed worker re-reads `link.sealed_live` when no
/// ply arrives, so switching the feature off in the app drops live games without waiting for the
/// next message.
pub const LIVE_TOGGLE_POLL: Duration = Duration::from_secs(2);
/// How long the sealed worker keeps its engine running with nothing to analyse.
pub const LIVE_ENGINE_IDLE: Duration = Duration::from_secs(60);

/// One validated engine: the stamp the extension sees and the launch data it never sees.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfiguredEngine {
    pub stamp: EngineProfile,
    pub launch: EngineConfig,
    pub max_depth: u16,
}

/// The parsed `engines.json`. Loading never fails: every problem is a structured record.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnginesConfig {
    pub engines: Vec<ConfiguredEngine>,
    pub errors: Vec<ConfigError>,
}

#[derive(Debug, Deserialize)]
struct EnginesFile {
    #[serde(default)]
    profiles: Vec<EngineEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EngineEntry {
    id: String,
    version: String,
    weights_hash: String,
    threads: u16,
    hash_mb: u32,
    ep_curve_version: String,
    protocol_version: u16,
    #[serde(default)]
    skill_limit: Option<u8>,
    executable: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    options: BTreeMap<String, Value>,
    #[serde(default)]
    max_depth: Option<u16>,
}

impl EnginesConfig {
    pub fn load(path: &Path) -> EnginesConfig {
        match std::fs::read_to_string(path) {
            Ok(raw) => EnginesConfig::parse(&raw, path),
            Err(error) => EnginesConfig {
                engines: Vec::new(),
                errors: vec![{
                    tracing::warn!(path = %path.display(), %error, "engines.json could not be read");
                    ConfigError::new(
                        file_label(path),
                        format!("config file could not be read ({})", error.kind()),
                    )
                }],
            },
        }
    }

    /// Parses config text; `path` only labels the error records.
    pub fn parse(raw: &str, path: &Path) -> EnginesConfig {
        let file: EnginesFile = match serde_json::from_str(raw) {
            Ok(file) => file,
            Err(error) => {
                return EnginesConfig {
                    engines: Vec::new(),
                    errors: vec![ConfigError::new(
                        file_label(path),
                        format!("config file is not a valid engine list ({error})"),
                    )],
                };
            }
        };
        let mut engines = Vec::new();
        let mut errors = Vec::new();
        for (index, entry) in file.profiles.into_iter().enumerate() {
            match validate_entry(entry, index) {
                Ok(engine) => engines.push(engine),
                Err(error) => errors.push(error),
            }
        }
        EnginesConfig { engines, errors }
    }

    pub fn profile(&self, id: &str) -> Option<&ConfiguredEngine> {
        self.engines.iter().find(|engine| engine.stamp.id == id)
    }
}

/// The last component of a local path. `hello.configErrors` goes to the extension, so it names
/// files without revealing the user's directory layout; the full path is in the host log.
fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(path)".to_string())
}

fn validate_entry(entry: EngineEntry, index: usize) -> Result<ConfiguredEngine, ConfigError> {
    let at = |field: &str| format!("profiles[{index}].{field}");
    if entry.id.trim().is_empty() || entry.id.len() > 64 {
        return Err(ConfigError::new(at("id"), "id must be 1-64 characters"));
    }
    for (field, value) in [
        ("version", &entry.version),
        ("weightsHash", &entry.weights_hash),
        ("epCurveVersion", &entry.ep_curve_version),
    ] {
        if value.trim().is_empty() || value.len() > 128 {
            return Err(ConfigError::new(
                at(field),
                format!("{field} must be a non-empty string of at most 128 characters"),
            ));
        }
    }
    if entry.protocol_version != protocol::MIN_PROTOCOL_VERSION {
        return Err(ConfigError::new(
            at("protocolVersion"),
            format!(
                "this host speaks protocol {}; the entry is stamped {}",
                protocol::MIN_PROTOCOL_VERSION,
                entry.protocol_version
            ),
        ));
    }
    let path = PathBuf::from(&entry.executable);
    if !path.is_absolute() {
        return Err(ConfigError::new(
            at("executable"),
            "executable must be an absolute path",
        ));
    }
    if !path.is_file() {
        return Err(ConfigError::new(
            at("executable"),
            format!("executable not found: {}", file_label(&path)),
        ));
    }
    for (position, arg) in entry.args.iter().enumerate() {
        let safe = arg.len() <= 512
            && !arg.is_empty()
            && arg.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(
                        c,
                        '-' | '_'
                            | '.'
                            | '/'
                            | '\\'
                            | ':'
                            | '='
                            | '+'
                            | '@'
                            | '%'
                            | '['
                            | ']'
                            | ' '
                    )
            });
        if !safe {
            return Err(ConfigError::new(
                at(&format!("args[{position}]")),
                "args entries must be simple printable strings",
            ));
        }
    }
    if !entry.args.is_empty() {
        // Engines are started without command-line arguments (UCI engines are configured through
        // `options`); `args` is validated for forward compatibility but not passed on.
        tracing::warn!(
            profile = %entry.id,
            "engines.json args are not passed to the engine; use options instead"
        );
    }
    let mut options = Vec::with_capacity(entry.options.len());
    for (name, value) in entry.options {
        if name.is_empty() || name.len() > 64 || name.contains('\n') {
            return Err(ConfigError::new(
                at("options"),
                "option names must be simple printable strings",
            ));
        }
        let text = match value {
            Value::Bool(flag) => flag.to_string(),
            Value::Number(number) => number.to_string(),
            Value::String(text) if text.len() <= 256 && !text.contains('\n') => text,
            _ => {
                return Err(ConfigError::new(
                    at("options"),
                    format!("UCI option \"{name}\" must be a number, boolean or short string"),
                ));
            }
        };
        options.push((name, text));
    }
    let max_depth = entry.max_depth.unwrap_or(40);
    if !(1..=100).contains(&max_depth) {
        return Err(ConfigError::new(at("maxDepth"), "maxDepth must be 1-100"));
    }
    Ok(ConfiguredEngine {
        stamp: EngineProfile {
            id: entry.id,
            version: entry.version,
            weights_hash: entry.weights_hash,
            // OpenPly is the desktop engine host: the stamp says so, as v1 requires.
            backend: ProfileBackend::Desktop,
            threads: entry.threads,
            hash_mb: entry.hash_mb,
            skill_limit: entry.skill_limit,
            ep_curve_version: entry.ep_curve_version,
            protocol_version: entry.protocol_version,
        },
        launch: EngineConfig {
            path,
            threads: entry.threads,
            hash_mb: entry.hash_mb,
            options,
        },
        max_depth,
    })
}

type CancelMap = Arc<Mutex<HashMap<String, watch::Sender<bool>>>>;

/// The production backend.
pub struct LiveBackend {
    runtime: tokio::runtime::Runtime,
    archive: Arc<Mutex<Option<Archive>>>,
    engines: EnginesConfig,
    /// The sealed live store, shared with its background worker.
    live: Arc<SealedLive>,
    /// Cancellation flags for in-flight v1 analyses (shared with the analysis tasks).
    cancels: CancelMap,
    default_profile: Option<String>,
    /// Primary ids of games whose review this host queued (`live.end`) and has not finished.
    reviews: Arc<Mutex<HashSet<String>>>,
    insights_cache: Mutex<Option<CachedInsights>>,
    /// Engine slots for v1 `analyze` ([`MAX_ANALYZE_ENGINES`]).
    analyze_slots: Arc<tokio::sync::Semaphore>,
    /// Engine slots for queued reviews ([`MAX_REVIEW_ENGINES`]).
    review_slots: Arc<tokio::sync::Semaphore>,
}

/// The last insights computation, reused while the archive looks the same.
struct CachedInsights {
    games: u64,
    analysed: u64,
    method: openply_core::AccuracyMethod,
    computed: std::time::Instant,
    claims: Vec<InsightClaim>,
    record: Option<InsightRecord>,
}

impl LiveBackend {
    /// Opens the archive and the engine config. Neither failure is fatal: the host still serves
    /// whatever is available and reports the rest in `hello.configErrors`.
    pub fn open(data_dir: &Path, config_path: &Path) -> Result<LiveBackend, RequestError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|error| {
                RequestError::new(
                    ErrorCode::InternalError,
                    format!("could not start the async runtime: {error}"),
                )
            })?;
        let mut errors = Vec::new();
        if let Err(error) = std::fs::create_dir_all(data_dir) {
            tracing::warn!(path = %data_dir.display(), %error, "data directory could not be created");
            errors.push(ConfigError::new(
                "dataDir",
                format!("data directory could not be created ({})", error.kind()),
            ));
        }
        let archive_path = data_dir.join("openply.sqlite");
        // The host must stay useful even when the archive is unusable: engine analysis does not
        // depend on it, and a panic from a shared component must not take the bridge down.
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // After an update the browser may start the host before the user starts the app. Only the
            // app can ask whether to upgrade without a copy, so then the archive is left to it.
            match openply_core::backup::copy_before_upgrade(&archive_path, now_ms()) {
                Ok(Some(copy)) => {
                    tracing::info!(backup = %copy.display(), "archive backed up before its upgrade");
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "could not back up the archive before upgrading it");
                    return None;
                }
            }
            Some(Archive::open(&archive_path))
        }));
        let archive = match opened {
            Ok(Some(Ok(archive))) => {
                if let Ok(accounts) = archive.list_accounts() {
                    crate::redact::protect(accounts.iter().map(|account| &account.username));
                }
                Some(archive)
            }
            Ok(None) => {
                errors.push(ConfigError::new(
                    file_label(&archive_path),
                    "archive needs an upgrade and could not be copied first; start OpenPly to \
                     decide what to do",
                ));
                None
            }
            Ok(Some(Err(error))) => {
                tracing::warn!(path = %archive_path.display(), %error, "archive could not be opened");
                errors.push(ConfigError::new(
                    file_label(&archive_path),
                    "archive could not be opened (see the host log)",
                ));
                None
            }
            Err(_) => {
                tracing::error!("opening the archive panicked; serving without it");
                errors.push(ConfigError::new(
                    file_label(&archive_path),
                    "archive could not be opened (internal error)",
                ));
                None
            }
        };
        let mut engines = EnginesConfig::load(config_path);
        errors.append(&mut engines.errors);
        engines.errors = errors;
        let sealed_live = archive
            .as_ref()
            .and_then(|archive| setting_bool(archive, SETTING_SEALED_LIVE))
            .unwrap_or(false);
        let live = Arc::new(SealedLive {
            store: Mutex::new(SealedStore::new(sealed_live, MAX_LIVE_GAMES, LIVE_MAX_AGE)),
            positions: Mutex::new(HashMap::new()),
            work: tokio::sync::Notify::new(),
        });
        let default_profile = archive
            .as_ref()
            .and_then(|archive| {
                archive
                    .get_setting(SETTING_ENGINE_PROFILE)
                    .ok()
                    .flatten()
                    .and_then(|value| value.as_str().map(str::to_string))
            })
            .filter(|id| engines.profile(id).is_some());
        let archive = Arc::new(Mutex::new(archive));
        if let Some(engine) = live_engine(&engines, default_profile.as_deref())
            && let Some(pass) = default_passes().pop()
        {
            runtime.spawn(sealed_worker(
                Arc::clone(&live),
                Arc::clone(&archive),
                engine.launch.clone(),
                pass,
            ));
        }
        Ok(LiveBackend {
            runtime,
            archive,
            engines,
            live,
            cancels: Arc::new(Mutex::new(HashMap::new())),
            default_profile,
            reviews: Arc::new(Mutex::new(HashSet::new())),
            insights_cache: Mutex::new(None),
            analyze_slots: Arc::new(tokio::sync::Semaphore::new(MAX_ANALYZE_ENGINES)),
            review_slots: Arc::new(tokio::sync::Semaphore::new(MAX_REVIEW_ENGINES)),
        })
    }

    fn with_archive<T>(
        &self,
        work: impl FnOnce(&Archive) -> Result<T, CoreError>,
    ) -> Result<Option<T>, RequestError> {
        let guard = self.archive.lock().expect("archive lock");
        match guard.as_ref() {
            Some(archive) => work(archive).map(Some).map_err(RequestError::from),
            None => Ok(None),
        }
    }

    /// Stores each readable game and reports one result per entry, in order.
    fn store(
        &self,
        entries: impl Iterator<Item = Result<Game, String>>,
        mode: ImportMode,
    ) -> Result<Vec<PushResult>, RequestError> {
        let mut results = Vec::new();
        for entry in entries {
            let result = match entry {
                Ok(game) if game.result == openply_core::GameResult::Unknown => PushResult {
                    game_id: Some(game.id.to_string()),
                    status: protocol::UpsertStatus::Failed,
                    error: Some("the game has no final result".to_string()),
                },
                Ok(game) => match self.with_archive(|archive| archive.import_game(&game, mode))? {
                    Some(result) => PushResult {
                        game_id: Some(result.game_id.to_string()),
                        status: result.outcome.into(),
                        error: None,
                    },
                    None => PushResult {
                        game_id: Some(game.id.to_string()),
                        status: protocol::UpsertStatus::Failed,
                        error: Some("the archive is not available".to_string()),
                    },
                },
                Err(error) => PushResult {
                    game_id: None,
                    status: protocol::UpsertStatus::Failed,
                    error: Some(error),
                },
            };
            results.push(result);
        }
        Ok(results)
    }

    fn require_archive(&self) -> Result<(), RequestError> {
        if self.archive.lock().expect("archive lock").is_some() {
            Ok(())
        } else {
            Err(RequestError::new(
                ErrorCode::Refused,
                "the OpenPly archive is not available; see configErrors in hello",
            ))
        }
    }

    fn engine_for(&self, id: &str) -> Result<ConfiguredEngine, RequestError> {
        self.engines.profile(id).cloned().ok_or_else(|| {
            RequestError::new(
                ErrorCode::UnknownProfile,
                format!("no configured engine profile \"{id}\"; check configErrors in hello"),
            )
        })
    }

    /// Runs a whole-game review in the background: fast pass first (stored as evals as it lands),
    /// then grading. The extension already has its `live.end` ack by then.
    fn queue_analysis(&self, game: Game, seed: Vec<PositionEval>, engine: ConfiguredEngine) {
        let archive = Arc::clone(&self.archive);
        let profile = engine.stamp.clone();
        let launch = engine.launch.clone();
        let pending = PendingReview::start(Arc::clone(&self.reviews), game.id.to_string());
        let slots = Arc::clone(&self.review_slots);
        self.runtime.spawn(async move {
            // Dropped on every exit path below, so `game.status` stops saying `queued`.
            let _pending = pending;
            // One review engine at a time; the game reads as `queued` while it waits.
            let Ok(_slot) = slots.acquire_owned().await else {
                return;
            };
            let mut engine = match Engine::start(launch).await {
                Ok(engine) => engine,
                Err(error) => {
                    tracing::warn!(%error, "could not start the engine for a queued review");
                    return;
                }
            };
            let passes = default_passes();
            let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
            let store = Arc::clone(&archive);
            let analysed_game = game.clone();
            let drain = tokio::spawn(async move {
                while let Some(progress) = progress_rx.recv().await {
                    if let Progress::PassDone { evals, .. } = progress {
                        // SQLite under a std mutex: keep it off the async workers.
                        let store = Arc::clone(&store);
                        let game = analysed_game.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            store_analysis(&store, &game, &evals, None, "a review pass");
                        })
                        .await;
                    }
                }
            });
            let (_cancel_tx, cancel_rx) = watch::channel(false);
            let result = analyse_game(
                &mut engine,
                &profile,
                &game,
                &passes,
                &seed,
                progress_tx,
                cancel_rx,
            )
            .await;
            let _ = engine.shutdown().await;
            let _ = drain.await;
            let evals: GameEvals = match result {
                Ok(evals) => evals,
                Err(error) => {
                    tracing::warn!(%error, "queued review failed");
                    return;
                }
            };
            let context = GradingContext {
                white_rating: game.white.rating,
                black_rating: game.black.rating,
                rules_version: RULES_VERSION.to_string(),
            };
            let analysis =
                match grade_game(&game, &evals, &context, &GradeOptions::default(), now_ms()) {
                    Ok(analysis) => analysis,
                    Err(error) => {
                        tracing::warn!(%error, "queued review could not be graded");
                        return;
                    }
                };
            let stored_game = game.clone();
            let _ = tokio::task::spawn_blocking(move || {
                store_analysis(
                    &archive,
                    &stored_game,
                    &evals,
                    Some(&analysis),
                    "the graded analysis",
                );
            })
            .await;
            tracing::info!(game = %game.id, profile = %profile.id, "queued review finished");
        });
    }

    /// Whether the sealed store accepts live data. The opt-in is re-read on every call, so a
    /// change the user makes in the app reaches a host that is already running.
    fn sealed_enabled(&self) -> bool {
        self.live.refresh(&self.archive)
    }
}

/// Writes evals (and, when graded, the analysis) for `game`; failures are only logged.
fn store_analysis(
    archive: &Mutex<Option<Archive>>,
    game: &Game,
    evals: &GameEvals,
    analysis: Option<&openply_core::GameAnalysis>,
    what: &str,
) {
    let guard = archive
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(archive) = guard.as_ref()
        && let Err(error) = archive.put_game_analysis(game, evals, analysis)
    {
        tracing::warn!(%error, "could not store {what}");
    }
}

/// Resolves when `cancel` reads `true` (never, if its sender goes away without cancelling).
async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow_and_update() {
            return;
        }
        if cancel.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Marks one game as queued by this host for as long as the value lives.
struct PendingReview {
    reviews: Arc<Mutex<HashSet<String>>>,
    game_id: String,
}

impl PendingReview {
    fn start(reviews: Arc<Mutex<HashSet<String>>>, game_id: String) -> PendingReview {
        reviews
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(game_id.clone());
        PendingReview { reviews, game_id }
    }
}

impl Drop for PendingReview {
    fn drop(&mut self) {
        self.reviews
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.game_id);
    }
}

/// Turns an insights report into the wire summary: "work on next" items first (by rank), then
/// established claims by rating impact, then established claims without one. Emerging claims
/// only appear as focus items; resolved and stale claims, observations, and claims with no wire
/// dimension stay in the app.
pub fn summary_claims(claims: &[openply_insights::Claim]) -> Vec<InsightClaim> {
    use openply_insights::{Family, Kind, Status};
    let mut picked: Vec<&openply_insights::Claim> = claims
        .iter()
        .filter(|claim| protocol::insight_dimension(&claim.id).is_some())
        .filter(|claim| match claim.status {
            Status::Established => true,
            Status::Emerging => claim.focus_rank.is_some(),
            Status::Resolved | Status::Stale => false,
        })
        .filter(|claim| claim.kind != Kind::Observation || claim.family == Family::Trends)
        .collect();
    let impact = |claim: &openply_insights::Claim| {
        claim
            .impact
            .as_ref()
            .map_or(0.0, |impact| impact.rating_points)
    };
    picked.sort_by(|a, b| {
        let rank = |claim: &openply_insights::Claim| claim.focus_rank.unwrap_or(u32::MAX);
        rank(a)
            .cmp(&rank(b))
            .then_with(|| impact(b).total_cmp(&impact(a)))
            .then_with(|| a.id.cmp(&b.id))
    });
    picked
        .into_iter()
        .map(|claim| {
            let kind = if claim.family == Family::Trends {
                "trend"
            } else {
                match claim.kind {
                    Kind::Strength => "strength",
                    Kind::Weakness | Kind::Observation => "weakness",
                }
            };
            // The most telling games first, then the rest of the evidence, without repeats.
            let mut game_ids: Vec<String> = Vec::new();
            for id in claim.example_ids.iter().chain(claim.game_ids.iter()) {
                if game_ids.len() == protocol::MAX_INSIGHT_GAME_IDS {
                    break;
                }
                if !game_ids.contains(id) {
                    game_ids.push(id.clone());
                }
            }
            InsightClaim {
                id: claim.id.clone(),
                kind: kind.to_string(),
                dimension: protocol::insight_dimension(&claim.id)
                    .unwrap_or_default()
                    .to_string(),
                text: claim.body.clone(),
                game_ids,
                title: Some(claim.title.clone()).filter(|text| !text.is_empty()),
                action: Some(claim.action.clone()).filter(|text| !text.is_empty()),
                status: Some(
                    match claim.status {
                        Status::Established => "established",
                        _ => "emerging",
                    }
                    .to_string(),
                ),
                focus_rank: claim.focus_rank,
                rating_points: claim
                    .impact
                    .as_ref()
                    .map(|impact| (impact.rating_points * 10.0).round() / 10.0),
                game_count: Some(claim.game_ids.len() as u32),
            }
        })
        .collect()
}

/// The owner's record; `None` when no game could be attributed (nothing honest to show).
pub fn summary_record(report: &openply_insights::InsightsReport) -> Option<InsightRecord> {
    let summary = &report.summary;
    if summary.wins + summary.draws + summary.losses == 0 {
        return None;
    }
    let round = |value: Option<f64>| value.map(|value| (value * 10.0).round() / 10.0);
    Some(InsightRecord {
        wins: summary.wins,
        draws: summary.draws,
        losses: summary.losses,
        accuracy: round(summary.mean_accuracy),
        recent_accuracy: round(summary.recent_accuracy),
        previous_accuracy: round(summary.previous_accuracy),
    })
}

/// The sealed live store, the boards of the live games and the worker's wake-up, shared between
/// the request handlers and the background worker that analyses live positions.
///
/// Lock order: whenever both are needed, acquire `store` before `positions` (and never hold the
/// archive lock across either).
struct SealedLive {
    store: Mutex<SealedStore>,
    /// Board state of each live game, used only to turn SAN into UCI.
    positions: Mutex<HashMap<String, Chess>>,
    /// Woken when a live ply queues a position.
    work: tokio::sync::Notify,
}

impl SealedLive {
    /// Re-reads `link.sealed_live` and applies it to the store. Switching it off drops every live
    /// game, unrevealed, with whatever was analysed so far. Without an archive the feature is off.
    fn refresh(&self, archive: &Mutex<Option<Archive>>) -> bool {
        let wanted = archive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .and_then(|archive| setting_bool(archive, SETTING_SEALED_LIVE))
            .unwrap_or(false);
        let turned_off = {
            let mut store = self.store.lock().expect("sealed lock");
            let was = store.is_enabled();
            if was != wanted {
                store.set_enabled(wanted);
            }
            let turned_off = was && !wanted;
            if turned_off {
                self.positions.lock().expect("positions lock").clear();
            }
            turned_off
        };
        if turned_off {
            tracing::info!("sealed live analysis was switched off; live games dropped unrevealed");
        }
        wanted
    }

    /// Analyses the oldest queued live position, if there is one, and seals the result into the
    /// store. Returns whether a position was taken. Nothing about the result leaves this function
    /// except through the store, which reveals it only at `live.end`.
    async fn analyse_next<E: GameEngine>(
        &self,
        engine: &mut E,
        pass: &Pass,
    ) -> Result<bool, EngineError> {
        let Some(job) = self.store.lock().expect("sealed lock").next_job() else {
            return Ok(false);
        };
        let (_cancel_tx, mut cancel) = watch::channel(false);
        let eval = engine
            .analyse_one(job.fen(), pass.limit, pass.multipv, &mut cancel)
            .await?;
        // A game that ended, was abandoned or was switched off meanwhile drops the result.
        self.store.lock().expect("sealed lock").store(job, eval);
        Ok(true)
    }
}

/// The engine live positions are analysed with: the one `live.end` queues the review on.
fn live_engine<'a>(
    engines: &'a EnginesConfig,
    default_profile: Option<&str>,
) -> Option<&'a ConfiguredEngine> {
    match default_profile {
        Some(id) => engines.profile(id),
        None => engines.engines.first(),
    }
}

/// Background worker for sealed live analysis (docs/review-spec.md section 8): analyses each live
/// position at the deepest default pass while the game is played, so the review queued by
/// `live.end` starts from those evals instead of from nothing. The engine starts on the first
/// queued position and stops after [`LIVE_ENGINE_IDLE`] without work or as soon as the feature is
/// switched off.
async fn sealed_worker(
    live: Arc<SealedLive>,
    archive: Arc<Mutex<Option<Archive>>>,
    launch: EngineConfig,
    pass: Pass,
) {
    let mut engine: Option<Engine> = None;
    let mut idle_since = std::time::Instant::now();
    loop {
        // SQLite under a std mutex: keep it off the async workers.
        let refresh = {
            let live = Arc::clone(&live);
            let archive = Arc::clone(&archive);
            tokio::task::spawn_blocking(move || live.refresh(&archive)).await
        };
        let enabled = refresh.unwrap_or(false);
        if !enabled {
            if let Some(engine) = engine.take() {
                let _ = engine.shutdown().await;
            }
            // Nothing can be queued while the feature is off; the next live message wakes us.
            live.work.notified().await;
            continue;
        }
        let (has_work, tracking) = {
            let store = live.store.lock().expect("sealed lock");
            (store.has_pending_jobs(), store.is_tracking())
        };
        if !has_work {
            if idle_since.elapsed() >= LIVE_ENGINE_IDLE
                && let Some(engine) = engine.take()
            {
                let _ = engine.shutdown().await;
            }
            if tracking || engine.is_some() {
                // Keep re-reading the opt-in while a game is live (and the engine waits to idle out).
                let _ = tokio::time::timeout(LIVE_TOGGLE_POLL, live.work.notified()).await;
            } else {
                live.work.notified().await;
            }
            continue;
        }
        if engine.is_none() {
            match Engine::start(launch.clone()).await {
                Ok(started) => engine = Some(started),
                Err(error) => {
                    tracing::warn!(%error, "could not start the engine for sealed live analysis");
                    // Leave the positions queued; the review analyses whatever is left.
                    let _ = tokio::time::timeout(LIVE_ENGINE_IDLE, live.work.notified()).await;
                    continue;
                }
            }
        }
        let Some(running) = engine.as_mut() else {
            continue;
        };
        if let Err(error) = live.analyse_next(running, &pass).await {
            tracing::warn!(%error, "a sealed live position could not be analysed");
            if let Some(engine) = engine.take() {
                let _ = engine.shutdown().await;
            }
        }
        idle_since = std::time::Instant::now();
    }
}

fn setting_bool(archive: &Archive, key: &str) -> Option<bool> {
    archive
        .get_setting(key)
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
}

fn seal_error(error: SealError) -> RequestError {
    match error {
        SealError::Disabled => RequestError::new(
            ErrorCode::Disabled,
            "sealed live analysis is disabled in OpenPly's settings",
        ),
        SealError::UnknownLiveId => {
            RequestError::new(ErrorCode::Refused, "this live game was not begun")
        }
        SealError::OutOfOrder => {
            RequestError::invalid("live plies must arrive in order without gaps")
        }
        SealError::TooManyLiveGames => RequestError::new(
            ErrorCode::Refused,
            format!("at most {MAX_LIVE_GAMES} live games may be tracked at once"),
        ),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Turns a SAN move into UCI in the context of one position.
fn uci_from_san(position: &Chess, san: &str) -> Result<String, RequestError> {
    let parsed = SanPlus::from_str(san)
        .map_err(|_| RequestError::invalid(format!("\"{san}\" is not a SAN move")))?;
    let mv = parsed.san.to_move(position).map_err(|_| {
        RequestError::invalid(format!(
            "\"{san}\" is not legal in the live game's position"
        ))
    })?;
    Ok(mv.to_uci(position.castles().mode()).to_string())
}

fn parse_position(fen: &str) -> Result<Chess, RequestError> {
    Fen::from_ascii(fen.as_bytes())
        .map_err(|error| RequestError::invalid(format!("invalid FEN: {error}")))?
        .into_position(CastlingMode::Standard)
        .map_err(|error| RequestError::invalid(format!("illegal position: {error}")))
}

impl std::fmt::Debug for LiveBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveBackend")
            .field("engines", &self.engines.engines.len())
            .finish_non_exhaustive()
    }
}

impl Backend for LiveBackend {
    fn describe(&self) -> HostDescription {
        // Each read takes the archive lock on its own: a guard held as a temporary inside the
        // struct literal would still be held when the next field locks it again.
        let archive_available = self.archive.lock().expect("archive lock").is_some();
        let sealed_live = self.sealed_enabled();
        HostDescription {
            backends: vec!["desktop".to_string()],
            max_depth: self
                .engines
                .engines
                .iter()
                .map(|engine| engine.max_depth)
                .max()
                .unwrap_or(0),
            threads: self
                .engines
                .engines
                .iter()
                .map(|engine| engine.stamp.threads)
                .max()
                .unwrap_or(0),
            engine: protocol::ENGINE_NAME.to_string(),
            version: protocol::HOST_VERSION.to_string(),
            profiles: self
                .engines
                .engines
                .iter()
                .map(|engine| engine.stamp.clone())
                .collect(),
            config_errors: self.engines.errors.clone(),
            archive_available,
            sealed_live,
        }
    }

    fn analyze(&self, job: AnalyzeJob) -> Result<(), RequestError> {
        let engine = self.engine_for(&job.params.profile.id)?;
        let limit = match (job.params.depth, job.params.nodes, job.params.movetime) {
            (Some(depth), _, _) => SearchLimit::Depth(depth.min(engine.max_depth)),
            (_, Some(nodes), _) => SearchLimit::Nodes(nodes),
            (_, _, Some(movetime)) => SearchLimit::MoveTimeMs(movetime),
            _ => SearchLimit::Depth(engine.max_depth),
        };
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.cancels
            .lock()
            .expect("cancel lock")
            .insert(job.request_id.clone(), cancel_tx);
        let sink = job.sink.clone();
        let request_id = job.request_id.clone();
        let fen = job.params.fen.clone();
        let multipv = job.params.multipv;
        let cancels = Arc::clone(&self.cancels);
        let slots = Arc::clone(&self.analyze_slots);
        let mut cancel_rx = cancel_rx;
        self.runtime.spawn(async move {
            let cancelled_done = |sink: &crate::server::FrameSink, request_id: &str| {
                sink.send(protocol::done_frame(
                    request_id,
                    &AnalysisDone {
                        best_move: None,
                        cancelled: true,
                        depth: None,
                        nodes: None,
                    },
                ));
            };
            // Wait for an engine slot; a cancel while waiting ends the request without starting
            // a process at all.
            let slot = tokio::select! {
                slot = Arc::clone(&slots).acquire_owned() => slot.ok(),
                _ = cancelled(&mut cancel_rx) => None,
            };
            let Some(_slot) = slot else {
                cancels.lock().expect("cancel lock").remove(&request_id);
                cancelled_done(&sink, &request_id);
                return;
            };
            let mut engine = match Engine::start(engine.launch).await {
                Ok(engine) => engine,
                Err(error) => {
                    sink.send(RequestError::from(error).to_frame(Some(&request_id)));
                    sink.send(protocol::done_frame(
                        &request_id,
                        &AnalysisDone {
                            best_move: None,
                            cancelled: false,
                            depth: None,
                            nodes: None,
                        },
                    ));
                    cancels.lock().expect("cancel lock").remove(&request_id);
                    return;
                }
            };
            let outcome = if *cancel_rx.borrow() {
                Err(openply_engine::EngineError::Cancelled)
            } else {
                // A cancel during the search sends `stop` to the engine, which answers with its
                // `bestmove` promptly; `analyse` then reports `Cancelled`.
                let handle = engine.handle();
                let search = engine.analyse(&fen, limit, multipv);
                tokio::pin!(search);
                tokio::select! {
                    outcome = &mut search => outcome,
                    _ = cancelled(&mut cancel_rx) => {
                        handle.stop();
                        search.await
                    }
                }
            };
            let _ = engine.shutdown().await;
            cancels.lock().expect("cancel lock").remove(&request_id);
            match outcome {
                Ok(eval) => {
                    // A cancel that lands after the search finished still suppresses the result.
                    let cancelled = *cancel_rx.borrow();
                    let pvs: Vec<PrincipalVariation> = eval
                        .lines
                        .iter()
                        .map(|line| {
                            let (cp, mate) = protocol::score_parts(line.score);
                            PrincipalVariation {
                                mv: line.uci.clone(),
                                cp,
                                mate,
                                pv: line.pv.clone(),
                            }
                        })
                        .collect();
                    let nodes = eval.lines.first().and_then(|line| line.nodes);
                    if !cancelled && !pvs.is_empty() {
                        sink.send(protocol::update_frame(
                            &request_id,
                            &AnalysisUpdate {
                                depth: eval.depth,
                                nodes,
                                pvs,
                            },
                        ));
                    }
                    sink.send(protocol::done_frame(
                        &request_id,
                        &AnalysisDone {
                            best_move: eval.best().map(|line| line.uci.clone()),
                            cancelled,
                            depth: Some(eval.depth),
                            nodes,
                        },
                    ));
                }
                Err(openply_engine::EngineError::Cancelled) => {
                    sink.send(protocol::done_frame(
                        &request_id,
                        &AnalysisDone {
                            best_move: None,
                            cancelled: true,
                            depth: None,
                            nodes: None,
                        },
                    ));
                }
                Err(error) => {
                    sink.send(RequestError::from(error).to_frame(Some(&request_id)));
                    sink.send(protocol::done_frame(
                        &request_id,
                        &AnalysisDone {
                            best_move: None,
                            cancelled: false,
                            depth: None,
                            nodes: None,
                        },
                    ));
                }
            }
        });
        Ok(())
    }

    fn cancel(&self, request_id: &str) {
        if let Some(sender) = self.cancels.lock().expect("cancel lock").remove(request_id) {
            let _ = sender.send(true);
        }
    }

    fn push(&self, envelope: &Value) -> Result<Vec<PushResult>, RequestError> {
        self.require_archive()?;
        let text = serde_json::to_string(envelope).map_err(|error| {
            RequestError::invalid(format!("envelope could not be re-encoded ({error})"))
        })?;
        let parsed = openply_core::envelope::parse_envelope(&text, true)?;
        // An extension may push without being asked, so a game the user deleted stays deleted.
        self.store(
            parsed
                .into_iter()
                .map(|entry| entry.map_err(|error| error.to_string())),
            ImportMode::Automatic,
        )
    }

    fn add(&self, games: &[Value]) -> Result<Vec<PushResult>, RequestError> {
        self.require_archive()?;
        // Sent by hand, like an import in the app: it brings back a deleted game.
        self.store(
            games
                .iter()
                .map(|entry| crate::finished::read(entry, now_ms())),
            ImportMode::Manual,
        )
    }

    fn has(&self, game_ids: &[String]) -> Result<Vec<GamePresence>, RequestError> {
        self.require_archive()?;
        let mut presence = Vec::with_capacity(game_ids.len());
        for id in game_ids {
            let resolved = self
                .with_archive(|archive| archive.resolve_id(id))?
                .flatten();
            match resolved {
                Some(primary) => {
                    let analysis = self
                        .with_archive(|archive| archive.get_analysis(&primary, None))?
                        .flatten();
                    presence.push(GamePresence {
                        game_id: id.clone(),
                        present: true,
                        analysed_depth: analysis.as_ref().map(|analysis| analysis.depth),
                        profile: analysis.map(|analysis| analysis.profile),
                    });
                }
                None => presence.push(GamePresence {
                    game_id: id.clone(),
                    present: false,
                    analysed_depth: None,
                    profile: None,
                }),
            }
        }
        Ok(presence)
    }

    fn analysis(&self, game_id: &str) -> Result<AnalysisPayload, RequestError> {
        self.require_archive()?;
        let absent = AnalysisPayload {
            game_id: game_id.to_string(),
            present: false,
            profile: None,
            depth: None,
            complete: None,
            evals: Vec::new(),
        };
        let Some(primary) = self
            .with_archive(|archive| archive.resolve_id(game_id))?
            .flatten()
        else {
            return Ok(absent);
        };
        let Some(game) = self
            .with_archive(|archive| archive.get_game(&primary))?
            .flatten()
        else {
            return Ok(absent);
        };
        // The reply carries positions, and the extension runs in a browser. A failed lookup
        // returns an error, not the positions.
        if self
            .with_archive(|archive| archive.is_local_only(&game))?
            .unwrap_or(true)
        {
            return Ok(absent);
        }
        let Some(analysis) = self
            .with_archive(|archive| archive.get_analysis(&primary, None))?
            .flatten()
        else {
            return Ok(absent);
        };
        Ok(AnalysisPayload {
            game_id: game_id.to_string(),
            present: true,
            profile: Some(analysis.profile.clone()),
            depth: Some(analysis.depth),
            complete: Some(matches!(
                analysis.status,
                openply_core::AnalysisStatus::Complete
            )),
            evals: protocol::ply_evals_from(&game, &analysis),
        })
    }

    fn insights(&self, limit: usize) -> Result<InsightSummary, RequestError> {
        self.require_archive()?;
        let games = self
            .with_archive(|archive| archive.count_games(&GameQuery::default()))?
            .unwrap_or(0);
        let analysed = self
            .with_archive(|archive| {
                archive.count_games(&GameQuery {
                    analysed_only: true,
                    ..GameQuery::default()
                })
            })?
            .unwrap_or(0);
        let method = self
            .with_archive(|archive| archive.get_setting(SETTING_ACCURACY_METHOD))?
            .flatten()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or(openply_core::AccuracyMethod::Lichess);
        let mut cache = self.insights_cache.lock().expect("insights cache lock");
        let fresh = cache.as_ref().is_some_and(|cached| {
            cached.games == games
                && cached.analysed == analysed
                && cached.method == method
                && cached.computed.elapsed() < INSIGHTS_CACHE_TTL
        });
        if !fresh {
            let report = self
                .with_archive(|archive| {
                    openply_insights::insights(
                        archive,
                        &openply_insights::InsightsFilter::default(),
                        method,
                        now_ms(),
                    )
                })?
                .ok_or_else(|| {
                    RequestError::new(ErrorCode::Refused, "the OpenPly archive is not available")
                })?;
            *cache = Some(CachedInsights {
                games,
                analysed,
                method,
                computed: std::time::Instant::now(),
                claims: summary_claims(&report.claims),
                record: summary_record(&report),
            });
        }
        let cached = cache.as_ref().expect("filled above");
        Ok(InsightSummary {
            generated_at: now_ms(),
            counts: InsightCounts {
                games,
                analysed,
                insights: cached.claims.len() as u64,
            },
            insights: cached.claims.iter().take(limit).cloned().collect(),
            record: cached.record.clone(),
        })
    }

    fn status(&self, game_ids: &[String]) -> Result<Vec<GameStatus>, RequestError> {
        self.require_archive()?;
        let marker = self
            .with_archive(|archive| archive.get_setting(SETTING_ANALYSIS_QUEUE))?
            .and_then(|value| QueueMarker::from_setting(value, now_ms()));
        let reviews = self.reviews.lock().expect("reviews lock").clone();
        let mut states = Vec::with_capacity(game_ids.len());
        for id in game_ids {
            let Some(primary) = self
                .with_archive(|archive| archive.resolve_id(id))?
                .flatten()
            else {
                states.push(GameStatus::not_archived(id));
                continue;
            };
            let analysis = self
                .with_archive(|archive| archive.get_analysis(&primary, None))?
                .flatten();
            let primary = primary.to_string();
            let queued = marker
                .as_ref()
                .and_then(|marker| marker.position(&primary))
                .or_else(|| reviews.contains(&primary).then_some(false));
            let complete = analysis
                .as_ref()
                .map(|analysis| analysis.status == openply_core::AnalysisStatus::Complete);
            let state = match (queued, &analysis) {
                (Some(_), _) => GameState::Queued,
                (None, Some(_)) => GameState::ReviewReady,
                (None, None) => GameState::Archived,
            };
            states.push(GameStatus {
                game_id: id.clone(),
                state,
                analysed_depth: analysis.as_ref().map(|analysis| analysis.depth),
                complete,
                active: queued,
            });
        }
        Ok(states)
    }

    fn open_app(&self, route: &str) -> Result<String, RequestError> {
        crate::deep_link::open(route)
            .map_err(|error| RequestError::new(ErrorCode::AppOpenFailed, error))
    }

    fn live_begin(&self, live_id: &str, initial_fen: &str) -> Result<(), RequestError> {
        // With the feature off every `live.*` answers `disabled`, before anything is looked at.
        if !self.sealed_enabled() {
            return Err(seal_error(SealError::Disabled));
        }
        let position = parse_position(initial_fen)?;
        {
            let mut store = self.live.store.lock().expect("sealed lock");
            let ack = store.begin(live_id, initial_fen).map_err(seal_error)?;
            if !ack.accepted {
                return Err(RequestError::invalid(
                    "initialFen is not a usable starting position",
                ));
            }
            self.live
                .positions
                .lock()
                .expect("positions lock")
                .insert(live_id.to_string(), position);
        }
        self.live.work.notify_one();
        Ok(())
    }

    fn live_ply(&self, ply: &LivePly) -> Result<(), RequestError> {
        if !self.sealed_enabled() {
            return Err(seal_error(SealError::Disabled));
        }
        {
            let mut store = self.live.store.lock().expect("sealed lock");
            let mut positions = self.live.positions.lock().expect("positions lock");
            let uci = match &ply.uci {
                Some(uci) => uci.clone(),
                None => {
                    let position = positions.get(&ply.live_id).ok_or_else(|| {
                        RequestError::new(
                            ErrorCode::Refused,
                            format!("live game \"{}\" was not begun", ply.live_id),
                        )
                    })?;
                    uci_from_san(position, &ply.san)?
                }
            };
            let ack = store
                .ply(&ply.live_id, ply.ply, &uci, ply.clock_ms)
                .map_err(seal_error)?;
            if !ack.accepted {
                // The store refused the move (it is not legal in the live game's position) and did
                // not advance; say so, exactly like an illegal SAN, instead of acknowledging it.
                return Err(RequestError::invalid(format!(
                    "\"{uci}\" is not legal in the live game's position"
                )));
            }
            if let Some(position) = positions.get_mut(&ply.live_id) {
                match uci.parse::<UciMove>() {
                    Ok(mv) => match mv.to_move(position) {
                        Ok(legal) => position.play_unchecked(legal),
                        Err(error) => tracing::warn!(
                            %error,
                            live_id = %ply.live_id,
                            %uci,
                            "could not replay a live ply"
                        ),
                    },
                    Err(error) => {
                        tracing::warn!(%error, live_id = %ply.live_id, %uci, "unreadable live ply")
                    }
                }
            }
        }
        self.live.work.notify_one();
        Ok(())
    }

    fn live_end(&self, live_id: &str, game_id: &str, result: &str) -> Result<(), RequestError> {
        if !self.sealed_enabled() {
            return Err(seal_error(SealError::Disabled));
        }
        self.require_archive()?;
        // Resolve merged / alternate ids just like `has`, `analysis` and `status`.
        let primary = self
            .with_archive(|archive| archive.resolve_id(game_id))?
            .flatten();
        // Everything the review needs is checked *before* the live entry is consumed, so a
        // refusal leaves it in place: the extension can push the game and send `live.end` again.
        let game = match &primary {
            Some(primary) => self
                .with_archive(|archive| archive.get_game(primary))?
                .flatten(),
            None => None,
        };
        let (Some(primary), Some(game)) = (primary, game) else {
            return Err(RequestError::new(
                ErrorCode::UnknownGame,
                format!(
                    "game \"{}\" is not in the archive; push it with archive.push, then send live.end again",
                    protocol::clip(game_id)
                ),
            ));
        };
        if game.result == openply_core::GameResult::Unknown || game.result.as_pgn() != result {
            return Err(RequestError::invalid(
                "result must match the finished game in the archive",
            ));
        }
        let engine = match &self.default_profile {
            Some(id) => self.engine_for(id)?,
            None => self.engines.engines.first().cloned().ok_or_else(|| {
                RequestError::new(
                    ErrorCode::Refused,
                    "no engine is configured, so no review can be queued",
                )
            })?,
        };
        let seed = {
            let mut store = self.live.store.lock().expect("sealed lock");
            let seed = store.end(live_id, &primary).map_err(seal_error)?;
            self.live
                .positions
                .lock()
                .expect("positions lock")
                .remove(live_id);
            seed
        };
        tracing::info!(%game_id, primary = %primary, result, seeded = seed.len(), "live game ended; review queued");
        self.queue_analysis(game, seed, engine);
        Ok(())
    }

    fn live_abandon(&self, live_id: &str) -> Result<(), RequestError> {
        if !self.sealed_enabled() {
            return Err(seal_error(SealError::Disabled));
        }
        {
            let mut store = self.live.store.lock().expect("sealed lock");
            store.abandon(live_id);
            self.live
                .positions
                .lock()
                .expect("positions lock")
                .remove(live_id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::GameId;

    const FIXTURE: &str = r#"{
      "profiles": [
        {
          "id": "fake-uci",
          "version": "1.0",
          "weightsHash": "fixture-no-weights",
          "threads": 1,
          "hashMb": 16,
          "epCurveVersion": "lichess-win-percent-v1",
          "protocolVersion": 1,
          "executable": "__EXECUTABLE__",
          "args": [],
          "options": {"Ponder": false},
          "maxDepth": 24
        }
      ]
    }"#;

    fn fixture(exe: &Path) -> String {
        FIXTURE.replace(
            "__EXECUTABLE__",
            &exe.to_string_lossy().replace('\\', "\\\\"),
        )
    }

    #[test]
    fn accepts_a_profile_whose_executable_exists() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("engine.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let config = EnginesConfig::parse(&fixture(&exe), Path::new("engines.json"));
        assert!(config.errors.is_empty(), "{:?}", config.errors);
        let engine = config.profile("fake-uci").unwrap();
        assert_eq!(engine.max_depth, 24);
        assert_eq!(engine.stamp.hash_mb, 16);
        assert_eq!(
            engine.launch.options,
            vec![("Ponder".to_string(), "false".to_string())]
        );
    }

    #[test]
    fn reports_a_missing_executable_as_a_config_error() {
        let config = EnginesConfig::parse(
            &fixture(Path::new("C:/engines/missing.exe")),
            Path::new("engines.json"),
        );
        assert!(config.engines.is_empty());
        assert_eq!(config.errors.len(), 1);
        assert_eq!(config.errors[0].code, "config_error");
        assert!(config.errors[0].path.ends_with("executable"));
    }

    #[test]
    fn a_missing_executable_is_named_without_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing-engine.exe");
        let config = EnginesConfig::parse(&fixture(&missing), Path::new("engines.json"));
        assert_eq!(config.errors.len(), 1);
        // The extension learns which file is missing, not where the user keeps it.
        assert_eq!(
            config.errors[0].message,
            "executable not found: missing-engine.exe"
        );
    }

    #[test]
    fn an_unreadable_config_is_reported_without_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let config = EnginesConfig::load(&dir.path().join("engines.json"));
        assert_eq!(config.errors.len(), 1);
        assert_eq!(config.errors[0].path, "engines.json");
        let leaked = dir.path().to_string_lossy();
        assert!(!config.errors[0].message.contains(leaked.as_ref()));
    }

    #[test]
    fn refuses_a_relative_executable() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("engine.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let relative = FIXTURE.replace(
            "__EXECUTABLE__",
            exe.file_name().unwrap().to_string_lossy().as_ref(),
        );
        let config = EnginesConfig::parse(&relative, Path::new("engines.json"));
        assert_eq!(config.errors.len(), 1);
        assert!(config.errors[0].message.contains("absolute"));
    }

    #[test]
    fn refuses_a_stamp_for_another_protocol() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("engine.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let text = fixture(&exe).replace("\"protocolVersion\": 1", "\"protocolVersion\": 2");
        let config = EnginesConfig::parse(&text, Path::new("engines.json"));
        assert_eq!(config.errors.len(), 1);
        assert!(config.errors[0].message.contains("protocol"));
    }

    #[test]
    fn missing_file_is_one_structured_error_and_no_engines() {
        let config = EnginesConfig::load(Path::new("C:/definitely/not/here.json"));
        assert!(config.engines.is_empty());
        assert_eq!(config.errors.len(), 1);
    }

    #[test]
    fn live_begin_is_refused_while_the_feature_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), Path::new("C:/none/engines.json")).unwrap();
        assert!(
            !backend.describe().sealed_live,
            "sealed live is off by default"
        );
        let error = backend
            .live_begin("live-1", openply_core::START_FEN)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Disabled);
    }

    fn claim(id: &str, status: openply_insights::Status) -> openply_insights::Claim {
        use openply_insights::{Basis, Claim, Family, Kind, Unit};
        Claim {
            id: id.to_string(),
            family: match id.split(':').next().unwrap() {
                "openings" => Family::Openings,
                "time" => Family::Time,
                "trends" => Family::Trends,
                "splits" => Family::Splits,
                _ => Family::Errors,
            },
            kind: Kind::Weakness,
            status,
            basis: Basis::Tested,
            title: format!("title of {id}"),
            body: format!("body of {id}"),
            action: String::new(),
            n: 30,
            n_unit: "games".to_string(),
            needs_more: 0,
            unit: Unit::Share,
            effect: -0.1,
            ci_low: -0.2,
            ci_high: -0.05,
            baseline: None,
            value: None,
            p_value: None,
            q_value: None,
            impact: None,
            game_ids: (0..80).map(|i| format!("g{i}")).collect(),
            example_ids: vec!["g70".to_string(), "g3".to_string()],
            first_game_at: None,
            last_game_at: None,
            focus_rank: None,
        }
    }

    #[test]
    fn summary_puts_focus_first_then_impact_and_drops_what_the_wire_cannot_say() {
        use openply_insights::{Impact, Status};
        let mut small = claim("time:flag:losses", Status::Established);
        small.impact = Some(Impact {
            score_per_game: 0.01,
            rating_points: 4.04,
        });
        let mut big = claim("openings:white:sicilian", Status::Established);
        big.impact = Some(Impact {
            score_per_game: 0.05,
            rating_points: 20.0,
        });
        let mut focus = claim("errors:cause:hung_piece", Status::Emerging);
        focus.focus_rank = Some(1);
        focus.action = "Check every capture.".to_string();
        let emerging = claim("errors:rushed:critical", Status::Emerging);
        let resolved = claim("time:scramble:score", Status::Resolved);
        let split = claim("splits:color:black", Status::Established);
        let mut trend = claim("trends:accuracy:blitz", Status::Established);
        trend.kind = openply_insights::Kind::Observation;

        let wire = summary_claims(&[small, big, focus, emerging, resolved, split, trend]);
        let ids: Vec<&str> = wire.iter().map(|claim| claim.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "errors:cause:hung_piece",
                "openings:white:sicilian",
                "time:flag:losses",
                "trends:accuracy:blitz"
            ]
        );
        assert_eq!(wire[0].dimension, "tactics");
        assert_eq!(wire[0].status.as_deref(), Some("emerging"));
        assert_eq!(wire[0].action.as_deref(), Some("Check every capture."));
        assert_eq!(wire[1].action, None, "empty advice is omitted");
        assert_eq!(wire[2].rating_points, Some(4.0));
        assert_eq!(wire[3].kind, "trend");
        // Examples lead, no repeats, capped; the full count travels separately.
        assert_eq!(wire[0].game_ids[..3], ["g70", "g3", "g0"]);
        assert_eq!(wire[0].game_ids.len(), protocol::MAX_INSIGHT_GAME_IDS);
        assert_eq!(wire[0].game_count, Some(80));
        for claim in &wire {
            assert!(protocol::INSIGHT_DIMENSIONS.contains(&claim.dimension.as_str()));
        }
    }

    fn push_game(backend: &LiveBackend, id: &str) -> protocol::UpsertStatus {
        push_with_result(backend, id, "1-0")
    }

    #[test]
    fn push_refuses_unfinished_games() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        assert_eq!(
            push_with_result(&backend, "chesscom:1234", "*"),
            protocol::UpsertStatus::Failed
        );
    }

    #[test]
    fn live_end_checks_the_archive_before_consuming_the_live_game() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let game = openply_import::pgn::parse_pgn("1. e4 *", None, 0)
            .remove(0)
            .unwrap();
        backend
            .with_archive(|archive| {
                archive.set_setting(SETTING_SEALED_LIVE, &serde_json::json!(true))?;
                archive.upsert_game(&game)
            })
            .unwrap();
        backend.live_begin("live", openply_core::START_FEN).unwrap();
        let err = backend
            .live_end("live", game.id.as_str(), "1-0")
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidRequest);
        assert!(backend.live.positions.lock().unwrap().contains_key("live"));
    }

    fn push_with_result(backend: &LiveBackend, id: &str, result: &str) -> protocol::UpsertStatus {
        let envelope = serde_json::json!({
            "format": "openskak.games.v1",
            "exportedAt": 1735689600000_i64,
            "games": [{
                "id": id,
                "source": "chesscom",
                "pgn": "",
                "white": "alex",
                "black": "opponent",
                "userColor": "w",
                "timeControl": {"initial": 180, "increment": 2, "family": "blitz"},
                "rated": true,
                "result": result,
                "ratedAt": 1735689600000_i64,
                "initialFen": openply_core::START_FEN,
                "moves": [{
                    "san": "e4",
                    "uci": "e2e4",
                    "fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
                }],
                "importedAt": 1735689600000_i64,
                "updatedAt": 1735689600000_i64
            }]
        });
        backend.push(&envelope).unwrap().remove(0).status
    }

    fn push_one_game(backend: &LiveBackend, id: &str) {
        assert_eq!(push_game(backend, id), protocol::UpsertStatus::Inserted);
    }

    #[test]
    fn a_repeat_push_does_not_restore_a_deleted_game() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let id = "chesscom:1234";
        push_one_game(&backend, id);
        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        archive
            .delete_games(&[openply_core::GameId(id.into())])
            .unwrap();
        assert_eq!(push_game(&backend, id), protocol::UpsertStatus::Duplicate);
        assert!(archive.resolve_id(id).unwrap().is_none());
    }

    #[test]
    fn a_game_added_by_hand_is_stored_once_and_restores_a_deleted_one() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let pgn = "[Site \"https://lichess.org/abcd1234\"]\n[White \"a\"]\n[Black \"b\"]\n\
                   [Result \"1-0\"]\n\n1. e4 e5 1-0";
        let games = [serde_json::json!({ "pgn": pgn }), serde_json::json!({})];
        let first = backend.add(&games).unwrap();
        assert_eq!(first[0].status, protocol::UpsertStatus::Inserted);
        assert_eq!(first[0].game_id.as_deref(), Some("lichess:abcd1234"));
        assert_eq!(first[1].status, protocol::UpsertStatus::Failed);
        let again = backend.add(&games[..1]).unwrap();
        assert_eq!(again[0].status, protocol::UpsertStatus::Duplicate);

        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        let id = openply_core::GameId("lichess:abcd1234".into());
        archive.delete_games(std::slice::from_ref(&id)).unwrap();
        backend.add(&games[..1]).unwrap();
        assert!(archive.get_game(&id).unwrap().is_some());
    }

    #[test]
    fn status_reads_the_archive_and_the_apps_queue_marker() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        push_one_game(&backend, "chesscom:1234");
        let ids = ["chesscom:1234".to_string(), "chesscom:404".to_string()];

        let states = backend.status(&ids).unwrap();
        assert_eq!(states[0].state, GameState::Archived);
        assert_eq!(states[1].state, GameState::NotArchived);

        let write_marker = |updated_at: i64| {
            let marker = QueueMarker {
                updated_at,
                active: vec!["chesscom:1234".to_string()],
                queued: Vec::new(),
            };
            backend
                .with_archive(|archive| {
                    archive.set_setting(SETTING_ANALYSIS_QUEUE, &marker.to_setting())
                })
                .unwrap();
        };
        write_marker(now_ms());
        let states = backend.status(&ids).unwrap();
        assert_eq!(states[0].state, GameState::Queued);
        assert_eq!(states[0].active, Some(true));

        // A marker the app stopped refreshing (it exited mid-queue) is not believed.
        write_marker(now_ms() - crate::queue_marker::MARKER_MAX_AGE_MS - 1_000);
        assert_eq!(backend.status(&ids).unwrap()[0].state, GameState::Archived);

        // A review this host queued itself counts until its task ends.
        let pending = PendingReview::start(Arc::clone(&backend.reviews), "chesscom:1234".into());
        assert_eq!(backend.status(&ids).unwrap()[0].state, GameState::Queued);
        drop(pending);
        assert_eq!(backend.status(&ids).unwrap()[0].state, GameState::Archived);
    }

    #[test]
    fn insights_run_the_real_engine_over_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let empty = backend.insights(10).unwrap();
        assert_eq!(empty.counts.games, 0);
        assert!(empty.insights.is_empty());
        assert!(empty.record.is_none());

        push_one_game(&backend, "chesscom:1234");
        let summary = backend.insights(10).unwrap();
        assert_eq!(summary.counts.games, 1, "a new game invalidates the cache");
        assert_eq!(summary.counts.analysed, 0);
        // One unanalysed game cannot establish anything.
        assert!(summary.insights.is_empty());
    }

    /// A host with no config and no usable archive still describes itself: `hello` stays
    /// answerable and the problems are structured records, never a crash.
    #[test]
    fn describes_an_empty_host_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), Path::new("C:/none/engines.json")).unwrap();
        let description = backend.describe();
        assert!(description.profiles.is_empty());
        assert_eq!(description.max_depth, 0);
        assert_eq!(description.threads, 0);
        assert!(
            !description.config_errors.is_empty(),
            "a missing engines.json must be reported"
        );
        assert!(
            description
                .config_errors
                .iter()
                .all(|error| error.code == "config_error")
        );
    }

    #[test]
    fn converts_san_to_uci_for_a_live_ply() {
        let start = parse_position(openply_core::START_FEN).unwrap();
        assert_eq!(uci_from_san(&start, "e4").unwrap(), "e2e4");
        assert_eq!(uci_from_san(&start, "Nf3").unwrap(), "g1f3");
        assert!(
            uci_from_san(&start, "O-O").is_err(),
            "castling is illegal here"
        );
        assert!(uci_from_san(&start, "Qxe8").is_err());
        assert!(uci_from_san(&start, "not-a-move").is_err());
    }

    #[test]
    fn reads_a_fen_with_black_to_move() {
        let position =
            parse_position("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
        assert_eq!(uci_from_san(&position, "e5").unwrap(), "e7e5");
        assert!(parse_position("not a fen").is_err());
    }

    /// Answers every search at once with one line at the requested depth, recording the FENs.
    struct InstantEngine {
        searched: Vec<String>,
    }

    impl GameEngine for InstantEngine {
        fn new_game<'a>(
            &'a mut self,
        ) -> openply_engine::analyze::SearchFuture<'a, Result<(), EngineError>> {
            Box::pin(async { Ok(()) })
        }

        fn analyse_one<'a>(
            &'a mut self,
            fen: &'a str,
            limit: SearchLimit,
            _multipv: u16,
            _cancel: &'a mut watch::Receiver<bool>,
        ) -> openply_engine::analyze::SearchFuture<'a, Result<PositionEval, EngineError>> {
            self.searched.push(fen.to_string());
            let depth = match limit {
                SearchLimit::Depth(depth) => depth,
                _ => 1,
            };
            Box::pin(async move {
                Ok(PositionEval {
                    fen: fen.to_string(),
                    depth,
                    lines: vec![openply_core::Line {
                        uci: "e7e5".to_string(),
                        score: openply_core::Score::Cp(20),
                        pv: vec!["e7e5".to_string()],
                        depth,
                        nodes: None,
                    }],
                    source: None,
                    search_ms: None,
                })
            })
        }
    }

    fn sealed_live(enabled: bool) -> SealedLive {
        SealedLive {
            store: Mutex::new(SealedStore::new(enabled, MAX_LIVE_GAMES, LIVE_MAX_AGE)),
            positions: Mutex::new(HashMap::new()),
            work: tokio::sync::Notify::new(),
        }
    }

    fn archive_with_sealed_live(value: Option<bool>) -> Mutex<Option<Archive>> {
        let archive = Archive::open_in_memory().unwrap();
        if let Some(value) = value {
            archive
                .set_setting(SETTING_SEALED_LIVE, &serde_json::json!(value))
                .unwrap();
        }
        Mutex::new(Some(archive))
    }

    #[test]
    fn live_positions_are_analysed_into_the_seed_of_the_review() {
        let live = sealed_live(true);
        let pass = default_passes().pop().unwrap();
        {
            let mut store = live.store.lock().unwrap();
            assert!(
                store
                    .begin("live-1", openply_core::START_FEN)
                    .unwrap()
                    .accepted
            );
            assert!(store.ply("live-1", 1, "e2e4", None).unwrap().accepted);
            assert!(store.has_pending_jobs());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut engine = InstantEngine {
            searched: Vec::new(),
        };
        let mut taken = 0;
        while runtime
            .block_on(live.analyse_next(&mut engine, &pass))
            .unwrap()
        {
            taken += 1;
        }
        assert!(taken >= 1, "the queued position was analysed");
        assert!(!live.store.lock().unwrap().has_pending_jobs());

        let seed = live
            .store
            .lock()
            .unwrap()
            .end("live-1", &GameId("chesscom:1".to_string()))
            .unwrap();
        assert_eq!(seed.len(), taken);
        let SearchLimit::Depth(depth) = pass.limit else {
            panic!("the deepest default pass is a depth pass");
        };
        assert!(seed.iter().all(|eval| eval.depth == depth), "{seed:?}");
        assert!(
            seed.iter()
                .any(|eval| eval.fen.starts_with("rnbqkbnr/pppppppp/8/8/4P3/")),
            "the position after 1. e4 is in the seed: {seed:?}"
        );
    }

    #[test]
    fn nothing_is_analysed_while_the_feature_is_off() {
        let live = sealed_live(false);
        assert!(!live.store.lock().unwrap().has_pending_jobs());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut engine = InstantEngine {
            searched: Vec::new(),
        };
        let pass = default_passes().pop().unwrap();
        assert!(
            !runtime
                .block_on(live.analyse_next(&mut engine, &pass))
                .unwrap()
        );
        assert!(engine.searched.is_empty());
    }

    #[test]
    fn refresh_follows_the_setting_and_drops_live_games_when_switched_off() {
        let live = sealed_live(false);
        let archive = archive_with_sealed_live(Some(true));
        assert!(live.refresh(&archive));
        live.store
            .lock()
            .unwrap()
            .begin("live-1", openply_core::START_FEN)
            .unwrap();
        live.positions.lock().unwrap().insert(
            "live-1".to_string(),
            parse_position(openply_core::START_FEN).unwrap(),
        );

        archive
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .set_setting(SETTING_SEALED_LIVE, &serde_json::json!(false))
            .unwrap();
        assert!(!live.refresh(&archive));
        assert!(!live.store.lock().unwrap().is_tracking());
        assert!(live.positions.lock().unwrap().is_empty());

        // Switching it back on does not resurrect the dropped game.
        archive
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .set_setting(SETTING_SEALED_LIVE, &serde_json::json!(true))
            .unwrap();
        assert!(live.refresh(&archive));
        assert!(
            live.store
                .lock()
                .unwrap()
                .end("live-1", &GameId("chesscom:1".to_string()))
                .is_err()
        );
    }

    #[test]
    fn refresh_without_the_setting_or_the_archive_keeps_the_feature_off() {
        let live = sealed_live(true);
        assert!(!live.refresh(&archive_with_sealed_live(None)));
        assert!(!live.store.lock().unwrap().is_enabled());
        assert!(!sealed_live(true).refresh(&Mutex::new(None)));
    }

    fn store_analysis(archive: &Archive, id: &str) {
        let game = archive.get_game(&GameId(id.into())).unwrap().unwrap();
        let positions = openply_engine::analyze::game_positions(&game)
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(index, fen)| {
                let uci = game
                    .moves
                    .get(index)
                    .map_or_else(|| "e7e5".to_string(), |record| record.uci.clone());
                PositionEval {
                    fen,
                    depth: 12,
                    source: None,
                    search_ms: None,
                    lines: vec![openply_core::Line {
                        uci: uci.clone(),
                        score: openply_core::Score::Cp(20),
                        pv: vec![uci],
                        depth: 12,
                        nodes: None,
                    }],
                }
            })
            .collect();
        let evals = GameEvals {
            game_id: game.id.clone(),
            profile: EngineProfile {
                id: "fixture".into(),
                version: "1".into(),
                weights_hash: "none".into(),
                backend: ProfileBackend::Desktop,
                threads: 1,
                hash_mb: 16,
                skill_limit: None,
                ep_curve_version: "1".into(),
                protocol_version: 1,
            },
            positions,
        };
        let context = GradingContext {
            white_rating: None,
            black_rating: None,
            rules_version: RULES_VERSION.to_string(),
        };
        let analysis =
            grade_game(&game, &evals, &context, &GradeOptions::default(), now_ms()).unwrap();
        archive.put_analysis(&analysis).unwrap();
    }

    #[test]
    fn a_screenshot_game_sends_no_positions_to_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let id = "chesscom:1234";
        push_one_game(&backend, id);
        let path = dir.path().join("openply.sqlite");
        let archive = Archive::open(&path).unwrap();
        store_analysis(&archive, id);
        let ordinary = backend.analysis(id).unwrap();
        assert!(ordinary.present && !ordinary.evals.is_empty());

        // A marked copy of the same game arrives.
        let mut marked = archive.get_game(&GameId(id.into())).unwrap().unwrap();
        marked.pgn = openply_core::archive::mark_pgn_local_only(&marked.pgn);
        archive.upsert_game(&marked).unwrap();
        let reply = backend.analysis(id).unwrap();
        assert!(!reply.present && reply.evals.is_empty());
    }

    #[test]
    fn an_unreadable_provenance_record_sends_no_positions_to_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        let id = "chesscom:1234";
        push_one_game(&backend, id);
        let path = dir.path().join("openply.sqlite");
        store_analysis(&Archive::open(&path).unwrap(), id);
        assert!(backend.analysis(id).unwrap().present);

        // The game itself carries no mark, so the answer depends on the record.
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("DROP TABLE local_only_identities;")
            .unwrap();
        assert!(backend.analysis(id).is_err());
    }

    #[test]
    fn an_older_archive_is_copied_before_the_host_upgrades_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        drop(Archive::open(&path).unwrap());
        // An archive last opened by 0.2.0. After an update the browser can start the host before
        // the user starts the app.
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 16)
            .unwrap();
        drop(LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap());
        let copies: Vec<PathBuf> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.to_string_lossy()
                    .contains("openply-before-upgrade-v16-")
            })
            .collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        let info = openply_core::backup::inspect_backup(&copies[0]).unwrap();
        assert_eq!(info.schema_version, 16);
    }

    #[test]
    fn the_host_leaves_an_archive_it_cannot_copy_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        drop(Archive::open(&path).unwrap());
        // An archive last opened by 0.2.0 with one damaged page that only a whole copy reads.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE damaged (x); INSERT INTO damaged VALUES (zeroblob(100000));
             PRAGMA user_version = 16;",
        )
        .unwrap();
        let (page, size): (u32, u32) = conn
            .query_row(
                "SELECT rootpage, page_size FROM sqlite_master, pragma_page_size
                 WHERE name = 'damaged'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        drop(conn);
        let mut bytes = std::fs::read(&path).unwrap();
        let (page, size) = (page as usize, size as usize);
        bytes[(page - 1) * size..page * size].fill(0xff);
        std::fs::write(&path, &bytes).unwrap();

        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        assert!(std::fs::read(&path).unwrap() == bytes, "nothing is written");
        let hello = backend.describe();
        assert!(!hello.archive_available);
        assert!(
            hello
                .config_errors
                .iter()
                .any(|error| error.message.contains("start OpenPly")),
            "{:?}",
            hello.config_errors
        );
        assert!(backend.has(&["chesscom:1234".to_string()]).is_err());
    }

    #[test]
    fn a_refused_archive_serves_no_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        drop(Archive::open(&path).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(
                None,
                "user_version",
                openply_core::archive::SCHEMA_VERSION + 1,
            )
            .unwrap();
        let backend = LiveBackend::open(dir.path(), &dir.path().join("engines.json")).unwrap();
        assert!(backend.analysis("chesscom:1234").is_err());
        assert!(backend.has(&["chesscom:1234".to_string()]).is_err());
    }

    #[test]
    fn live_end_resolves_merged_alternate_ids() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("fake-uci.exe");
        std::fs::write(&exe, b"").unwrap();
        let config_path = dir.path().join("engines.json");
        std::fs::write(&config_path, fixture(&exe)).unwrap();

        let backend = LiveBackend::open(dir.path(), &config_path).unwrap();
        {
            let archive_guard = backend.archive.lock().unwrap();
            let archive = archive_guard.as_ref().unwrap();
            archive
                .set_setting(SETTING_SEALED_LIVE, &serde_json::json!(true))
                .unwrap();
            let mut game = openply_import::pgn::parse_finished_game(
                "[Event \"Live\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n[Link \"https://www.chess.com/game/live/987654\"]\n\n1. e4 e5 1-0",
                1_000,
            )
            .unwrap();
            game.alternate_ids
                .push("pgn:mergedalt00000000000000".into());
            archive.upsert_game(&game).unwrap();
        }

        backend
            .live_begin("live-merged", openply_core::START_FEN)
            .unwrap();
        // Ending with the merged alternate id must resolve to the primary game, like `has` and
        // `analysis` do.
        backend
            .live_end("live-merged", "pgn:mergedalt00000000000000", "1-0")
            .unwrap();
        assert!(
            !backend
                .live
                .positions
                .lock()
                .unwrap()
                .contains_key("live-merged")
        );
    }

    #[test]
    fn refresh_clears_positions_under_the_same_store_lock_as_disable() {
        let live = Arc::new(sealed_live(true));
        let archive = Arc::new(archive_with_sealed_live(Some(false)));
        live.store
            .lock()
            .unwrap()
            .begin("old-game", openply_core::START_FEN)
            .unwrap();
        live.positions.lock().unwrap().insert(
            "old-game".to_string(),
            parse_position(openply_core::START_FEN).unwrap(),
        );

        // Hold `positions` while `refresh` runs on a background thread. Because `refresh` holds
        // `store` until `positions` is cleared, `store` must remain locked until `positions` is
        // released — preventing a concurrent `live_begin` from inserting a board before `clear`.
        let pos_guard = live.positions.lock().unwrap();
        let live_bg = Arc::clone(&live);
        let archive_bg = Arc::clone(&archive);
        let handle = std::thread::spawn(move || live_bg.refresh(&archive_bg));

        // Wait until `refresh` has acquired `store` and is waiting on `positions`.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while live.store.try_lock().is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "refresh did not hold store lock while clearing positions"
            );
            std::thread::yield_now();
        }
        drop(pos_guard);
        assert!(!handle.join().unwrap());
        assert!(!live.store.lock().unwrap().is_tracking());
        assert!(live.positions.lock().unwrap().is_empty());
    }
}
