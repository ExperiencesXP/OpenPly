/**
 * Wire types. These mirror the serde JSON of the Rust crates one to one so the Tauri
 * implementation of `ReviewSource` can pass backend values through untouched:
 *   - crates/openply-core/src/model.rs     (Game, MoveRecord, TimeControl, ...)
 *   - crates/openply-core/src/analysis.rs  (GameAnalysis, PlyAnalysis, Score, ...)
 *   - crates/openply-core/src/class.rs     (MoveClass)
 *   - crates/openply-coach/src/lib.rs      (CoachNote, Span, Arrow, VisualButton)
 * Field names are therefore snake_case, exactly as serde emits them.
 */

import type { Language } from '../i18n/locale';

export type MoveClass =
  | 'brilliant'
  | 'great'
  | 'best'
  | 'excellent'
  | 'good'
  | 'book'
  | 'inaccuracy'
  | 'mistake'
  | 'miss'
  | 'blunder'
  | 'forced';

/** Summary-table order (chess.com order, Forced last). Mirrors `MoveClass::ALL`. */
export const MOVE_CLASSES: readonly MoveClass[] = [
  'brilliant',
  'great',
  'best',
  'excellent',
  'good',
  'book',
  'inaccuracy',
  'mistake',
  'miss',
  'blunder',
  'forced',
];

/** chess.com's default display names. Mirrors `MoveClass::default_label`. */
export const DEFAULT_CLASS_LABELS: Readonly<Record<MoveClass, string>> = {
  brilliant: 'Brilliant',
  great: 'Great',
  best: 'Best',
  excellent: 'Excellent',
  good: 'Good',
  book: 'Book',
  inaccuracy: 'Inaccuracy',
  mistake: 'Mistake',
  miss: 'Miss',
  blunder: 'Blunder',
  forced: 'Forced',
};

/** Mirrors `MoveClass::retry_eligible`. */
export function retryEligible(c: MoveClass): boolean {
  return c === 'inaccuracy' || c === 'mistake' || c === 'miss' || c === 'blunder';
}

/** Mirrors `MoveClass::is_key`. */
export function isKeyClass(c: MoveClass): boolean {
  return c === 'brilliant' || c === 'great' || c === 'mistake' || c === 'miss' || c === 'blunder';
}

/** Mirrors `MoveClass::is_positive`. */
export function isPositiveClass(c: MoveClass): boolean {
  return (
    c === 'brilliant' ||
    c === 'great' ||
    c === 'best' ||
    c === 'excellent' ||
    c === 'good' ||
    c === 'book'
  );
}

/** Serde: `Color` is renamed to "w" / "b". */
export type Color = 'w' | 'b';

/** Engine score from the point of view of the side to move (UCI native). */
export type Score = { kind: 'cp'; value: number } | { kind: 'mate'; value: number };

export type Phase = 'opening' | 'middlegame' | 'endgame';
export type Pressure = 'comfortable' | 'moderate' | 'low' | 'scramble' | 'forced';
export type BlunderCause =
  | 'hung_piece'
  | 'one_move_tactic'
  | 'mate'
  | 'endgame_technique'
  | 'miscounted_exchange'
  | 'allowed_fork'
  | 'pin_or_skewer'
  | 'discovered_attack'
  | 'trapped_piece'
  | 'removed_defender'
  | 'combination'
  | 'lost_pawn'
  | 'allowed_promotion'
  | 'other';

/** Why any serious error happened (`openply_core::ErrorCause`): a loss, a missed chance or a slip. */
export type ErrorCause =
  | BlunderCause
  | 'missed_mate'
  | 'missed_faster_mate'
  | 'missed_promotion'
  | 'missed_free_piece'
  | 'missed_fork'
  | 'missed_pin_or_skewer'
  | 'missed_discovered_attack'
  | 'missed_trapped_piece'
  | 'missed_removed_defender'
  | 'missed_material'
  | 'missed_pawn'
  | 'allowed_stalemate'
  | 'exposed_king'
  | 'allowed_passed_pawn'
  | 'threw_away_win'
  | 'lost_castling'
  | 'chased_piece'
  | 'gave_away_advantage'
  | 'handed_over_advantage';

/* ---------------------------------------------------------------- core::model */

export interface Player {
  name: string;
  rating: number | null;
  title: string | null;
}

export type Speed =
  | 'ultrabullet'
  | 'bullet'
  | 'blitz'
  | 'rapid'
  | 'classical'
  | 'daily'
  | 'correspondence';

export interface TimeControl {
  raw: string;
  initial_ms: number;
  increment_ms: number;
  delay_ms: number;
  delay_kind: 'none' | 'fischer' | 'simple' | 'bronstein';
  periods: { moves: number | null; seconds: number }[];
  daily_seconds_per_move: number | null;
  speed: Speed | null;
  speed_origin: 'platform' | 'derived';
}

export interface MoveRecord {
  ply: number;
  san: string;
  uci: string;
  fen_after: string;
  /** Remaining clock of the mover after this move. */
  clock_ms: number | null;
  think_ms: number | null;
}

export interface Opening {
  eco: string | null;
  name: string;
  /** Missing in older fixture payloads; the UI derives it from `name` when needed. */
  family?: string;
  variation?: string | null;
  book_plies: number | null;
  book_version?: string | null;
}

export type GameResult = '1-0' | '0-1' | '1/2-1/2' | '*';

/** Where a practice/play-out game was started from, when it came from another game. */
export interface GameOrigin {
  game_id: string;
  /** Plies played in the source game before this one began (0 = its start position). */
  ply: number;
  /** Source game title at creation time, "White vs Black". */
  label: string;
  /** The opponent in the source game, for the compact row. */
  short_label?: string | null;
}

export interface Game {
  id: string;
  platform: string;
  external_id: string | null;
  url: string | null;
  white: Player;
  black: Player;
  user_color: Color | null;
  result: GameResult;
  termination: string | null;
  time_control: TimeControl;
  rated: boolean | null;
  started_at: number | null;
  initial_fen: string;
  moves: MoveRecord[];
  opening: Opening | null;
  /** Present when the game began from a position inside another game. */
  origin?: GameOrigin | null;
  /** Archive flag; absent in older payloads. */
  favourite?: boolean;
  tags?: string[];
}

/* ------------------------------------------------------------ core::analysis */

export interface PlyAnalysis {
  ply: number;
  color: Color;
  san: string;
  uci: string;
  phase: Phase;
  /** Mover's point of view. */
  score_before: Score;
  score_after: Score;
  /** Lichess display expected points for the mover before / after, 0..1. */
  ep_before: number;
  ep_after: number;
  /** Tuned classification expected points lost; this is the quantity the move label used. */
  ep_loss: number;
  class: MoveClass;
  overridden_band: MoveClass | null;
  turning_point: boolean;
  best_uci: string | null;
  best_pv: string[];
  ep_if_best: number | null;
  think_ms: number | null;
  pressure: Pressure | null;
  motifs: string[];
  /** Set on blunders only; statistics count these. */
  blunder_cause: BlunderCause | null;
  /** Set on every blunder, mistake and miss; absent from older payloads. */
  error_cause?: ErrorCause | null;
  /** Net material offered in pawn units if the opponent accepts. The offer alone does not determine the grade. */
  sacrificed_material?: number;
  /** A Brilliant first choice the mover did not play. Older reviews may also carry a Great alternative. */
  best_class?: MoveClass | null;
  /** Lichess per-move accuracy, 0..100. */
  move_accuracy: number;
  /** The loss-band cutoff the move's loss sits within 1.5% EP of (`GradeBoundary`); absent otherwise. */
  boundary?: GradeBoundary | null;
}

/** `openply_core::GradeBoundary`: a cutoff a move's grade sits right on. EP values are 0..1. */
export interface GradeBoundary {
  loss: number;
  cutoff: number;
  below: MoveClass;
  above: MoveClass;
}

export type AccuracyMethod = 'lichess' | 'chess_com_style';

export interface SideAccuracy {
  overall: number | null;
  opening: number | null;
  middlegame: number | null;
  endgame: number | null;
}

export interface AccuracyReport {
  method: AccuracyMethod;
  white: SideAccuracy;
  black: SideAccuracy;
}

export interface GameRatings {
  white: number | null;
  black: number | null;
  method: string;
}

export interface GameAnalysis {
  game_id: string;
  grading: { white_rating: number | null; black_rating: number | null; rules_version: string };
  status: 'partial' | 'complete';
  depth: number;
  /** Guaranteed time budget per position (ms) when analysed in Time mode. */
  search_ms?: number | null;
  plies: PlyAnalysis[];
  accuracy: AccuracyReport;
  alt_accuracy: AccuracyReport;
  ratings: GameRatings;
  /** Plies (1-based) where each phase starts: [middlegame_start, endgame_start]. */
  phase_starts: [number | null, number | null];
  created_at: number;
}

/* --------------------------------------------------------------- coach::lib */

export type Span =
  | { kind: 'text'; text: string }
  | { kind: 'move'; san: string; uci: string }
  | { kind: 'square'; text: string; square: string }
  | { kind: 'eval'; text: string };

export type ArrowColor = 'green' | 'red' | 'orange' | 'blue';

export interface Arrow {
  from: string;
  to: string;
  color: ArrowColor;
}

export type VisualAction = 'show_fork' | 'show_lost_piece' | 'show_mate' | 'show_threat' | 'show_idea';

export interface VisualButton {
  action: VisualAction;
  label: string;
  line: string[];
  from_before: boolean;
  arrows: Arrow[];
}

export interface CoachNote {
  ply: number;
  class: MoveClass;
  headline: Span[];
  why: Span[];
  better: Span[];
  /** The engine's move would have been brilliant/great: what it would have done (grading-4). */
  missed?: Span[];
  time: Span[];
  deeper: Span[][];
  arrows: Arrow[];
  buttons: VisualButton[];
  retry_available: boolean;
  /** What this move means for the game so far, and the facts this coach points out. */
  aside?: Span[];
  /** Two or three questions the reader can ask back, with their answers. */
  replies?: CoachReply[];
}

/** What the reader can ask. `i18n/coach.ts` has the wording; skip a question it does not know. */
export type CoachQuestion =
  // About one move.
  | 'why' | 'look_for' | 'plan' | 'what_if' | 'threat' | 'best_reply' | 'answered' | 'next_time'
  | 'seen_before' | 'what_worked' | 'alternatives' | 'what_next'
  // About the whole game (`ReviewBundle.talk`).
  | 'turning_point' | 'went_well' | 'work_on' | 'replay' | 'what_happened' | 'where_else' | 'clock'
  | 'comeback' | 'streak' | 'opening';
/**
 * The move a question or its answer is about. `ply` is where to jump: the move itself, or for a move
 * that was not played (`what_if`) the move it would have replaced.
 */
export interface CoachAbout {
  san: string;
  uci: string;
  ply: number;
}
export interface CoachReply {
  question: CoachQuestion;
  about?: CoachAbout | null;
  answer: Span[];
  /** The questions this answer leads on to, up to three steps deep in all. */
  next?: CoachReply[];
}

/** What the coach can say about one position. A question may be one this version has no words for. */
export interface PositionReply {
  question: 'tried' | 'standing' | 'danger' | 'best_move' | 'line';
  /** The move the question names. */
  about?: { san: string; uci: string } | null;
  answer: Span[];
  /** What the answer rests on: another basis for the same question means it is out of date. */
  basis: string;
}

/* ---------------------------------------------------------------- settings */

export type ArrowMode = 'both' | 'coach' | 'best' | 'off';
/** How arrows and marked squares are drawn on every board. The first one is the default. */
export const ARROW_STYLES = ['openply', 'lichess'] as const;
/** Wide: the move list has its own column when it fits. Classic: it always sits under the coach. */
export const COLUMN_LAYOUTS = ['wide', 'classic'] as const;
export type ColumnLayout = (typeof COLUMN_LAYOUTS)[number];
export type ArrowStyle = (typeof ARROW_STYLES)[number];
/** The square colours and the pieces of every board. The first ones are the defaults. */
export const BOARD_THEMES = ['green', 'brown', 'blue', 'grey', 'purple'] as const;
export type BoardTheme = (typeof BOARD_THEMES)[number];
export const PIECE_SETS = ['cburnett', 'merida', 'chessnut', 'celtic'] as const;
export type PieceSet = (typeof PIECE_SETS)[number];
export type CoachAddressing = 'you' | 'colors' | 'names';
export const COACH_PERSONAS = ['classic', 'mentor', 'tactician', 'strategist', 'competitor'] as const;
export type CoachPersona = (typeof COACH_PERSONAS)[number];
/** What happens to the games being analysed when the queue is paused. */
export type QueueOnPause = 'stop' | 'finish';
/** What Prioritise does while the queue is paused. */
export type QueuePrioritisePaused = 'run' | 'resume' | 'wait';
/** What opening a game that still has to be analysed does to its place in the queue. */
export type QueueOnOpen = 'front' | 'prioritise' | 'keep';
/** The queue's state after a start with games left over. */
export type QueueOnStart = 'keep' | 'resume' | 'pause';
export type CoachDetail = 'brief' | 'normal' | 'detailed';
export type GameOwnerScope = 'archive' | 'session';
export type OwnerSide = 'white' | 'black' | 'both' | 'neither';
export type EvalBarLocation = 'auto' | 'left' | 'right';
export type KeyMoveFor = 'both' | 'me' | 'opponent';
export const DEFAULT_PAUSE_TYPES = ['brilliant', 'great', 'mistake', 'miss', 'blunder'] as const;
export const PAUSE_TYPES = [...DEFAULT_PAUSE_TYPES, 'tricky', 'inaccuracy', 'book_end'] as const;
export type PauseType = (typeof PAUSE_TYPES)[number];
export type AnalysisDepth = 'fast' | 'deep' | 'maximum';
export type AnalysisLimitMode = 'depth' | 'time';
export type ThemeName = 'dark' | 'light';
export type UpdateChannel = 'stable' | 'prerelease';
export type UpdateMode = 'releases' | 'branch';

/** How long the model may think before it answers. */
export type CoachReasoning = 'default' | 'off' | 'low' | 'medium' | 'high' | 'max';

export interface ReviewSettings {
  analysis_depth: AnalysisDepth;
  /** How game analysis limits each position: fixed depth (default) or time per position with minimum depth. */
  analysis_limit_mode?: AnalysisLimitMode | null;
  /** Per-rung time per position (ms) and minimum depth for Time mode. */
  engine_time_limits?: EngineTimeLimits | null;
  /** Keep deepening the open game in Review while idle; off by default. */
  infinite_review?: boolean | null;
  arrows: ArrowMode;
  /** Read through `toArrowStyle`: an absent or unknown value means OpenPly's own style. */
  arrow_style?: ArrowStyle;
  /** Read through `toBoardTheme` and `toPieceSet`, like the arrow style. */
  board_theme?: BoardTheme;
  piece_set?: PieceSet;
  move_sounds?: boolean;
  /** Volume of the move and puzzle sounds, 0 to 100. */
  sound_volume?: number;
  show_class_on_board: boolean;
  highlight_key_moves_for: KeyMoveFor;
  /** An empty selection means play through without pausing. */
  pause_on_move_types?: readonly PauseType[];
  show_time_per_move: boolean;
  eval_bar_location: EvalBarLocation;
  /** Where the move list sits in Game Review and on the Analysis board; absent means wide. */
  review_layout?: ColumnLayout;
  analysis_layout?: ColumnLayout;
  coach_avatar: boolean;
  /** How the coach refers to the two players ("you", "colors", "names"). */
  coach_addressing?: CoachAddressing;
  /** Who the coach is (`coach.persona` in the archive). */
  coach_persona?: CoachPersona;
  /** How much the coach says (`coach.detail` in the archive). */
  coach_detail?: CoachDetail;
  /** Whether marking White/Black as yourself saves to the archive or lasts only for this review. */
  game_owner_scope?: GameOwnerScope;
  voice: boolean;
  /** Skip the coach’s better-move section when reading aloud. */
  voice_skip_better?: boolean;
  /** Read-aloud voice, speed and pitch; absent/`null` = the most natural voice at normal pace. */
  voice_options?: VoiceOptions | null;
  theme: ThemeName;
  accuracy_method: AccuracyMethod;
  /** Optional layer (spec 3.2): small marker on turning-point moves. */
  turning_point_layer: boolean;
  /** Tricky (!?) retains the original Risky setting for existing profiles. */
  risky_layer?: boolean | null;
  /** User labels per canonical class id; missing = chess.com default. */
  class_labels: Partial<Record<MoveClass, string>>;
  queue_on_pause?: QueueOnPause;
  queue_prioritise_paused?: QueuePrioritisePaused;
  queue_on_open?: QueueOnOpen;
  queue_on_start?: QueueOnStart;
  /** When a missed puzzle comes back. Read through `readMissDelay`; absent = after one day. */
  missed_puzzle_delay?: MissDelay | null;
  /** Desktop shell only: explicit engine binary, `null`/absent = discovery. */
  engine_path?: string | null;
  /** Desktop shell only: second UCI engine for Analysis board comparison. */
  engine_compare_path?: string | null;
  /** Desktop shell only: depth of the fast / deep / maximum passes. */
  engine_depths?: EngineDepths | null;
  /** Desktop shell only: search threads for the engine; `null`/absent = the default (2). */
  engine_threads?: number | null;
  /** Desktop shell only: optional local folder containing Syzygy tablebases (`.rtbw` / `.rtbz`). */
  engine_syzygy_path?: string | null;
  /** Desktop shell only: optional allow-listed extra UCI options (canonical name -> value). */
  engine_uci_options?: Record<string, string>;
  /** Desktop shell only. Off by default; turning it on needs the acknowledged warning. */
  sealed_live?: boolean | null;
  /**
   * Desktop shell only, off by default: look positions up in Lichess's cloud database before the
   * local engine searches them. Only the FEN of each position is sent, and only with this on.
   */
  cloud_evals?: boolean | null;
  /** Desktop shell only, off by default: look positions up in chessdb.cn after a Lichess miss. */
  cloud_cdb_evals?: boolean | null;
  /** Desktop shell only, off by default: keep Lichess's own analysis for imported Lichess games. */
  cloud_import_evals?: boolean | null;
  /** Desktop shell only, off by default: fetch English opening descriptions from Wikibooks on the Analysis board. */
  opening_wikibooks?: boolean | null;
  /** Optional OAuth token for the Lichess-games opening explorer; masters needs none. */
  lichess_explorer_token?: string | null;
  /** Optional Lichess personal access token for account sync; stored only in the system keychain. */
  lichess_sync_token?: string | null;
  /**
   * Desktop shell only: how close (percent EP) a grade must sit to a loss-band cutoff to be
   * re-checked deeper with a cleared hash. Absent/`null` = the default (1.5); 0 turns it off.
   */
  boundary_margin_pct?: number | null;
  /** Desktop shell only: update source (`releases` or `branch`). Default `releases`. */
  update_mode?: UpdateMode | null;
  update_channel?: UpdateChannel | null;
  /** Desktop shell only: branch tracked in `branch` mode. Default `"main"`. */
  update_branch?: string | null;
  /** Desktop shell only: check for updates automatically on startup (off by default). */
  update_check_on_startup?: boolean | null;
  /** Desktop shell only: let Branch mode build branches other than `main` that GitHub does not mark protected (off by default). */
  update_allow_unprotected?: boolean | null;
  /** Desktop shell only: optional custom directory for the updater's managed checkout and build cache. */
  update_build_dir?: string | null;
  /** Desktop shell only: optional GitHub token (only needed for private Releases or API metadata). */
  update_github_token?: string | null;
  /**
   * Desktop shell only, read-only: whether a GitHub token is saved. The shell never sends saved
   * tokens to the page; `TauriSource` turns these flags into a placeholder token value.
   */
  has_update_github_token?: boolean;
  /** Desktop shell only, read-only: whether a Lichess explorer token is saved. */
  has_lichess_explorer_token?: boolean;
  /** Desktop shell only, read-only: whether a Lichess sync token is saved in the system keychain. */
  has_lichess_sync_token?: boolean;
  /**
   * Desktop shell only, off by default: the optional conversational coach. `off` never contacts
   * a model; `ollama` uses a local Ollama server; `openai` a user-supplied compatible endpoint.
   */
  coach_ai_provider?: 'off' | 'ollama' | 'openai' | null;
  /** Ollama base URL; default `http://localhost:11434`. */
  coach_ai_ollama_url?: string | null;
  /** Default local model name; default `qwen4:35b-a3b`. */
  coach_ai_ollama_model?: string | null;
  /** Base URL of an OpenAI-compatible endpoint (for example `https://host/v1`). */
  coach_ai_base_url?: string | null;
  /** Default model name for the OpenAI-compatible endpoint. */
  coach_ai_model?: string | null;
  /** Models each Ask Coach box offers besides the default (local server). */
  coach_ai_ollama_pinned?: string[] | null;
  /** Models each Ask Coach box offers besides the default (OpenAI-compatible endpoint). */
  coach_ai_pinned?: string[] | null;
  /** Let the model word the built-in notes in Review in a richer way. Off by default. */
  coach_ai_rewrite_notes?: boolean | null;
  /** Keep Ask Coach apart from the built-in coach. Off by default: both are one conversation. */
  coach_ai_separate?: boolean | null;
  /** Reasoning level for Ask Coach questions; `default` sends nothing. */
  coach_ai_reasoning?: CoachReasoning | null;
  /** Offer to translate Wikibooks opening texts with the coach's provider. Off by default. */
  coach_ai_translate_openings?: boolean | null;
  /** Model for those translations; empty means the coach's own. */
  coach_ai_translate_model?: string | null;
  /** Language to translate into, as typed; empty means the interface language. */
  coach_ai_translate_language?: string | null;
  /** API key for the OpenAI-compatible endpoint; write-only (the shell never sends it back). */
  coach_ai_api_key?: string | null;
  /** Desktop shell only, read-only: whether a Coach AI API key is saved. */
  has_coach_ai_api_key?: boolean;
  /**
   * Desktop shell only, read-only: whether saved keys and tokens are in the system keychain.
   * `false` means they are in the local archive (no keychain answered). Unknown counts as `false`.
   */
  secrets_in_keychain?: boolean;
  coach_ai_key_mismatch?: boolean;
}

/** Whole days a missed puzzle stays away: `days`, or a random number from `days` to `up_to`. */
export interface MissDelay {
  days: number;
  up_to: number | null;
}

/** Mirrors `settings::VoiceOptions` in the desktop shell. */
export interface VoiceOptions {
  /** `SpeechSynthesisVoice.name`; `null` = pick automatically. */
  name: string | null;
  /** 1 = normal. */
  rate: number;
  /** 1 = the voice's own. */
  pitch: number;
  /**
   * A downloaded neural voice model (`src/tts/catalog.json` id), or `null`/absent for the system
   * voice. Until the model is on disk the system voice keeps reading.
   */
  model?: string | null;
  /** The voice within that model (`af_heart`, `Bella`, ...); absent = the model's default. */
  neural_voice?: string | null;
  /** Run neural voices on the GPU when the system offers WebGPU; absent = yes. */
  gpu?: boolean | null;
  /** The choice for other languages than English, by code; `name` and `model` above are English's. */
  by_language?: Record<string, LanguageVoice>;
}

/** Mirrors `settings::LanguageVoice`. */
export interface LanguageVoice {
  name?: string | null;
  model?: string | null;
}

export const DEFAULT_VOICE_OPTIONS: VoiceOptions = { name: null, rate: 1, pitch: 1, model: null, neural_voice: null, gpu: true };

export interface EngineDepths {
  fast: number;
  deep: number;
  maximum: number;
}

export interface EngineTimeLimits {
  fast_ms: number;
  deep_ms: number;
  maximum_ms: number;
  min_depth: number;
}

export const DEFAULT_SETTINGS: ReviewSettings = {
  analysis_depth: 'deep',
  analysis_limit_mode: 'depth',
  infinite_review: false,
  arrows: 'both',
  arrow_style: 'openply',
  board_theme: 'green',
  piece_set: 'cburnett',
  move_sounds: false,
  sound_volume: 50,
  show_class_on_board: true,
  highlight_key_moves_for: 'both',
  pause_on_move_types: DEFAULT_PAUSE_TYPES,
  show_time_per_move: true,
  eval_bar_location: 'left',
  review_layout: 'wide',
  analysis_layout: 'wide',
  coach_avatar: true,
  coach_addressing: 'you',
  coach_persona: 'classic',
  coach_detail: 'normal',
  game_owner_scope: 'archive',
  voice: false,
  voice_skip_better: false,
  theme: 'dark',
  accuracy_method: 'lichess',
  turning_point_layer: false,
  risky_layer: false,
  class_labels: {},
  queue_on_pause: 'stop',
  queue_prioritise_paused: 'run',
  queue_on_open: 'front',
  queue_on_start: 'keep',
  missed_puzzle_delay: { days: 1, up_to: null },
  cloud_evals: false,
  cloud_cdb_evals: false,
  cloud_import_evals: false,
  opening_wikibooks: false,
  update_mode: 'releases',
  update_channel: 'stable',
  update_branch: 'main',
  update_check_on_startup: false,
  update_allow_unprotected: false,
};

/* --------------------------------------------------------- principles::lib */

/** `PrincipleId`, serde snake_case. Display order. */
export type PrincipleId = 'develop' | 'centre' | 'castle' | 'activity' | 'king_safety' | 'trades' | 'rooks' | 'pawns';
export const PRINCIPLE_IDS: readonly PrincipleId[] = [
  'develop',
  'centre',
  'castle',
  'activity',
  'king_safety',
  'trades',
  'rooks',
  'pawns',
];
export const PRINCIPLE_LABELS: Readonly<Record<PrincipleId, string>> = {
  develop: 'Develop pieces',
  centre: 'Control the centre',
  castle: 'Castle early',
  activity: 'Active pieces',
  king_safety: 'Guard your king',
  trades: 'Trade wisely',
  rooks: 'Rooks on open files',
  pawns: 'Keep pawns together',
};
export type PrincipleStatus = 'kept' | 'mixed' | 'broken' | 'not_applicable';
export type PrincipleSeverity = 'lesson' | 'serious';

/** One played move that broke a principle (crates/openply-principles). */
export interface PrincipleViolation {
  principle: PrincipleId;
  /** 1-based ply of the move. */
  ply: number;
  color: Color;
  san: string;
  severity: PrincipleSeverity;
  title: string;
  /** What is on the board that makes the rule apply. */
  explanation: string;
  advice: string;
  ep_loss: number;
}

export interface PrincipleResult {
  id: PrincipleId;
  label: string;
  phase: Phase;
  /** One sentence the player can follow. */
  rule: string;
  status: PrincipleStatus;
  /** OpenPly's -100..100 rule score; null when not applicable. */
  score: number | null;
  /** Moves checked against the rule (followed it or broke it). */
  observations: number;
  kept: number;
  violations: PrincipleViolation[];
}

export interface GamePrinciples {
  rules_version: string;
  white: PrincipleResult[];
  black: PrincipleResult[];
}

/* ------------------------------------------------------------------ bundle */

export interface RepertoireDeviation {
  repertoire_id: string;
  repertoire_name: string;
  matched_plies: number;
  deviation_ply: number;
  deviation_by: 'user' | 'opponent';
  played_san: string;
  played_uci: string;
  prepared_moves: { san: string; uci: string }[];
}

/** Everything the review needs for one game, loaded once. */
export interface ReviewBundle {
  repertoire_deviation?: RepertoireDeviation;
  game: Game;
  analysis: GameAnalysis;
  coach: CoachNote[];
  summaryLine: Span[];
  /** The language of the coach's sentences here. English when it is not given. */
  language?: Language;
  /** Questions about the whole game, for the summary. Absent in the preview fixtures. */
  talk?: CoachReply[];
  /**
   * Supplementary per-ply data that the analysis type does not carry but the UI draws (engine
   * alternatives for the retry drill, the position before each move). The Tauri source derives
   * it from `GameEvals`.
   */
  positions: PlyPosition[];
  /** Opening at the start and after each ply; absent in older preview fixtures. */
  openings?: (Opening | null)[];
  /** The eight principles for both sides with the exact plies that broke them. */
  principles: GamePrinciples;
}

export type EvaluationSource = 'wasm' | 'desktop' | 'cloud' | 'lichess' | 'cdb';

export interface PlyPosition {
  ply: number;
  fen_before: string;
  fen_after: string;
  /** Engine alternatives in the position before the move, best first (white-POV-free: mover). */
  lines: { uci: string; score: Score; pv_san: string[]; pv: string[] }[];
  /** The evaluation's real stored depth; 0 when the raw evaluation is unavailable. */
  depth: number;
  /** Where this position's evaluation came from; absent for legacy/local evals. */
  source?: EvaluationSource | null;
  legal_moves: number;
  sacrifice: boolean;
}

/** `openply_core::PositionEval`: a bounded engine analysis of one FEN. */
export interface PositionEvaluation {
  fen: string;
  depth: number;
  search_ms?: number | null;
  lines: {
    uci: string;
    /** Score from the side to move in `fen`. */
    score: Score;
    pv: string[];
    depth: number;
    nodes: number | null;
  }[];
}
