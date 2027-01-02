//! Review settings as the UI's `ReviewSettings` expects them (snake_case, one key per field in the
//! archive's flat `settings` table).
//!
//! The wire shape mirrors `apps/openply/ui/src/data/types.ts` exactly, field for field, and the
//! defaults mirror `DEFAULT_SETTINGS` there. Three extra, optional fields carry the pieces the
//! desktop shell owns: the engine path override, the pass depths, and the sealed-live opt-in
//! (`link.sealed_live`, off by default - see [`crate::sealed_live`]).

use std::collections::BTreeMap;

pub use openply_analysis::grade::MAX_BOUNDARY_MARGIN_PCT;
use openply_analysis::grade::boundary_margin_ep;
use openply_coach::{CoachAddressing, CoachDetail, CoachLanguage, CoachPersona, CoachVoice};
use openply_core::archive::Archive;
pub use openply_core::setting_keys::{
    KEY_ACCURACY_METHOD, KEY_ANALYSIS_LIMIT_MODE, KEY_BOUNDARY_MARGIN, KEY_COACH_ADDRESSING,
    KEY_COACH_DETAIL, KEY_COACH_PERSONA, KEY_ENGINE_DEPTHS, KEY_ENGINE_PATH, KEY_ENGINE_THREADS,
    KEY_ENGINE_TIME_LIMITS, KEY_TURNING_POINT_LAYER,
};
use openply_core::{AccuracyMethod, MoveClass};
use openply_engine::analyze::Pass;
use openply_engine::ladder::ladder_for;
pub use openply_engine::ladder::{
    AnalysisDepth, AnalysisLimitMode, EngineDepths, EngineTimeLimits,
};
use openply_puzzles::model::MissDelay;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const KEY_ANALYSIS_DEPTH: &str = "analysis_depth";
/// Opt-in: keep deepening the game currently open in Review while the engine is otherwise idle.
pub const KEY_INFINITE_REVIEW: &str = "analysis.infinite_review";
pub const KEY_QUEUE_ON_PAUSE: &str = "queue.on_pause";
pub const KEY_QUEUE_PRIORITISE_PAUSED: &str = "queue.prioritise_paused";
pub const KEY_QUEUE_ON_OPEN: &str = "queue.on_open";
pub const KEY_QUEUE_ON_START: &str = "queue.on_start";
/// When missed puzzles come back (see [`MissDelay`]).
pub const KEY_MISSED_PUZZLE_DELAY: &str = "puzzles.missed_delay";
pub const KEY_ARROWS: &str = "arrows";
pub const KEY_ARROW_STYLE: &str = "arrow_style";
pub const KEY_BOARD_THEME: &str = "board_theme";
pub const KEY_PIECE_SET: &str = "piece_set";
pub const KEY_MOVE_SOUNDS: &str = "move_sounds";
pub const KEY_SOUND_VOLUME: &str = "sound_volume";
pub const KEY_SHOW_CLASS_ON_BOARD: &str = "show_class_on_board";
pub const KEY_HIGHLIGHT_KEY_MOVES_FOR: &str = "highlight_key_moves_for";
pub const KEY_PAUSE_ON_MOVE_TYPES: &str = "pause_on_move_types";
pub const KEY_SHOW_TIME_PER_MOVE: &str = "show_time_per_move";
pub const KEY_REVIEW_LAYOUT: &str = "review_layout";
pub const KEY_ANALYSIS_LAYOUT: &str = "analysis_layout";
pub const KEY_EVAL_BAR_LOCATION: &str = "eval_bar_location";
pub const KEY_COACH_AVATAR: &str = "coach_avatar";
pub const KEY_GAME_OWNER_SCOPE: &str = "game_owner_scope";
pub const KEY_VOICE: &str = "voice";
pub const KEY_VOICE_SKIP_BETTER: &str = "voice.skip_better";
/// Read-aloud voice, speed and pitch. Absent = the best voice the system offers, at normal pace.
pub const KEY_VOICE_OPTIONS: &str = "voice.options";
pub const KEY_THEME: &str = "theme";
/// Optional class layer (spec 3.2), off by default: marks practical tries (see the UI's logic/risky.ts).
pub const KEY_RISKY_LAYER: &str = "risky_layer";
pub const KEY_CLASS_LABELS: &str = "class_labels";
pub const KEY_ENGINE_COMPARE_PATH: &str = "engine.compare_path";
pub const KEY_ENGINE_SYZYGY_PATH: &str = "engine.syzygy_path";
pub const KEY_ENGINE_UCI_OPTIONS: &str = "engine.uci_options";
pub const KEY_SEALED_LIVE: &str = "link.sealed_live";
/// Opt-in use of Lichess's cloud evaluations to seed local analysis (off by default).
pub const KEY_CLOUD_EVALS: &str = "cloud.lichess_evals";
/// Opt-in use of chessdb.cn's cloud evaluations after Lichess (off by default).
pub const KEY_CDB_EVALS: &str = "cloud.cdb_evals";
/// Opt-in keeping of Lichess's own server analysis when importing Lichess games (off by default).
pub const KEY_CLOUD_IMPORT_EVALS: &str = "cloud.lichess_import_evals";
/// Opt-in fetching of English opening descriptions from Wikibooks ("Chess Opening Theory", off by default).
pub const KEY_OPENING_WIKIBOOKS: &str = "cloud.opening_wikibooks";
/// Optional OAuth token for the Lichess-games opening explorer. Masters needs no token.
pub const KEY_LICHESS_EXPLORER_TOKEN: &str = "lichess.explorer_token";
/// Optional Lichess personal access token for account sync. Stored only in the system keychain.
pub const KEY_LICHESS_SYNC_TOKEN: &str = "lichess.sync_token";
/// Release channel (`stable` or `prerelease`). Default `stable`.
pub const KEY_UPDATE_CHANNEL: &str = "updater.channel";
/// In-app updater mode (`releases` or `branch`). Default `releases`.
pub const KEY_UPDATE_MODE: &str = "updater.mode";
/// Git branch tracked in `branch` update mode. Default `"main"`.
pub const KEY_UPDATE_BRANCH: &str = "updater.branch";
/// Opt-in automatic update check when OpenPly starts (off by default).
pub const KEY_UPDATE_CHECK_ON_STARTUP: &str = "updater.check_on_startup";
/// Let Branch mode build branches GitHub does not mark protected (off by default; `main` is
/// always allowed). Building runs the branch's own npm and cargo build scripts on this computer.
pub const KEY_UPDATE_ALLOW_UNPROTECTED: &str = "updater.allow_unprotected_branches";
/// Optional custom directory for the updater's managed checkout and build cache.
pub const KEY_UPDATE_BUILD_DIR: &str = "updater.build_dir";
/// Optional GitHub token for private Releases or authenticated GitHub API metadata.
pub const KEY_UPDATE_GITHUB_TOKEN: &str = "updater.github_token";
/// Optional conversational coach (`off`, `ollama` or `openai`). Off by default.
pub const KEY_COACH_AI_PROVIDER: &str = "coach_ai.provider";
/// Base URL of the local Ollama server. Default [`DEFAULT_OLLAMA_URL`].
pub const KEY_COACH_AI_OLLAMA_URL: &str = "coach_ai.ollama_url";
/// Ollama model name. Default [`DEFAULT_OLLAMA_MODEL`].
pub const KEY_COACH_AI_OLLAMA_MODEL: &str = "coach_ai.ollama_model";
/// Base URL of a user-supplied OpenAI-compatible endpoint (for example `https://host/v1`).
pub const KEY_COACH_AI_BASE_URL: &str = "coach_ai.base_url";
/// Model name for the OpenAI-compatible endpoint.
pub const KEY_COACH_AI_MODEL: &str = "coach_ai.model";
/// API key for the OpenAI-compatible endpoint. Never logged and never sent to the webview.
pub const KEY_COACH_AI_API_KEY: &str = "coach_ai.api_key";
pub const DEFAULT_OLLAMA_URL: &str = "http://localhost:11434";
/// Models pinned for the local server's model pickers (each Ask Coach box offers only these).
pub const KEY_COACH_AI_OLLAMA_PINNED: &str = "coach_ai.ollama_pinned";
/// Models pinned for the OpenAI-compatible endpoint's model pickers.
pub const KEY_COACH_AI_PINNED: &str = "coach_ai.pinned";
/// Whether the configured model may word the built-in coach notes in Review.
pub const KEY_COACH_AI_REWRITE_NOTES: &str = "coach_ai.rewrite_notes";
/// Whether Ask Coach stays apart from the built-in coach while a model is configured.
pub const KEY_COACH_AI_SEPARATE: &str = "coach_ai.separate";
/// How long the model may think before it answers.
pub const KEY_COACH_AI_REASONING: &str = "coach_ai.reasoning";
/// Whether the Analysis board offers to translate Wikibooks excerpts with the coach's model.
pub const KEY_COACH_AI_TRANSLATE_OPENINGS: &str = "coach_ai.translate_openings";
/// The model that translates; unset means the coach's own.
pub const KEY_COACH_AI_TRANSLATE_MODEL: &str = "coach_ai.translate_model";
/// The language to translate into, as typed; unset means the interface language.
pub const KEY_COACH_AI_TRANSLATE_LANGUAGE: &str = "coach_ai.translate_language";
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen4:35b-a3b";

/// What happens to the games being analysed when the user pauses the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueOnPause {
    /// They stop after the position being searched and go on from there later.
    #[default]
    Stop,
    /// They finish first; no other game starts.
    Finish,
}

/// What Prioritise does while the queue is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueuePrioritisePaused {
    /// Analyse that game now; the others stay paused.
    #[default]
    Run,
    /// Resume the queue with that game first.
    Resume,
    /// Move it to the front, where it waits for the queue to be resumed.
    Wait,
}

/// What opening a game that still has to be analysed does to its place in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueOnOpen {
    /// It is next, once the queue runs.
    #[default]
    Front,
    /// The same as pressing Prioritise.
    Prioritise,
    /// It keeps its turn.
    Keep,
}

/// The queue's state after OpenPly starts with games left over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueOnStart {
    /// Paused only if it was paused when OpenPly closed.
    #[default]
    Keep,
    Resume,
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrowMode {
    Both,
    Coach,
    Best,
    Off,
}

/// Where Game Review and the Analysis board put the move list on a wide window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnLayout {
    /// In a column of its own, right of the other panels, when both fit.
    #[default]
    Wide,
    /// Always in the same column as the other panels.
    Classic,
}

/// How arrows and marked squares are drawn on every board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrowStyle {
    #[default]
    OpenPly,
    Lichess,
}

/// The square colours of every board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardTheme {
    #[default]
    Green,
    Brown,
    Blue,
    Grey,
    Purple,
}

/// The pieces on every board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PieceSet {
    #[default]
    Cburnett,
    Merida,
    Chessnut,
    Celtic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMoveFor {
    Both,
    Me,
    Opponent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseType {
    Brilliant,
    Great,
    Mistake,
    Miss,
    Blunder,
    Tricky,
    Inaccuracy,
    BookEnd,
}

fn default_pause_types() -> Vec<PauseType> {
    use PauseType::*;
    vec![Brilliant, Great, Mistake, Miss, Blunder]
}

/// Where marking White or Black as yourself in a game is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameOwnerScope {
    /// Save per game in the archive (updates Review, Library win/loss, and Insights).
    #[default]
    Archive,
    /// Apply only to the current Review session without modifying the archive.
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvalBarLocation {
    Auto,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    Dark,
    Light,
}

/// Where the optional conversational coach sends its grounded prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CoachAiProvider {
    /// No language model is ever contacted (the default).
    #[default]
    Off,
    /// A local Ollama server.
    Ollama,
    /// A user-supplied OpenAI-compatible endpoint.
    Openai,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    #[default]
    Releases,
    Branch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Prerelease,
}

/// How the coach is read aloud. The voice itself is one the platform's speech synthesis offers, so
/// it is stored by name and matched again on load; an unknown name falls back to the automatic pick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceOptions {
    /// `SpeechSynthesisVoice.name`. `None` = pick the most natural voice for the language.
    #[serde(default)]
    pub name: Option<String>,
    /// Speaking rate, 1.0 = normal.
    #[serde(default = "one")]
    pub rate: f32,
    /// Pitch, 1.0 = the voice's own.
    #[serde(default = "one")]
    pub pitch: f32,
    /// A downloaded neural voice model (catalogue id in `ui/src/tts/catalog.json`). `None` = the
    /// system voice.
    #[serde(default)]
    pub model: Option<String>,
    /// The voice within that model; `None` = the model's default.
    #[serde(default)]
    pub neural_voice: Option<String>,
    /// Run neural voices on the GPU where the webview offers WebGPU; `None` = yes.
    #[serde(default)]
    pub gpu: Option<bool>,
    /// The voice for languages other than English, by code (`de`); the fields above are English's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_language: BTreeMap<String, LanguageVoice>,
}

/// A voice chosen for one language: a system voice by name, or a downloaded model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LanguageVoice {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

fn default_sound_volume() -> u8 {
    50
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub analysis_depth: AnalysisDepth,
    pub arrows: ArrowMode,
    /// See [`ArrowStyle`].
    #[serde(default)]
    pub arrow_style: ArrowStyle,
    /// See [`BoardTheme`].
    #[serde(default)]
    pub board_theme: BoardTheme,
    /// See [`PieceSet`].
    #[serde(default)]
    pub piece_set: PieceSet,
    /// A short sound for each move on a board.
    #[serde(default)]
    pub move_sounds: bool,
    /// Volume of the move and puzzle sounds, 0 to 100.
    #[serde(default = "default_sound_volume")]
    pub sound_volume: u8,
    pub show_class_on_board: bool,
    pub highlight_key_moves_for: KeyMoveFor,
    #[serde(default = "default_pause_types")]
    pub pause_on_move_types: Vec<PauseType>,
    pub show_time_per_move: bool,
    /// See [`ColumnLayout`].
    #[serde(default)]
    pub review_layout: ColumnLayout,
    /// See [`ColumnLayout`].
    #[serde(default)]
    pub analysis_layout: ColumnLayout,
    pub eval_bar_location: EvalBarLocation,
    pub coach_avatar: bool,
    /// How the coach refers to the two players ("you", "colors", "names").
    #[serde(default)]
    pub coach_addressing: CoachAddressing,
    /// Who the coach is (`coach.persona`).
    #[serde(default)]
    pub coach_persona: CoachPersona,
    /// How much the coach says (`coach.detail`).
    #[serde(default)]
    pub coach_detail: CoachDetail,
    /// Whether marking White/Black as yourself saves to the archive or only lasts for the session.
    #[serde(default)]
    pub game_owner_scope: GameOwnerScope,
    pub voice: bool,
    #[serde(default)]
    pub voice_skip_better: bool,
    /// Read-aloud voice, speed and pitch. `None` = automatic voice at normal speed and pitch.
    #[serde(default)]
    pub voice_options: Option<VoiceOptions>,
    pub theme: ThemeName,
    pub accuracy_method: AccuracyMethod,
    pub turning_point_layer: bool,
    /// Optional Tricky layer (original wire name); `None` from older clients means off.
    #[serde(default)]
    pub risky_layer: Option<bool>,
    /// User labels per canonical class id; a missing entry means chess.com's default name.
    pub class_labels: BTreeMap<MoveClass, String>,
    /// See [`QueueOnPause`].
    #[serde(default)]
    pub queue_on_pause: QueueOnPause,
    /// See [`QueuePrioritisePaused`].
    #[serde(default)]
    pub queue_prioritise_paused: QueuePrioritisePaused,
    /// See [`QueueOnOpen`].
    #[serde(default)]
    pub queue_on_open: QueueOnOpen,
    /// See [`QueueOnStart`].
    #[serde(default)]
    pub queue_on_start: QueueOnStart,
    /// When missed puzzles come back. `None` in an incoming payload means "unchanged".
    #[serde(default)]
    pub missed_puzzle_delay: Option<MissDelay>,
    /// Explicit engine binary. `None` = use discovery.
    #[serde(default)]
    pub engine_path: Option<String>,
    /// Optional second UCI engine used by Analysis board comparison.
    #[serde(default)]
    pub engine_compare_path: Option<String>,
    #[serde(default)]
    pub engine_depths: Option<EngineDepths>,
    /// Whether game analysis limits positions by fixed depth (default) or time per position.
    #[serde(default)]
    pub analysis_limit_mode: Option<AnalysisLimitMode>,
    /// Per-rung time limits (ms) and minimum depth when `analysis_limit_mode` is `Time`.
    #[serde(default)]
    pub engine_time_limits: Option<EngineTimeLimits>,
    /// Opt-in: keep deepening the game open in Review while the engine is otherwise idle.
    #[serde(default)]
    pub infinite_review: Option<bool>,
    /// Search threads for the engine process. `None` = the conservative default (see
    /// [`crate::engine::resolve_threads`]); a stored value is clamped to the machine on use.
    #[serde(default)]
    pub engine_threads: Option<u16>,
    /// Optional local folder holding Syzygy tablebases (`.rtbw` / `.rtbz`). Passed via
    /// `SyzygyPath` only to engines that support it when the folder is ready.
    #[serde(default)]
    pub engine_syzygy_path: Option<String>,
    /// Optional extra UCI options (strict allow-list of canonical names -> normalized values).
    #[serde(default)]
    pub engine_uci_options: BTreeMap<String, String>,
    /// Sealed during-game analysis (`link.sealed_live`). `None` in an incoming payload means
    /// "leave the stored value alone".
    #[serde(default)]
    pub sealed_live: Option<bool>,
    /// Look positions up in Lichess's cloud database before the local engine searches them
    /// (`cloud.lichess_evals`). Off by default. All it sends is the FEN of each position it asks
    /// about.
    #[serde(default)]
    pub cloud_evals: Option<bool>,
    /// Look positions up in chessdb.cn after a Lichess miss (`cloud.cdb_evals`). Off by default. Like
    /// [`Settings::cloud_evals`], it sends only the FEN.
    #[serde(default)]
    pub cloud_cdb_evals: Option<bool>,
    /// Keep Lichess's own server analysis (`[%eval …]`) for imported Lichess games as an analysis
    /// seed (`cloud.lichess_import_evals`). Off by default.
    #[serde(default)]
    pub cloud_import_evals: Option<bool>,
    /// Fetch English opening descriptions from Wikibooks ("Chess Opening Theory") on the Analysis
    /// board (`cloud.opening_wikibooks`). Off by default; `None` in an incoming payload means
    /// unchanged.
    #[serde(default)]
    pub opening_wikibooks: Option<bool>,
    /// OAuth token used only for the Lichess-games opening explorer. `None` in an incoming payload
    /// means "leave the stored token alone"; an empty string clears it.
    #[serde(default)]
    pub lichess_explorer_token: Option<String>,
    /// Optional Lichess personal access token for syncing games from `https://lichess.org`.
    /// Stored only in the system keychain (never in `openply.sqlite`). `None` in an incoming
    /// payload means "leave the stored token alone"; an empty string removes it.
    #[serde(default)]
    pub lichess_sync_token: Option<String>,
    /// Boundary re-check margin in percent expected points (`grading.boundary_margin_pct`): a
    /// loss-band grade this close to a cutoff is re-searched deeper with a cleared hash. `None` =
    /// the default (1.5); 0 turns the re-check off.
    #[serde(default)]
    pub boundary_margin_pct: Option<f64>,
    /// In-app updater mode (`releases` or `branch`). Default `releases`.
    #[serde(default)]
    pub update_mode: Option<UpdateMode>,
    /// Release candidates are opt-in. Older clients omit the channel on save.
    #[serde(default)]
    pub update_channel: Option<UpdateChannel>,
    /// Branch tracked in `branch` update mode. Default `"main"`.
    #[serde(default)]
    pub update_branch: Option<String>,
    /// Check for updates automatically when OpenPly starts (off by default).
    #[serde(default)]
    pub update_check_on_startup: Option<bool>,
    /// Let Branch mode build a branch other than `main` that GitHub does not mark protected (off by
    /// default). `None` in an incoming payload means "unchanged".
    #[serde(default)]
    pub update_allow_unprotected: Option<bool>,
    /// Optional custom directory for the updater's managed git checkout and build cache.
    #[serde(default)]
    pub update_build_dir: Option<String>,
    /// Optional GitHub token for private Releases or authenticated GitHub API metadata.
    /// `None` in an incoming payload means "leave the stored token alone"; an empty string clears it.
    #[serde(default)]
    pub update_github_token: Option<String>,
    /// Optional conversational coach. `None` in an incoming payload means "unchanged"; the stored
    /// default is `off`.
    #[serde(default)]
    pub coach_ai_provider: Option<CoachAiProvider>,
    #[serde(default)]
    pub coach_ai_ollama_url: Option<String>,
    #[serde(default)]
    pub coach_ai_ollama_model: Option<String>,
    #[serde(default)]
    pub coach_ai_base_url: Option<String>,
    #[serde(default)]
    pub coach_ai_model: Option<String>,
    /// Models the local server's pickers offer besides the default. `None` = unchanged.
    #[serde(default)]
    pub coach_ai_ollama_pinned: Option<Vec<String>>,
    /// Models the OpenAI-compatible endpoint's pickers offer besides the default. `None` = unchanged.
    #[serde(default)]
    pub coach_ai_pinned: Option<Vec<String>>,
    /// Let the model word the built-in notes in Review. `None` = unchanged; off by default.
    #[serde(default)]
    pub coach_ai_rewrite_notes: Option<bool>,
    /// Keep the model's chat apart from the built-in coach. `None` = unchanged; off by default,
    /// so both are one conversation.
    #[serde(default)]
    pub coach_ai_separate: Option<bool>,
    /// Reasoning level for Ask Coach questions. By default nothing is sent and the model decides.
    #[serde(default)]
    pub coach_ai_reasoning: Option<crate::coach_ai::CoachReasoning>,
    /// Offer to translate Wikibooks opening excerpts with the coach's provider. Off by default.
    #[serde(default)]
    pub coach_ai_translate_openings: Option<bool>,
    /// Model for those translations: the default or a pinned one of the active provider. An empty
    /// string in an incoming payload goes back to the coach's own model.
    #[serde(default)]
    pub coach_ai_translate_model: Option<String>,
    /// Language for those translations, as typed. An empty string in an incoming payload goes back
    /// to the interface language.
    #[serde(default)]
    pub coach_ai_translate_language: Option<String>,
    /// API key for the OpenAI-compatible endpoint. `None` in an incoming payload means "leave the
    /// stored key alone"; an empty string clears it. With no stored key, the runtime falls back to
    /// `OPENPLY_COACH_AI_API_KEY`, or `OPENAI_API_KEY` for OpenAI's own servers.
    #[serde(default)]
    pub coach_ai_api_key: Option<String>,
    /// Runtime warning only. Never read from the archive or IPC.
    #[serde(skip_deserializing)]
    pub coach_ai_key_mismatch: bool,
    /// Archive secrets that could not be migrated. Never accepted from IPC.
    #[serde(skip)]
    pub(crate) archived_secrets: Vec<&'static str>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            analysis_depth: AnalysisDepth::Deep,
            arrows: ArrowMode::Both,
            arrow_style: ArrowStyle::default(),
            board_theme: BoardTheme::default(),
            piece_set: PieceSet::default(),
            move_sounds: false,
            sound_volume: default_sound_volume(),
            show_class_on_board: true,
            highlight_key_moves_for: KeyMoveFor::Both,
            pause_on_move_types: default_pause_types(),
            show_time_per_move: true,
            review_layout: ColumnLayout::default(),
            analysis_layout: ColumnLayout::default(),
            eval_bar_location: EvalBarLocation::Left,
            coach_avatar: true,
            coach_addressing: CoachAddressing::You,
            coach_persona: CoachPersona::default(),
            coach_detail: CoachDetail::default(),
            game_owner_scope: GameOwnerScope::Archive,
            voice: false,
            voice_skip_better: false,
            voice_options: None,
            theme: ThemeName::Dark,
            accuracy_method: AccuracyMethod::Lichess,
            turning_point_layer: false,
            risky_layer: Some(false),
            class_labels: BTreeMap::new(),
            queue_on_pause: QueueOnPause::default(),
            queue_prioritise_paused: QueuePrioritisePaused::default(),
            queue_on_open: QueueOnOpen::default(),
            queue_on_start: QueueOnStart::default(),
            missed_puzzle_delay: Some(MissDelay::default()),
            engine_path: None,
            engine_compare_path: None,
            engine_depths: None,
            analysis_limit_mode: Some(AnalysisLimitMode::Depth),
            engine_time_limits: None,
            infinite_review: Some(false),
            engine_threads: None,
            engine_syzygy_path: None,
            engine_uci_options: BTreeMap::new(),
            sealed_live: Some(false),
            cloud_evals: Some(false),
            cloud_cdb_evals: Some(false),
            cloud_import_evals: Some(false),
            opening_wikibooks: Some(false),
            lichess_explorer_token: None,
            lichess_sync_token: None,
            boundary_margin_pct: None,
            update_mode: Some(UpdateMode::Releases),
            update_channel: Some(UpdateChannel::Stable),
            update_branch: Some("main".to_string()),
            update_check_on_startup: Some(false),
            update_allow_unprotected: Some(false),
            update_build_dir: None,
            update_github_token: None,
            coach_ai_provider: Some(CoachAiProvider::Off),
            coach_ai_ollama_url: Some(DEFAULT_OLLAMA_URL.to_string()),
            coach_ai_ollama_model: Some(DEFAULT_OLLAMA_MODEL.to_string()),
            coach_ai_base_url: None,
            coach_ai_model: None,
            coach_ai_ollama_pinned: Some(Vec::new()),
            coach_ai_pinned: Some(Vec::new()),
            coach_ai_rewrite_notes: Some(false),
            coach_ai_separate: Some(false),
            coach_ai_reasoning: Some(crate::coach_ai::CoachReasoning::Default),
            coach_ai_translate_openings: Some(false),
            coach_ai_translate_model: None,
            coach_ai_translate_language: None,
            coach_ai_api_key: None,
            coach_ai_key_mismatch: false,
            archived_secrets: Vec::new(),
        }
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("analysis_depth", &self.analysis_depth)
            .field("arrows", &self.arrows)
            .field("arrow_style", &self.arrow_style)
            .field("board_theme", &self.board_theme)
            .field("piece_set", &self.piece_set)
            .field("move_sounds", &self.move_sounds)
            .field("sound_volume", &self.sound_volume)
            .field("show_class_on_board", &self.show_class_on_board)
            .field("highlight_key_moves_for", &self.highlight_key_moves_for)
            .field("pause_on_move_types", &self.pause_on_move_types)
            .field("show_time_per_move", &self.show_time_per_move)
            .field("review_layout", &self.review_layout)
            .field("analysis_layout", &self.analysis_layout)
            .field("eval_bar_location", &self.eval_bar_location)
            .field("coach_avatar", &self.coach_avatar)
            .field("coach_addressing", &self.coach_addressing)
            .field("coach_persona", &self.coach_persona)
            .field("coach_detail", &self.coach_detail)
            .field("game_owner_scope", &self.game_owner_scope)
            .field("voice", &self.voice)
            .field("voice_skip_better", &self.voice_skip_better)
            .field("voice_options", &self.voice_options)
            .field("theme", &self.theme)
            .field("accuracy_method", &self.accuracy_method)
            .field("turning_point_layer", &self.turning_point_layer)
            .field("risky_layer", &self.risky_layer)
            .field("class_labels", &self.class_labels)
            .field("engine_path", &self.engine_path)
            .field("engine_compare_path", &self.engine_compare_path)
            .field("engine_depths", &self.engine_depths)
            .field("analysis_limit_mode", &self.analysis_limit_mode)
            .field("engine_time_limits", &self.engine_time_limits)
            .field("infinite_review", &self.infinite_review)
            .field("engine_threads", &self.engine_threads)
            .field("engine_syzygy_path", &self.engine_syzygy_path)
            .field("engine_uci_options", &self.engine_uci_options)
            .field("queue_on_pause", &self.queue_on_pause)
            .field("queue_prioritise_paused", &self.queue_prioritise_paused)
            .field("queue_on_open", &self.queue_on_open)
            .field("queue_on_start", &self.queue_on_start)
            .field("missed_puzzle_delay", &self.missed_puzzle_delay)
            .field("sealed_live", &self.sealed_live)
            .field("cloud_evals", &self.cloud_evals)
            .field("cloud_import_evals", &self.cloud_import_evals)
            .field("opening_wikibooks", &self.opening_wikibooks)
            .field("boundary_margin_pct", &self.boundary_margin_pct)
            .field(
                "lichess_explorer_token",
                &self.lichess_explorer_token.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "lichess_sync_token",
                &self.lichess_sync_token.as_ref().map(|_| "[redacted]"),
            )
            .field("update_mode", &self.update_mode)
            .field("update_channel", &self.update_channel)
            .field("update_branch", &self.update_branch)
            .field("update_check_on_startup", &self.update_check_on_startup)
            .field("update_allow_unprotected", &self.update_allow_unprotected)
            .field("update_build_dir", &self.update_build_dir)
            .field(
                "update_github_token",
                &self.update_github_token.as_ref().map(|_| "[redacted]"),
            )
            .field("coach_ai_provider", &self.coach_ai_provider)
            .field("coach_ai_ollama_url", &self.coach_ai_ollama_url)
            .field("coach_ai_ollama_model", &self.coach_ai_ollama_model)
            .field("coach_ai_base_url", &self.coach_ai_base_url)
            .field("coach_ai_model", &self.coach_ai_model)
            .field("coach_ai_ollama_pinned", &self.coach_ai_ollama_pinned)
            .field("coach_ai_pinned", &self.coach_ai_pinned)
            .field("coach_ai_rewrite_notes", &self.coach_ai_rewrite_notes)
            .field("coach_ai_separate", &self.coach_ai_separate)
            .field("coach_ai_reasoning", &self.coach_ai_reasoning)
            .field(
                "coach_ai_translate_openings",
                &self.coach_ai_translate_openings,
            )
            .field("coach_ai_translate_model", &self.coach_ai_translate_model)
            .field(
                "coach_ai_translate_language",
                &self.coach_ai_translate_language,
            )
            .field(
                "coach_ai_api_key",
                &self.coach_ai_api_key.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

impl Settings {
    /// Every stored key, over the defaults. A corrupt or unreadable entry keeps its default
    /// instead of failing the whole read.
    pub fn load(archive: &Archive) -> Settings {
        let mut settings = Settings::default();
        if let Some(value) = read(archive, KEY_ANALYSIS_DEPTH) {
            settings.analysis_depth = value;
        }
        if let Some(value) = read(archive, KEY_ARROWS) {
            settings.arrows = value;
        }
        settings.arrow_style = read(archive, KEY_ARROW_STYLE).unwrap_or_default();
        settings.board_theme = read(archive, KEY_BOARD_THEME).unwrap_or_default();
        settings.piece_set = read(archive, KEY_PIECE_SET).unwrap_or_default();
        settings.move_sounds = read(archive, KEY_MOVE_SOUNDS).unwrap_or_default();
        if let Some(value) = read::<u8>(archive, KEY_SOUND_VOLUME) {
            settings.sound_volume = value.min(100);
        }
        if let Some(value) = read(archive, KEY_SHOW_CLASS_ON_BOARD) {
            settings.show_class_on_board = value;
        }
        if let Some(value) = read(archive, KEY_HIGHLIGHT_KEY_MOVES_FOR) {
            settings.highlight_key_moves_for = value;
        }
        if let Some(value) = read(archive, KEY_PAUSE_ON_MOVE_TYPES) {
            settings.pause_on_move_types = value;
        }
        if let Some(value) = read(archive, KEY_SHOW_TIME_PER_MOVE) {
            settings.show_time_per_move = value;
        }
        settings.review_layout = read(archive, KEY_REVIEW_LAYOUT).unwrap_or_default();
        settings.analysis_layout = read(archive, KEY_ANALYSIS_LAYOUT).unwrap_or_default();
        if let Some(value) = read(archive, KEY_EVAL_BAR_LOCATION) {
            settings.eval_bar_location = value;
        }
        if let Some(value) = read(archive, KEY_COACH_AVATAR) {
            settings.coach_avatar = value;
        }
        if let Some(value) = read(archive, KEY_COACH_ADDRESSING) {
            settings.coach_addressing = value;
        }
        if let Some(value) = read(archive, KEY_COACH_PERSONA) {
            settings.coach_persona = value;
        }
        if let Some(value) = read(archive, KEY_COACH_DETAIL) {
            settings.coach_detail = value;
        }
        if let Some(value) = read(archive, KEY_GAME_OWNER_SCOPE) {
            settings.game_owner_scope = value;
        }
        if let Some(value) = read(archive, KEY_VOICE) {
            settings.voice = value;
        }
        settings.voice_skip_better = read(archive, KEY_VOICE_SKIP_BETTER).unwrap_or_default();
        settings.voice_options = read(archive, KEY_VOICE_OPTIONS);
        if let Some(value) = read(archive, KEY_THEME) {
            settings.theme = value;
        }
        if let Some(value) = read(archive, KEY_ACCURACY_METHOD) {
            settings.accuracy_method = value;
        }
        if let Some(value) = read(archive, KEY_TURNING_POINT_LAYER) {
            settings.turning_point_layer = value;
        }
        settings.risky_layer = Some(read(archive, KEY_RISKY_LAYER).unwrap_or(false));
        if let Some(value) = read(archive, KEY_CLASS_LABELS) {
            settings.class_labels = value;
        }
        settings.queue_on_pause = read(archive, KEY_QUEUE_ON_PAUSE).unwrap_or_default();
        settings.queue_prioritise_paused =
            read(archive, KEY_QUEUE_PRIORITISE_PAUSED).unwrap_or_default();
        settings.queue_on_open = read(archive, KEY_QUEUE_ON_OPEN).unwrap_or_default();
        settings.queue_on_start = read(archive, KEY_QUEUE_ON_START).unwrap_or_default();
        settings.missed_puzzle_delay =
            Some(read(archive, KEY_MISSED_PUZZLE_DELAY).unwrap_or_default());
        settings.engine_path = read(archive, KEY_ENGINE_PATH);
        settings.engine_compare_path = read(archive, KEY_ENGINE_COMPARE_PATH);
        settings.engine_depths = read(archive, KEY_ENGINE_DEPTHS);
        settings.analysis_limit_mode =
            Some(read(archive, KEY_ANALYSIS_LIMIT_MODE).unwrap_or_default());
        settings.engine_time_limits = read::<EngineTimeLimits>(archive, KEY_ENGINE_TIME_LIMITS)
            .map(EngineTimeLimits::sanitized);
        settings.infinite_review = Some(read(archive, KEY_INFINITE_REVIEW).unwrap_or(false));
        settings.engine_threads = read(archive, KEY_ENGINE_THREADS);
        settings.engine_syzygy_path = non_empty(read(archive, KEY_ENGINE_SYZYGY_PATH));
        settings.engine_uci_options = read(archive, KEY_ENGINE_UCI_OPTIONS).unwrap_or_default();
        settings.sealed_live = Some(read(archive, KEY_SEALED_LIVE).unwrap_or(false));
        settings.cloud_evals = Some(read(archive, KEY_CLOUD_EVALS).unwrap_or(false));
        settings.cloud_cdb_evals = Some(read(archive, KEY_CDB_EVALS).unwrap_or(false));
        settings.cloud_import_evals = Some(read(archive, KEY_CLOUD_IMPORT_EVALS).unwrap_or(false));
        settings.opening_wikibooks = Some(read(archive, KEY_OPENING_WIKIBOOKS).unwrap_or(false));
        settings.lichess_explorer_token = read(archive, KEY_LICHESS_EXPLORER_TOKEN);
        settings.lichess_sync_token = read(archive, KEY_LICHESS_SYNC_TOKEN);
        settings.boundary_margin_pct = read(archive, KEY_BOUNDARY_MARGIN);
        settings.update_mode = Some(read(archive, KEY_UPDATE_MODE).unwrap_or_default());
        settings.update_channel = Some(read(archive, KEY_UPDATE_CHANNEL).unwrap_or_default());
        settings.update_branch = Some(
            read::<String>(archive, KEY_UPDATE_BRANCH)
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| "main".to_string()),
        );
        settings.update_check_on_startup =
            Some(read(archive, KEY_UPDATE_CHECK_ON_STARTUP).unwrap_or(false));
        settings.update_allow_unprotected =
            Some(read(archive, KEY_UPDATE_ALLOW_UNPROTECTED).unwrap_or(false));
        settings.update_build_dir = read::<String>(archive, KEY_UPDATE_BUILD_DIR)
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        settings.update_github_token = read(archive, KEY_UPDATE_GITHUB_TOKEN);
        settings.coach_ai_provider = Some(read(archive, KEY_COACH_AI_PROVIDER).unwrap_or_default());
        settings.coach_ai_ollama_url = Some(
            non_empty(read(archive, KEY_COACH_AI_OLLAMA_URL))
                .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string()),
        );
        settings.coach_ai_ollama_model = Some(
            non_empty(read(archive, KEY_COACH_AI_OLLAMA_MODEL))
                .unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_string()),
        );
        settings.coach_ai_base_url = non_empty(read(archive, KEY_COACH_AI_BASE_URL));
        settings.coach_ai_model = non_empty(read(archive, KEY_COACH_AI_MODEL));
        settings.coach_ai_ollama_pinned =
            Some(read(archive, KEY_COACH_AI_OLLAMA_PINNED).unwrap_or_default());
        settings.coach_ai_pinned = Some(read(archive, KEY_COACH_AI_PINNED).unwrap_or_default());
        settings.coach_ai_rewrite_notes =
            Some(read(archive, KEY_COACH_AI_REWRITE_NOTES).unwrap_or_default());
        settings.coach_ai_separate = Some(read(archive, KEY_COACH_AI_SEPARATE).unwrap_or_default());
        settings.coach_ai_reasoning =
            Some(read(archive, KEY_COACH_AI_REASONING).unwrap_or_default());
        settings.coach_ai_translate_openings =
            Some(read(archive, KEY_COACH_AI_TRANSLATE_OPENINGS).unwrap_or_default());
        settings.coach_ai_translate_model = non_empty(read(archive, KEY_COACH_AI_TRANSLATE_MODEL));
        settings.coach_ai_translate_language =
            non_empty(read(archive, KEY_COACH_AI_TRANSLATE_LANGUAGE));
        settings.coach_ai_api_key = non_empty(read(archive, KEY_COACH_AI_API_KEY));
        settings
    }

    /// Write every key. `sealed_live` is stored as `false` when absent, which is the documented
    /// default; callers gate the transition to `true` (see [`crate::sealed_live::gate`]).
    pub fn save(&self, archive: &Archive) -> openply_core::Result<()> {
        archive.set_settings(&[
            (
                KEY_ANALYSIS_DEPTH,
                serde_json::to_value(self.analysis_depth)?,
            ),
            (KEY_ARROWS, serde_json::to_value(self.arrows)?),
            (KEY_ARROW_STYLE, serde_json::to_value(self.arrow_style)?),
            (KEY_REVIEW_LAYOUT, serde_json::to_value(self.review_layout)?),
            (
                KEY_ANALYSIS_LAYOUT,
                serde_json::to_value(self.analysis_layout)?,
            ),
            (KEY_BOARD_THEME, serde_json::to_value(self.board_theme)?),
            (KEY_PIECE_SET, serde_json::to_value(self.piece_set)?),
            (KEY_MOVE_SOUNDS, serde_json::to_value(self.move_sounds)?),
            (
                KEY_SOUND_VOLUME,
                serde_json::to_value(self.sound_volume.min(100))?,
            ),
            (
                KEY_SHOW_CLASS_ON_BOARD,
                serde_json::to_value(self.show_class_on_board)?,
            ),
            (
                KEY_HIGHLIGHT_KEY_MOVES_FOR,
                serde_json::to_value(self.highlight_key_moves_for)?,
            ),
            (
                KEY_PAUSE_ON_MOVE_TYPES,
                serde_json::to_value(&self.pause_on_move_types)?,
            ),
            (
                KEY_SHOW_TIME_PER_MOVE,
                serde_json::to_value(self.show_time_per_move)?,
            ),
            (
                KEY_EVAL_BAR_LOCATION,
                serde_json::to_value(self.eval_bar_location)?,
            ),
            (KEY_COACH_AVATAR, serde_json::to_value(self.coach_avatar)?),
            (
                KEY_COACH_ADDRESSING,
                serde_json::to_value(self.coach_addressing)?,
            ),
            (KEY_COACH_PERSONA, serde_json::to_value(self.coach_persona)?),
            (KEY_COACH_DETAIL, serde_json::to_value(self.coach_detail)?),
            (
                KEY_GAME_OWNER_SCOPE,
                serde_json::to_value(self.game_owner_scope)?,
            ),
            (KEY_VOICE, serde_json::to_value(self.voice)?),
            (
                KEY_VOICE_SKIP_BETTER,
                serde_json::to_value(self.voice_skip_better)?,
            ),
            (
                KEY_VOICE_OPTIONS,
                serde_json::to_value(&self.voice_options)?,
            ),
            (KEY_THEME, serde_json::to_value(self.theme)?),
            (
                KEY_ACCURACY_METHOD,
                serde_json::to_value(self.accuracy_method)?,
            ),
            (
                KEY_TURNING_POINT_LAYER,
                serde_json::to_value(self.turning_point_layer)?,
            ),
            (
                KEY_RISKY_LAYER,
                serde_json::to_value(self.risky_layer.unwrap_or(false))?,
            ),
            (KEY_CLASS_LABELS, serde_json::to_value(&self.class_labels)?),
            (
                KEY_QUEUE_ON_PAUSE,
                serde_json::to_value(self.queue_on_pause)?,
            ),
            (
                KEY_QUEUE_PRIORITISE_PAUSED,
                serde_json::to_value(self.queue_prioritise_paused)?,
            ),
            (KEY_QUEUE_ON_OPEN, serde_json::to_value(self.queue_on_open)?),
            (
                KEY_QUEUE_ON_START,
                serde_json::to_value(self.queue_on_start)?,
            ),
            (
                KEY_MISSED_PUZZLE_DELAY,
                serde_json::to_value(self.missed_puzzle_delay.unwrap_or_default())?,
            ),
            (KEY_ENGINE_PATH, serde_json::to_value(&self.engine_path)?),
            (KEY_ENGINE_DEPTHS, serde_json::to_value(self.engine_depths)?),
            (
                KEY_ANALYSIS_LIMIT_MODE,
                serde_json::to_value(self.effective_limit_mode())?,
            ),
            (
                KEY_ENGINE_TIME_LIMITS,
                serde_json::to_value(self.engine_time_limits)?,
            ),
            (
                KEY_INFINITE_REVIEW,
                serde_json::to_value(self.infinite_review_enabled())?,
            ),
            (
                KEY_ENGINE_THREADS,
                serde_json::to_value(self.engine_threads)?,
            ),
            (
                KEY_ENGINE_SYZYGY_PATH,
                serde_json::to_value(&self.engine_syzygy_path)?,
            ),
            (
                KEY_ENGINE_UCI_OPTIONS,
                serde_json::to_value(&self.engine_uci_options)?,
            ),
            (
                KEY_SEALED_LIVE,
                serde_json::to_value(self.sealed_live.unwrap_or(false))?,
            ),
            (
                KEY_CLOUD_EVALS,
                serde_json::to_value(self.cloud_evals.unwrap_or(false))?,
            ),
            (
                KEY_CDB_EVALS,
                serde_json::to_value(self.cloud_cdb_evals.unwrap_or(false))?,
            ),
            (
                KEY_CLOUD_IMPORT_EVALS,
                serde_json::to_value(self.cloud_import_evals.unwrap_or(false))?,
            ),
            (
                KEY_OPENING_WIKIBOOKS,
                serde_json::to_value(self.opening_wikibooks.unwrap_or(false))?,
            ),
            (
                KEY_LICHESS_EXPLORER_TOKEN,
                serde_json::to_value(&self.lichess_explorer_token)?,
            ),
            // Stored only in the system keychain, never in openply.sqlite.
            (KEY_LICHESS_SYNC_TOKEN, serde_json::Value::Null),
            (
                KEY_BOUNDARY_MARGIN,
                serde_json::to_value(self.boundary_margin_pct)?,
            ),
            (
                KEY_UPDATE_MODE,
                serde_json::to_value(self.effective_update_mode())?,
            ),
            (
                KEY_UPDATE_CHANNEL,
                serde_json::to_value(self.update_channel.unwrap_or_default())?,
            ),
            (
                KEY_UPDATE_BRANCH,
                serde_json::to_value(self.effective_update_branch())?,
            ),
            (
                KEY_ENGINE_COMPARE_PATH,
                serde_json::to_value(&self.engine_compare_path)?,
            ),
            (
                KEY_UPDATE_CHECK_ON_STARTUP,
                serde_json::to_value(self.update_check_on_startup_enabled())?,
            ),
            (
                KEY_UPDATE_ALLOW_UNPROTECTED,
                serde_json::to_value(self.update_allow_unprotected_enabled())?,
            ),
            (
                KEY_UPDATE_BUILD_DIR,
                serde_json::to_value(&self.update_build_dir)?,
            ),
            (
                KEY_UPDATE_GITHUB_TOKEN,
                serde_json::to_value(&self.update_github_token)?,
            ),
            (
                KEY_COACH_AI_PROVIDER,
                serde_json::to_value(self.coach_ai_provider.unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_OLLAMA_URL,
                serde_json::to_value(&self.coach_ai_ollama_url)?,
            ),
            (
                KEY_COACH_AI_OLLAMA_MODEL,
                serde_json::to_value(&self.coach_ai_ollama_model)?,
            ),
            (
                KEY_COACH_AI_BASE_URL,
                serde_json::to_value(&self.coach_ai_base_url)?,
            ),
            (
                KEY_COACH_AI_MODEL,
                serde_json::to_value(&self.coach_ai_model)?,
            ),
            (
                KEY_COACH_AI_OLLAMA_PINNED,
                serde_json::to_value(self.coach_ai_ollama_pinned.clone().unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_PINNED,
                serde_json::to_value(self.coach_ai_pinned.clone().unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_REWRITE_NOTES,
                serde_json::to_value(self.coach_ai_rewrite_notes.unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_SEPARATE,
                serde_json::to_value(self.coach_ai_separate.unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_REASONING,
                serde_json::to_value(self.coach_ai_reasoning.unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_TRANSLATE_OPENINGS,
                serde_json::to_value(self.coach_ai_translate_openings.unwrap_or_default())?,
            ),
            (
                KEY_COACH_AI_TRANSLATE_MODEL,
                serde_json::to_value(&self.coach_ai_translate_model)?,
            ),
            (
                KEY_COACH_AI_TRANSLATE_LANGUAGE,
                serde_json::to_value(&self.coach_ai_translate_language)?,
            ),
            (
                KEY_COACH_AI_API_KEY,
                serde_json::to_value(&self.coach_ai_api_key)?,
            ),
        ])
    }

    /// Pass ladder for this game's analysis: the engine crate's documented ladder, with the
    /// configured depths substituted in when the user changed them.
    pub fn passes(&self) -> Vec<Pass> {
        self.passes_to(AnalysisDepth::Maximum)
    }

    /// The ladder up to `target` and no further: fast is one pass, deep two, maximum all three.
    /// A request never searches deeper than the target it was asked for.
    pub fn passes_to(&self, target: AnalysisDepth) -> Vec<Pass> {
        ladder_for(
            self.effective_limit_mode(),
            self.ladder_depths(),
            self.ladder_time_limits(),
            target,
        )
    }

    /// Whether game analysis limits positions by fixed depth (default) or time per position.
    pub fn effective_limit_mode(&self) -> AnalysisLimitMode {
        self.analysis_limit_mode.unwrap_or_default()
    }

    /// The depth each rung of the ladder searches to (`fast`, `deep`, `maximum`).
    pub fn ladder_depths(&self) -> EngineDepths {
        self.engine_depths.unwrap_or_default()
    }

    /// Per-rung time limits (ms) and minimum depth when running in Time mode.
    pub fn ladder_time_limits(&self) -> EngineTimeLimits {
        self.engine_time_limits.unwrap_or_default().sanitized()
    }

    /// The depth a request with `target` (the `analysis_depth` setting when `None`) ends at.
    pub fn target_depth(&self, target: Option<AnalysisDepth>) -> u16 {
        self.ladder_depths()
            .for_analysis_depth(target.unwrap_or(self.analysis_depth))
    }

    /// The time per position (ms) a request with `target` ends at in Time mode.
    pub fn target_time_ms(&self, target: Option<AnalysisDepth>) -> u64 {
        self.ladder_time_limits()
            .for_analysis_depth(target.unwrap_or(self.analysis_depth))
    }

    /// Whether opt-in continuous deepening of the open review game is enabled (default off).
    pub fn infinite_review_enabled(&self) -> bool {
        self.infinite_review.unwrap_or(false)
    }

    /// Whether sealed live analysis is on (default off).
    pub fn sealed_live_enabled(&self) -> bool {
        self.sealed_live.unwrap_or(false)
    }

    /// Whether Lichess cloud evaluations may seed analysis (default off).
    pub fn cloud_evals_enabled(&self) -> bool {
        self.cloud_evals.unwrap_or(false)
    }

    /// Whether chessdb.cn evaluations may seed analysis after Lichess (default off).
    pub fn cdb_evals_enabled(&self) -> bool {
        self.cloud_cdb_evals.unwrap_or(false)
    }

    /// The boundary margin as expected points (0..1) for the grader: the stored percentage clamped
    /// to `0..=MAX_BOUNDARY_MARGIN_PCT`, the default when unset or not a number.
    pub fn boundary_margin_ep(&self) -> f64 {
        boundary_margin_ep(self.boundary_margin_pct)
    }

    /// Whether Lichess's own server analysis is kept when importing Lichess games (default off).
    pub fn cloud_import_evals_enabled(&self) -> bool {
        self.cloud_import_evals.unwrap_or(false)
    }

    /// Whether opt-in Wikibooks opening descriptions are enabled (default off).
    pub fn opening_wikibooks_enabled(&self) -> bool {
        self.opening_wikibooks.unwrap_or(false)
    }

    /// Effective updater source (`releases` or `branch`). Defaults to `releases`.
    pub fn effective_update_mode(&self) -> UpdateMode {
        self.update_mode.unwrap_or_default()
    }

    /// Effective branch tracked in Branch mode. Defaults to `"main"`.
    pub fn effective_update_branch(&self) -> &str {
        self.update_branch
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("main")
    }

    /// Whether automatic update checks on startup are enabled (default off).
    pub fn update_check_on_startup_enabled(&self) -> bool {
        self.update_check_on_startup.unwrap_or(false)
    }

    /// Whether Branch mode may build branches GitHub does not mark protected (default off).
    pub fn update_allow_unprotected_enabled(&self) -> bool {
        self.update_allow_unprotected.unwrap_or(false)
    }
}

fn read<T: DeserializeOwned>(archive: &Archive, key: &str) -> Option<T> {
    match archive.get_setting(key) {
        Ok(Some(value)) if !value.is_null() => serde_json::from_value(value).ok(),
        _ => None,
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

impl Settings {
    /// The coach the notes and the summary speak with, in English. The facts for an AI model use
    /// this one; text for the reader uses [`Settings::coach_voice_in`].
    pub fn coach_voice(&self) -> CoachVoice {
        self.coach_voice_in(CoachLanguage::En)
    }

    /// The same coach in the language of the page, which the page sends along with each request.
    pub fn coach_voice_in(&self, language: CoachLanguage) -> CoachVoice {
        CoachVoice {
            addressing: self.coach_addressing,
            persona: self.coach_persona,
            detail: self.coach_detail,
            language,
        }
    }

    /// Whether the optional conversational coach is configured to contact a model (default off).
    pub fn coach_ai_provider(&self) -> CoachAiProvider {
        self.coach_ai_provider.unwrap_or_default()
    }

    /// The model picked for translations, while the active provider still offers it. `None` means
    /// the coach's own model.
    pub fn translation_model(&self) -> Option<String> {
        let pinned = match self.coach_ai_provider() {
            CoachAiProvider::Off => return None,
            CoachAiProvider::Ollama => &self.coach_ai_ollama_pinned,
            CoachAiProvider::Openai => &self.coach_ai_pinned,
        };
        let model = self.coach_ai_translate_model.as_ref()?;
        pinned.as_ref()?.contains(model).then(|| model.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_engine::analyze::default_passes;
    use openply_engine::process::SearchLimit;

    #[test]
    fn coach_ai_is_off_by_default_and_its_key_is_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(&dir.path().join("a.sqlite")).unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(loaded.coach_ai_provider(), CoachAiProvider::Off);
        assert_eq!(
            loaded.coach_ai_ollama_url.as_deref(),
            Some(DEFAULT_OLLAMA_URL)
        );
        assert_eq!(loaded.coach_ai_api_key, None);

        let custom = Settings {
            coach_ai_provider: Some(CoachAiProvider::Openai),
            coach_ai_base_url: Some("https://llm.example/v1".into()),
            coach_ai_model: Some("my-model".into()),
            coach_ai_api_key: Some("sk-very-secret".into()),
            ..Settings::default()
        };
        custom.save(&archive).unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(loaded.coach_ai_provider(), CoachAiProvider::Openai);
        assert_eq!(
            loaded.coach_ai_base_url.as_deref(),
            Some("https://llm.example/v1")
        );
        assert_eq!(loaded.coach_ai_api_key.as_deref(), Some("sk-very-secret"));
        let debug = format!("{loaded:?}");
        assert!(!debug.contains("sk-very-secret"), "{debug}");
        assert!(
            debug.contains("coach_ai_api_key: Some(\"[redacted]\")"),
            "{debug}"
        );
    }

    fn archive() -> (tempfile::TempDir, Archive) {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        (dir, archive)
    }

    #[test]
    fn defaults_match_the_ui_default_settings() {
        let settings = Settings::default();
        assert_eq!(settings.analysis_depth, AnalysisDepth::Deep);
        assert_eq!(settings.arrows, ArrowMode::Both);
        assert!(settings.show_class_on_board);
        assert_eq!(settings.highlight_key_moves_for, KeyMoveFor::Both);
        assert!(settings.show_time_per_move);
        assert_eq!(settings.eval_bar_location, EvalBarLocation::Left);
        assert!(settings.coach_avatar);
        assert_eq!(settings.coach_addressing, CoachAddressing::You);
        assert_eq!(settings.game_owner_scope, GameOwnerScope::Archive);
        assert!(!settings.voice);
        assert_eq!(settings.theme, ThemeName::Dark);
        assert_eq!(settings.accuracy_method, AccuracyMethod::Lichess);
        assert!(!settings.turning_point_layer);
        assert!(settings.class_labels.is_empty());
        assert_eq!(
            settings.sealed_live,
            Some(false),
            "sealed live is off by default"
        );
        assert_eq!(settings.cloud_evals, Some(false), "cloud evals are off");
        assert_eq!(
            settings.cloud_import_evals,
            Some(false),
            "importing Lichess's analysis is off"
        );
        assert!(!settings.cloud_evals_enabled());
        assert!(!settings.cloud_import_evals_enabled());
        assert_eq!(settings.cloud_cdb_evals, Some(false), "CDB evals are off");
        assert!(!settings.cdb_evals_enabled());
    }

    #[test]
    fn the_cloud_switches_are_stored_under_their_own_keys_and_survive_a_round_trip() {
        let (_dir, archive) = archive();
        assert_eq!(Settings::load(&archive), Settings::default());

        let settings = Settings {
            cloud_evals: Some(true),
            cloud_import_evals: Some(true),
            cloud_cdb_evals: Some(true),
            ..Settings::default()
        };
        settings.save(&archive).unwrap();

        let stored: serde_json::Value = archive.get_setting(KEY_CLOUD_EVALS).unwrap().unwrap();
        assert_eq!(stored, serde_json::json!(true));
        let stored: serde_json::Value = archive
            .get_setting(KEY_CLOUD_IMPORT_EVALS)
            .unwrap()
            .unwrap();
        assert_eq!(stored, serde_json::json!(true));

        let loaded = Settings::load(&archive);
        assert!(loaded.cloud_evals_enabled());
        assert!(loaded.cloud_import_evals_enabled());
        assert!(loaded.cdb_evals_enabled());
        assert_eq!(
            archive.get_setting(KEY_CDB_EVALS).unwrap(),
            Some(serde_json::json!(true))
        );
    }

    #[test]
    fn an_incoming_payload_without_the_cloud_switches_keeps_them_off() {
        // `None` means "not sent": the archive default is off, and `save` writes that.
        let (_dir, archive) = archive();
        let settings = Settings {
            cloud_evals: None,
            cloud_import_evals: None,
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        let loaded = Settings::load(&archive);
        assert!(!loaded.cloud_evals_enabled());
        assert!(!loaded.cloud_import_evals_enabled());
    }

    #[test]
    fn the_missed_puzzle_delay_round_trips_and_a_damaged_value_is_one_day() {
        let (_dir, archive) = archive();
        let one_day = Some(MissDelay::default());
        assert_eq!(Settings::load(&archive).missed_puzzle_delay, one_day);
        let range = MissDelay::new(2, Some(5));
        let settings = Settings {
            missed_puzzle_delay: range,
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        assert_eq!(Settings::load(&archive).missed_puzzle_delay, range);
        for damaged in [
            serde_json::json!("soon"),
            serde_json::json!(null),
            serde_json::json!({ "days": 0 }),
            serde_json::json!({ "days": -1 }),
            serde_json::json!({ "days": 1.5 }),
            serde_json::json!({ "days": 366 }),
            serde_json::json!({ "days": 5, "up_to": 2 }),
            serde_json::json!({ "days": 5, "up_to": 400 }),
        ] {
            archive
                .set_settings(&[(KEY_MISSED_PUZZLE_DELAY, damaged.clone())])
                .unwrap();
            let loaded = Settings::load(&archive).missed_puzzle_delay;
            assert_eq!(loaded, one_day, "{damaged}");
        }
    }

    #[test]
    fn the_boundary_margin_defaults_to_one_and_a_half_percent_and_round_trips() {
        let (_dir, archive) = archive();
        assert!((Settings::load(&archive).boundary_margin_ep() - 0.015).abs() < 1e-12);
        let settings = Settings {
            boundary_margin_pct: Some(2.5),
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(loaded.boundary_margin_pct, Some(2.5));
        assert!((loaded.boundary_margin_ep() - 0.025).abs() < 1e-12);
        let wild = Settings {
            boundary_margin_pct: Some(80.0),
            ..Settings::default()
        };
        assert!((wild.boundary_margin_ep() - MAX_BOUNDARY_MARGIN_PCT / 100.0).abs() < 1e-12);
        let off = Settings {
            boundary_margin_pct: Some(0.0),
            ..Settings::default()
        };
        assert_eq!(off.boundary_margin_ep(), 0.0);
    }

    #[test]
    fn explorer_token_round_trips_and_is_redacted_from_debug() {
        let (_dir, archive) = archive();
        let settings = Settings {
            lichess_explorer_token: Some("test-secret-token".into()),
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(
            loaded.lichess_explorer_token.as_deref(),
            Some("test-secret-token")
        );
        let debug = format!("{loaded:?}");
        assert!(!debug.contains("test-secret-token"), "{debug}");
        assert!(debug.contains("[redacted]"));
    }

    #[test]
    fn json_field_names_are_the_ui_wire_names() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        let object = json.as_object().unwrap();
        for key in [
            "analysis_depth",
            "arrows",
            "arrow_style",
            "board_theme",
            "piece_set",
            "move_sounds",
            "sound_volume",
            "show_class_on_board",
            "highlight_key_moves_for",
            "pause_on_move_types",
            "show_time_per_move",
            "review_layout",
            "analysis_layout",
            "eval_bar_location",
            "coach_avatar",
            "coach_addressing",
            "coach_persona",
            "coach_detail",
            "game_owner_scope",
            "voice",
            "voice_skip_better",
            "theme",
            "accuracy_method",
            "turning_point_layer",
            "class_labels",
        ] {
            assert!(object.contains_key(key), "missing {key} in {json}");
        }
        assert_eq!(json["accuracy_method"], "lichess");
        assert_eq!(json["analysis_depth"], "deep");
        assert_eq!(json["arrow_style"], "openply");
        assert_eq!(json["review_layout"], "wide");
        assert_eq!(json["analysis_layout"], "wide");
        assert_eq!(json["board_theme"], "green");
        assert_eq!(json["piece_set"], "cburnett");
        assert_eq!(json["move_sounds"], false);
        assert_eq!(json["sound_volume"], 50);
        assert_eq!(json["coach_addressing"], "you");
        assert_eq!(json["coach_persona"], "classic");
        assert_eq!(json["coach_detail"], "normal");
        assert_eq!(json["game_owner_scope"], "archive");
        assert_eq!(json["class_labels"], serde_json::json!({}));
    }

    #[test]
    fn legacy_clients_keep_default_stops_and_empty_selection_plays_through() {
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(
            json["pause_on_move_types"],
            serde_json::json!(["brilliant", "great", "mistake", "miss", "blunder"])
        );
        json.as_object_mut().unwrap().remove("pause_on_move_types");
        let mut settings: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(settings.pause_on_move_types, default_pause_types());
        settings.pause_on_move_types.clear();
        let (_dir, archive) = archive();
        settings.save(&archive).unwrap();
        assert!(Settings::load(&archive).pause_on_move_types.is_empty());
    }

    #[test]
    fn voice_options_default_missing_fields() {
        let options: VoiceOptions = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(options.name, None);
        assert_eq!(options.rate, 1.0);
        assert_eq!(options.pitch, 1.0);
        assert_eq!(options.model, None);
        assert_eq!(options.neural_voice, None);
        assert_eq!(options.gpu, None);
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert!(json["voice_options"].is_null());
    }

    #[test]
    fn every_setting_round_trips_through_the_archive() {
        let (_dir, archive) = archive();
        let mut settings = Settings {
            analysis_depth: AnalysisDepth::Maximum,
            arrows: ArrowMode::Off,
            arrow_style: ArrowStyle::Lichess,
            board_theme: BoardTheme::Purple,
            piece_set: PieceSet::Celtic,
            move_sounds: true,
            sound_volume: 80,
            show_class_on_board: false,
            highlight_key_moves_for: KeyMoveFor::Me,
            pause_on_move_types: vec![PauseType::Tricky, PauseType::BookEnd],
            show_time_per_move: false,
            review_layout: ColumnLayout::Classic,
            analysis_layout: ColumnLayout::Classic,
            eval_bar_location: EvalBarLocation::Right,
            coach_avatar: false,
            coach_addressing: CoachAddressing::Names,
            coach_persona: CoachPersona::Strategist,
            coach_detail: CoachDetail::Detailed,
            game_owner_scope: GameOwnerScope::Session,
            voice: true,
            voice_skip_better: true,
            voice_options: Some(VoiceOptions {
                name: Some("Samantha (Enhanced)".to_string()),
                rate: 1.15,
                pitch: 0.9,
                model: Some("kokoro-fp32".to_string()),
                neural_voice: Some("af_heart".to_string()),
                gpu: Some(false),
                by_language: BTreeMap::from([(
                    "de".to_string(),
                    LanguageVoice {
                        name: None,
                        model: Some("piper-de_DE-kerstin-medium".to_string()),
                    },
                )]),
            }),
            theme: ThemeName::Light,
            accuracy_method: AccuracyMethod::ChessComStyle,
            turning_point_layer: true,
            risky_layer: Some(true),
            coach_ai_separate: Some(true),
            coach_ai_reasoning: Some(crate::coach_ai::CoachReasoning::High),
            ..Settings::default()
        };
        settings
            .class_labels
            .insert(MoveClass::Brilliant, "Sigma".to_string());
        settings.engine_path = Some("C:/Chess/stockfish.exe".to_string());
        settings.engine_compare_path = Some("C:/Chess/lc0/lc0.exe".to_string());
        settings.engine_depths = Some(EngineDepths {
            fast: 10,
            deep: 16,
            maximum: 22,
        });
        settings.sealed_live = Some(true);
        settings.save(&archive).unwrap();

        let loaded = Settings::load(&archive);
        assert_eq!(loaded, settings);
    }

    #[test]
    fn an_empty_archive_yields_the_defaults() {
        let (_dir, archive) = archive();
        assert_eq!(Settings::load(&archive), Settings::default());
    }

    #[test]
    fn a_corrupt_entry_falls_back_to_its_default_only() {
        let (_dir, archive) = archive();
        archive
            .set_setting(KEY_THEME, &serde_json::json!("ultraviolet"))
            .unwrap();
        archive
            .set_setting(KEY_ARROW_STYLE, &serde_json::json!("curly"))
            .unwrap();
        for (key, value) in [
            (KEY_BOARD_THEME, serde_json::json!("plaid")),
            (KEY_PIECE_SET, serde_json::json!(3)),
            (KEY_MOVE_SOUNDS, serde_json::json!("loud")),
            (KEY_SOUND_VOLUME, serde_json::json!(200)),
        ] {
            archive.set_setting(key, &value).unwrap();
        }
        archive
            .set_setting(KEY_VOICE, &serde_json::json!(true))
            .unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(
            loaded.theme,
            ThemeName::Dark,
            "unreadable value keeps the default"
        );
        assert_eq!(loaded.arrow_style, ArrowStyle::OpenPly);
        assert_eq!(loaded.board_theme, BoardTheme::Green);
        assert_eq!(loaded.piece_set, PieceSet::Cburnett);
        assert!(!loaded.move_sounds);
        assert_eq!(loaded.sound_volume, 100);
        assert!(loaded.voice, "a readable neighbour is still applied");
    }

    #[test]
    fn the_pass_ladder_is_the_engine_default_until_depths_are_changed() {
        let settings = Settings::default();
        assert_eq!(settings.passes(), default_passes());
        assert_eq!(settings.passes()[0].multipv, 2);
        for pass in settings.passes() {
            assert!(matches!(pass.limit, SearchLimit::Depth(_)));
        }

        let shortened = Settings {
            engine_depths: Some(EngineDepths {
                fast: 8,
                deep: 14,
                maximum: 20,
            }),
            ..Settings::default()
        };
        let passes = shortened.passes();
        assert_eq!(passes.len(), default_passes().len());
        assert_eq!(passes[0].limit, SearchLimit::Depth(8));
        assert_eq!(passes[1].limit, SearchLimit::Depth(14));
        assert_eq!(passes[2].limit, SearchLimit::Depth(20));
        assert_eq!(
            passes[2].multipv, 3,
            "depths change, multi-PV width does not"
        );
    }

    #[test]
    fn a_target_stops_the_ladder_at_its_rung() {
        let settings = Settings::default();
        let depths = |target| {
            settings
                .passes_to(target)
                .iter()
                .map(|pass| pass.limit)
                .collect::<Vec<_>>()
        };
        assert_eq!(depths(AnalysisDepth::Fast), vec![SearchLimit::Depth(12)]);
        assert_eq!(
            depths(AnalysisDepth::Deep),
            vec![SearchLimit::Depth(12), SearchLimit::Depth(18)]
        );
        assert_eq!(depths(AnalysisDepth::Maximum).len(), 3);
        assert_eq!(
            settings.passes(),
            settings.passes_to(AnalysisDepth::Maximum)
        );
    }

    #[test]
    fn a_target_honours_changed_depths() {
        let settings = Settings {
            engine_depths: Some(EngineDepths {
                fast: 8,
                deep: 14,
                maximum: 20,
            }),
            ..Settings::default()
        };
        assert_eq!(
            settings.passes_to(AnalysisDepth::Deep)[1].limit,
            SearchLimit::Depth(14)
        );
        assert_eq!(settings.target_depth(Some(AnalysisDepth::Maximum)), 20);
        assert_eq!(
            settings.target_depth(None),
            14,
            "the default setting is deep"
        );
    }

    #[test]
    fn the_setting_is_the_default_target() {
        let settings = Settings {
            analysis_depth: AnalysisDepth::Fast,
            ..Settings::default()
        };
        assert_eq!(settings.target_depth(None), 12);
        assert_eq!(settings.target_depth(Some(AnalysisDepth::Maximum)), 24);
    }

    #[test]
    fn targets_are_ordered_by_depth() {
        assert!(AnalysisDepth::Fast < AnalysisDepth::Deep);
        assert!(AnalysisDepth::Deep < AnalysisDepth::Maximum);
        assert_eq!(AnalysisDepth::Deep.rungs(), 2);
    }

    #[test]
    fn engine_compare_path_round_trips_and_defaults_to_unset() {
        let (_dir, archive) = archive();
        assert_eq!(Settings::load(&archive).engine_compare_path, None);
        let settings = Settings {
            engine_compare_path: Some("C:/Chess/lc0/lc0.exe".to_string()),
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        assert_eq!(
            archive.get_setting(KEY_ENGINE_COMPARE_PATH).unwrap(),
            Some(serde_json::json!("C:/Chess/lc0/lc0.exe"))
        );
        assert_eq!(
            Settings::load(&archive).engine_compare_path.as_deref(),
            Some("C:/Chess/lc0/lc0.exe")
        );
    }

    #[test]
    fn queue_choices_round_trip_and_default_to_the_plain_behaviour() {
        let (_dir, archive) = archive();
        let loaded = Settings::load(&archive);
        assert_eq!(loaded.queue_on_pause, QueueOnPause::Stop);
        assert_eq!(loaded.queue_prioritise_paused, QueuePrioritisePaused::Run);
        assert_eq!(loaded.queue_on_open, QueueOnOpen::Front);
        assert_eq!(loaded.queue_on_start, QueueOnStart::Keep);
        Settings {
            queue_on_pause: QueueOnPause::Finish,
            queue_prioritise_paused: QueuePrioritisePaused::Resume,
            queue_on_open: QueueOnOpen::Prioritise,
            queue_on_start: QueueOnStart::Pause,
            ..Settings::default()
        }
        .save(&archive)
        .unwrap();
        let loaded = Settings::load(&archive);
        assert_eq!(loaded.queue_on_pause, QueueOnPause::Finish);
        assert_eq!(
            loaded.queue_prioritise_paused,
            QueuePrioritisePaused::Resume
        );
        assert_eq!(loaded.queue_on_open, QueueOnOpen::Prioritise);
        assert_eq!(loaded.queue_on_start, QueueOnStart::Pause);
    }

    #[test]
    fn engine_threads_round_trip_and_default_to_unset() {
        let (_dir, archive) = archive();
        assert_eq!(Settings::load(&archive).engine_threads, None);
        let settings = Settings {
            engine_threads: Some(4),
            ..Settings::default()
        };
        settings.save(&archive).unwrap();
        assert_eq!(Settings::load(&archive).engine_threads, Some(4));
    }

    #[test]
    fn analysis_depth_selects_a_single_shot_depth() {
        let depths = EngineDepths::default();
        assert_eq!(depths.for_analysis_depth(AnalysisDepth::Fast), 12);
        assert_eq!(depths.for_analysis_depth(AnalysisDepth::Deep), 18);
        assert_eq!(depths.for_analysis_depth(AnalysisDepth::Maximum), 24);
    }

    #[test]
    fn updater_settings_round_trip_and_redact_github_token() {
        let (_dir, archive) = archive();
        let default = Settings::load(&archive);
        assert_eq!(default.effective_update_mode(), UpdateMode::Releases);
        assert_eq!(default.effective_update_branch(), "main");
        assert_eq!(default.update_channel, Some(UpdateChannel::Stable));
        assert!(!default.update_check_on_startup_enabled());
        assert!(!default.update_allow_unprotected_enabled());
        assert_eq!(default.update_build_dir, None);
        assert_eq!(default.update_github_token, None);

        let custom = Settings {
            update_mode: Some(UpdateMode::Branch),
            update_branch: Some("feature/updater".to_string()),
            update_channel: Some(UpdateChannel::Prerelease),
            update_check_on_startup: Some(true),
            update_allow_unprotected: Some(true),
            update_build_dir: Some("D:/OpenPlyBuild".to_string()),
            update_github_token: Some("ghp_secret_value".to_string()),
            ..Settings::default()
        };
        custom.save(&archive).unwrap();

        let loaded = Settings::load(&archive);
        assert_eq!(loaded.effective_update_mode(), UpdateMode::Branch);
        assert_eq!(loaded.effective_update_branch(), "feature/updater");
        assert_eq!(loaded.update_channel, Some(UpdateChannel::Prerelease));
        assert!(loaded.update_check_on_startup_enabled());
        assert!(loaded.update_allow_unprotected_enabled());
        assert_eq!(loaded.update_build_dir.as_deref(), Some("D:/OpenPlyBuild"));
        assert_eq!(
            loaded.update_github_token.as_deref(),
            Some("ghp_secret_value")
        );

        let debug = format!("{loaded:?}");
        assert!(!debug.contains("ghp_secret_value"), "{debug}");
    }
}
