import type { TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals } from './trainingResults';
import type { LibraryFilters } from '../logic/library';
import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type { AnalysisStudy } from '../logic/analysisStudy';
import type {
  Arrow,
  Color,
  CoachNote,
  EvaluationSource,
  Game,
  GameAnalysis,
  GameOrigin,
  GameResult,
  MoveClass,
  MoveRecord,
  Opening,
  Player,
  PlyAnalysis,
  PositionEvaluation,
  ReviewSettings,
  Score,
  Speed,
  AnalysisDepth,
  UpdateChannel,
  UpdateMode,
} from './types';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration, TrainingAdd,
  WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet, ShieldDrill,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate, CauseTraining,
} from './puzzleTypes';
import type { BlunderCause } from './types';
import type { GetBundleOptions, ReviewSource } from './source';

export interface BranchGradeInput {
  game: Game;
  ply?: number;
  uci: string;
  san: string;
  fenBefore: string;
  before: PositionEvaluation | null;
  after: PositionEvaluation;
}

export interface BranchGrade {
  analysis: PlyAnalysis;
  note: CoachNote | null;
  opening?: Opening | null;
  is_last_book?: boolean;
}

export interface ReviewSeed {
  openings: (Opening | null)[];
  positions: Record<number, PositionEvaluation>;
  grades: Record<number, BranchGrade>;
  sources?: Record<number, EvaluationSource>;
  live_count: number;
  total_positions: number;
}

export interface AnalysisPartialEvent {
  game_id: string;
  evaluated: number;
  total: number;
}

/**
 * App-level wire types: the library, import, accounts, analysis queue, engine, Ply Link host and
 * deep links. They mirror the serde JSON of apps/openply/src-tauri (commands.rs, queue.rs,
 * deeplink.rs); field names are snake_case except the events, which are camelCase on the wire.
 */

export type Platform = 'chesscom' | 'lichess' | 'otb' | 'unknown' | 'practice';

/** Platforms an account can be linked for. */
export type AccountPlatform = 'chesscom' | 'lichess';

export const PLATFORM_LABEL: Readonly<Record<string, string>> = {
  chesscom: 'chess.com',
  lichess: 'Lichess',
  otb: 'Over the board',
  unknown: 'Other',
  practice: 'Practice',
};

export type GameSort = 'newest_first' | 'oldest_first' | 'accuracy_first' | 'rating_first';
export type { OwnerSide } from './types';
import type { OwnerSide } from './types';
import type { ReviewStatus } from '../logic/reviewProgress';
export type { ReviewStatus } from '../logic/reviewProgress';
export type OwnerResult = 'win' | 'loss' | 'draw' | 'both' | 'neither' | 'mine';

/** `openply_core::archive::GameQuery`. Every filter is optional and they combine with AND. */
export interface GameQuery {
  platform?: Platform | null;
  speed?: Speed | null;
  user_color?: Color | null;
  result?: GameResult | null;
  owner_result?: OwnerResult | null;
  player?: string | null;
  opening_eco?: string | null;
  /** Words of the opening's name, or the start of its ECO code. */
  opening?: string | null;
  opponent_rating_min?: number | null;
  opponent_rating_max?: number | null;
  tag?: string | null;
  required_tags?: string[];
  exclude_tag?: string | null;
  favourite_only?: boolean;
  analysed_only?: boolean;
  unanalysed_only?: boolean;
  review_status?: ReviewStatus | null;
  started_after?: number | null;
  started_before?: number | null;
  /** First and last day as midnight UTC, for games of which only the date is known. */
  date_only_from?: number | null;
  date_only_to?: number | null;
  sort?: GameSort | null;
  limit?: number | null;
  offset?: number | null;
}

/**
 * One row of the library: `GameListItem` from `list_games`. The first block is what the command
 * returns today; the optional block is what the library needs on top and fills in lazily from
 * `get_game` / `get_analysis` until the command returns it directly (see the README).
 */
export interface LibraryRow {
  id: string;
  title: string;
  subtitle: string;
  platform: string;
  result: string;
  speed: string | null;
  started_at: number | null;
  accuracy: number | null;
  analysed: boolean;

  white?: Player;
  black?: Player;
  user_color?: Color | null;
  owner_side?: OwnerSide | null;
  time_control_raw?: string | null;
  opening?: { eco: string | null; name: string } | null;
  origin?: GameOrigin | null;
  favourite?: boolean;
  analysis_depth?: number | null;
  analysis_search_ms?: number | null;
  ply_count?: number;
  /** User's review progress state, distinct from engine-analysis coverage. */
  review_status?: ReviewStatus;
  review_examined_count?: number;
  review_total_count?: number;
}

export type AnalysisPhase = 'queued' | 'running' | 'partial' | 'complete' | 'cancelled' | 'failed';

/** Payload of the `analysis-progress` event. */
export interface AnalysisProgress {
  gameId: string;
  pass: number;
  /** Position index inside the pass; absent on pass-level events. */
  index?: number;
  /** Positions in the game (moves + 1). */
  total: number;
  depth: number;
  /** Time budget per position (ms) for this pass in Time mode. */
  searchMs?: number | null;
  status: AnalysisPhase;
  /** How deep this request goes. `complete` means this target was reached, not the maximum. */
  target?: AnalysisDepth;
  /** Rungs of the ladder up to the target (`pass + 1` of `passes`). Absent from older shells. */
  passes?: number;
}

/** One game in the queue (`QueueEntry` in queue.rs; camelCase on the wire). */
export interface QueueEntry {
  id: string;
  target: AnalysisDepth;
  /** Positions in the game (moves + 1); 0 when unknown. */
  positions: number;
  /** First rung of the ladder this request still has to run (0 = from the fast pass). */
  firstRung: number;
}

/** The `analysis-queue` event and the `analysis_queue` command (`QueueSnapshot` in queue.rs). */
export interface QueueSnapshot {
  paused: boolean;
  active: QueueEntry | null;
  /** Every game running concurrently when multiple engine workers are active. */
  activeGames?: QueueEntry[];
  queued: QueueEntry[];
  queuedCount: number;
  /** Games that run although the queue is paused; absent when there are none. */
  letThrough?: string[];
  /** Measured milliseconds per searched position at each rung; null until that rung was timed. */
  msPerPosition: (number | null)[];
  /** Configured concurrent worker count when greater than 1. */
  workers?: number;
}

/** What `request_analysis_batch` did (snake_case: it is a command result, not an event). */
export interface BatchReport {
  queued: number;
  already_queued: number;
  already_running: number;
  /** Ids that are not in the archive. */
  missing: string[];
}

/** A validated `openply://` route, as delivered by the `deep-link` event. */
export type DeepLinkRoute =
  | { kind: 'review'; game_id: string }
  | { kind: 'open'; pgn: string }
  | { kind: 'import'; source: string; user?: string }
  | { kind: 'player'; platform: string; username: string }
  | { kind: 'insights' }
  | { kind: 'train'; section?: string };

export type DeepLinkEvent = DeepLinkRoute & { url?: string };

export interface EngineCandidate {
  path: string;
  name: string;
}

export interface ManagedEngineBuild {
  version: string;
  id: string;
  url: string;
  member: string;
  archive_sha256: string;
  /** Absent for a release discovered after this OpenPly build until it is installed. */
  binary_sha256: string | null;
}

/** An official Stockfish release with builds for this machine, fastest first. */
export interface StockfishRelease {
  version: string;
  /** Digests compiled into OpenPly; otherwise discovered on GitHub after this build. */
  pinned: boolean;
  builds: ManagedEngineBuild[];
  /** The managed executable when this release is installed. */
  installed: string | null;
}

export interface EngineInstallProgress {
  phase: 'downloading' | 'verifying' | 'probing';
  downloaded: number;
  total: number | null;
}

export type SyzygyFolderStatus =
  | { state: 'unset' }
  | { state: 'missing' }
  | { state: 'empty' }
  | { state: 'ready'; wdl_files: number; dtz_files: number };

export type UciOptionSpec =
  | { kind: 'spin'; name: string; default: number; min: number; max: number; affects_eval: boolean }
  | { kind: 'check'; name: string; default: boolean; affects_eval: boolean }
  | { kind: 'combo'; name: string; default: string; vars: string[]; affects_eval: boolean };

export interface AccountGameCounts {
  /** Games no other linked account played. */
  own: number;
  /** Games against another linked account. */
  shared: number;
}

/** Which games leave the library with an account: none, its own, or also those shared with another linked account. */
export type RemoveGames = 'none' | 'own' | 'all';

export interface EngineStatus {
  configured_unavailable?: boolean;
  path: string | null;
  name: string | null;
  running: boolean;
  candidates: EngineCandidate[];
  threads: number;
  /** Most threads the Threads setting accepts here (every core but one). */
  max_threads?: number;
  hash_mb: number;
  /** Whether the chosen engine advertises `SyzygyPath`. */
  syzygy_supported?: boolean;
  /** Checked state of the configured local Syzygy folder. */
  syzygy_status?: SyzygyFolderStatus;
  /** Safe allow-listed extra UCI options offered by the chosen engine. */
  uci_options?: UciOptionSpec[];
  queued: number;
  active: string | null;
  /** True while continuous open-game deepening is actively searching. */
  continuous_active?: boolean;
}

export type ContinuousPhase = 'off' | 'idle' | 'running' | 'yielded' | 'max_reached';

/** Payload of the `continuous-analysis` event and `continuous_status` command. */
export interface ContinuousStatus {
  phase: ContinuousPhase;
  gameId: string | null;
  currentDepth: number;
  targetDepth: number | null;
  targetMs: number | null;
  index: number | null;
  total: number;
  passCompleted: boolean;
}

export interface EngineCompareSide {
  path: string;
  name: string;
  eval: PositionEvaluation;
}

export interface EngineComparison {
  fen: string;
  depth: number;
  a: EngineCompareSide;
  b: EngineCompareSide;
}

export interface SealedLiveWarning {
  warning: string;
  enabled: boolean;
  acknowledgement_required: boolean;
  /** Archive key the toggle writes (`link.sealed_live`). */
  key: string;
}

export interface Account {
  platform: string;
  username: string;
  synced_until: number | null;
  last_sync_at: number | null;
  enabled: boolean;
  is_owner: boolean;
  /** Minutes between automatic syncs (also synced when the app starts); absent or null when off. */
  auto_sync_minutes?: number | null;
}

export interface ImportOutcome {
  parsed: number;
  inserted: number;
  updated: number;
  duplicates: number;
  /** The game in the archive the last one was stored as, or was recognised as. */
  game_id?: string | null;
  errors: string[];
}

export interface WatchedPgnStatus {
  generation: number;
  watching: boolean;
  folder: string | null;
  last_import: {
    file: string;
    inserted: number;
    updated: number;
    duplicates: number;
    errors: number;
    first_error: string | null;
  } | null;
  error: string | null;
}

export interface WatchedPgnUpdate {
  status: WatchedPgnStatus;
  games_changed: boolean;
}

export interface SyncOutcome {
  platform: string;
  username: string;
  fetched: number;
  inserted: number;
  updated: number;
  duplicates: number;
  synced_until: number | null;
}

/** Running totals delivered by the desktop `sync-progress` event. */
export interface SyncProgress {
  platform: string;
  username: string;
  fetched: number;
  inserted: number;
}

/** Browsers Ply Link can be registered for, as the desktop shell names them. */
export type LinkBrowserId = 'firefox' | 'chrome' | 'edge' | 'brave' | 'chromium';

/** One browser's native-messaging registration, read back from disk. */
export interface LinkBrowserStatus {
  browser: LinkBrowserId;
  label: string;
  /** Manifest dialect: Firefox `allowed_extensions` or Chromium `allowed_origins`. */
  format: 'firefox' | 'chromium';
  /** The browser has a profile for this user. */
  detected: boolean;
  installed: boolean;
  manifest_path: string;
  registry_key: string | null;
  /** The second extension a Chromium manifest allows, else OpenPly's own. */
  extension_id: string | null;
  /** Why a manifest that exists is not usable, as a stable code (see `checkFacts`). */
  problem: string | null;
}

/** What the connection check found for one browser. */
export interface LinkCheckReport {
  browser: LinkBrowserId;
  ok: boolean;
  /** `ok`, a manifest `problem`, or why the host did not answer (see `checkFacts`). */
  code: string;
  /** The operating system's own message, when there is one. */
  detail: string | null;
}

/** A backup written from Settings → Backup. */
export interface BackupSaved {
  path: string;
  bytes: number;
}

/** What a backup file holds. */
export interface BackupInfo {
  schema_version: number;
  games: number;
  /** Whether the backup offers preferences to apply separately from the archive. */
  has_preferences: boolean;
}

/** Options for a new backup. Preferences are included unless the user unticks them. */
export interface BackupOptions {
  includePreferences?: boolean;
  /** Choices the webview keeps in its own storage. */
  webPreferences?: import('./webPrefs').WebPreferences;
}

/** The outcome of the last restore, shown until dismissed. */
export interface RestoreResult {
  ok: boolean;
  at_ms: number;
  games: number | null;
  /** The archive as it was before the restore. */
  safety_copy: string | null;
  error: string | null;
  /** true: applied from the backup; false: kept current; null/absent: older backup without preferences. */
  preferences?: boolean | null;
  /** The backup named an engine program; it waits for the user's choice on this computer. */
  engine_choice_needed?: boolean;
}

/** Why the copy of the archive before an upgrade could not be made. */
export interface ArchiveCopyFailure {
  reason: 'disk_full' | 'not_writable' | 'other';
  folder: string;
  /** What the copy and the upgrade take, and what the disk has. */
  needed_bytes: number | null;
  free_bytes: number | null;
  /** Only when the disk is too full. */
  missing_bytes: number | null;
  /** The technical message. */
  detail: string;
}

export type StartChoice = 'try_again' | 'without_copy';

/** A copy of the archive that was kept before an upgrade. */
export interface UpgradeCopy {
  name: string;
  path: string;
  bytes: number;
  made_ms: number;
  schema_version: number;
}

export interface ArchiveBackupStatus {
  /** The backup the next start restores. */
  restore_pending: BackupInfo | null;
  /** Whether that restore will use the preferences in the backup (false: keep the current ones). */
  restore_preferences?: boolean | null;
  last_restore: RestoreResult | null;
  /** Newest first. */
  upgrade_copies: UpgradeCopy[];
  /** The newest copy, until the reader has been told about it. */
  upgrade_notice: UpgradeCopy | null;
}

export interface LinkHostReport {
  /** The top-level four describe the Firefox registration. */
  installed: boolean;
  host: string;
  manifest_path: string;
  registry_key: string | null;
  /** Every supported browser, Firefox first. */
  browsers: LinkBrowserStatus[];
  /** The Chromium id of OpenPly's own extension. */
  pinned_chromium_extension_id: string | null;
}

export type RequestOutcome = 'queued' | 'already_queued' | 'already_running';

export type Unsubscribe = () => void;

export type ExplorerDatabase = 'masters' | 'lichess';

export interface ExplorerGame {
  id: string;
  opponent: string;
  color: Color;
  result: GameResult;
  started_at: number | null;
  ply: number;
}

export interface ArchiveMove {
  san: string;
  uci: string;
  games: number;
  wins: number;
  draws: number;
  losses: number;
  score: number;
  last_played: number | null;
  game_ids: string[];
}

export interface ArchiveExplorer {
  fen: string;
  opening: import('./types').Opening | null;
  book_moves?: { san: string; uci: string }[];
  own_games: ExplorerGame[];
  moves: ArchiveMove[];
  cached_lichess?: RemoteExplorer | null;
}

/** Sanitized English opening excerpt from Wikibooks ("Chess Opening Theory", CC BY-SA 4.0). */
export interface WikibooksExcerpt {
  text: string;
  page_url: string;
  license: string;
  license_url: string;
}

/** Names an excerpt by its opening, so its text never travels back from the page. */
export interface OpeningTranslationRequest {
  moves: readonly string[];
  /** The board itself, only used to refuse screenshot positions. */
  fen: string;
  game_id: string | null;
  /** The interface language. Rust uses the one typed in Settings instead, if there is one. */
  language: string;
}

export interface OpeningTranslation {
  text: string;
  model: string;
  /** The English text it was made from. */
  source: string;
}

export interface RemoteMove {
  uci: string;
  san: string;
  average_rating: number | null;
  white: number;
  draws: number;
  black: number;
  opening: import('./types').Opening | null;
}

export interface RemoteExplorer {
  database: ExplorerDatabase;
  fen: string;
  opening: import('./types').Opening | null;
  white: number;
  draws: number;
  black: number;
  moves: RemoteMove[];
  requires_token: boolean;
  cached: boolean;
}

export interface EditablePgn {
  pgn: string;
  original_pgn: string | null;
}

export interface PgnEditOutcome {
  analysis_invalidated: boolean;
  original_pgn: string | null;
  /** Only clocks, ratings or the time control changed: the review was regraded from the stored evaluations. */
  analysis_regraded?: boolean;
  /** Plies at the start of the game the edit left unchanged; their evaluations seed the next analysis. */
  preserved_plies?: number;
}

/** Everything the desktop shell does, on top of the review reads. */
export interface AppSource extends ReviewSource {
  /** `tauri` inside the desktop app, `preview` for the browser build with fixture data. */
  readonly kind: 'tauri' | 'preview';

  listLibrary(query: GameQuery): Promise<LibraryRow[]>;
  countLibrary(query: GameQuery): Promise<number>;
  setFavourite(id: string, favourite: boolean): Promise<void>;
  setLibraryFavourites?(ids: readonly string[], favourite: boolean): Promise<void>;
  /** Removes the games from the archive for good. Resolves to how many were deleted. */
  deleteLibraryGames?(ids: readonly string[]): Promise<number>;
  listLibraryTags?(): Promise<string[]>;
  editLibraryTag?(ids: readonly string[], tag: string, add: boolean): Promise<void>;
  listLibraryCollections?(): Promise<Record<string, Partial<LibraryFilters>>>;
  saveLibraryCollection?(name: string, filters: LibraryFilters | null): Promise<void>;

  getEditablePgn(id: string): Promise<EditablePgn>;
  saveGamePgn(id: string, expectedPgn: string, pgn: string): Promise<PgnEditOutcome>;
  importPgn(text: string, platformHint?: Platform | null): Promise<ImportOutcome>;
  importPgnUrl?(url: string): Promise<ImportOutcome>;
  listAccounts(): Promise<Account[]>;
  addAccount(platform: AccountPlatform, username: string): Promise<Account>;
  setAccountOwner(platform: AccountPlatform, username: string, isOwner: boolean): Promise<void>;
  /** Override which side is marked as the user for one game (null clears back to linked accounts). */
  setGameOwnerOverride?(id: string, side: OwnerSide | null): Promise<OwnerSide>;
  /** How many library games the account played: alone, and against another linked account. */
  accountGameCounts(platform: string, username: string): Promise<AccountGameCounts>;
  /** Unlink an account; resolves to the ids of the games removed with it. */
  removeAccount(platform: string, username: string, games: RemoveGames): Promise<string[]>;
  syncAccount(platform: AccountPlatform, username: string): Promise<SyncOutcome>;
  watchedPgnStatus?(): Promise<WatchedPgnStatus>;
  setWatchedPgnFolder?(folder: string | null): Promise<WatchedPgnStatus>;
  pickWatchedPgnFolder?(): Promise<string | null>;
  onWatchedPgnUpdate?(handler: (update: WatchedPgnUpdate) => void): Promise<Unsubscribe>;
  /** Sync this account automatically every `minutes` (and when the app starts); null turns it off. */
  setAccountAutoSync(platform: AccountPlatform, username: string, minutes: number | null): Promise<void>;

  /** The insights report (claims, focus list, trend series) for the archive owner's games. Desktop command: `get_insights`. */
  getInsights(filter: InsightsFilterWire, onProgress?: (done: number, total: number) => void): Promise<InsightsReport>;
  /** Offline bundled-book opening lookup for one or more positions (same order as `fens`). */
  lookupOpenings?(fens: readonly string[]): Promise<(Opening | null)[]>;
  /** Opt-in English opening description from Wikibooks ("Chess Opening Theory"). */
  /** `moves` lead to the opening; `fen` is the board itself, only used to refuse screenshot positions. */
  wikibooksOpeningDescription?(
    moves: readonly string[],
    fen: string,
    gameId?: string | null,
  ): Promise<WikibooksExcerpt | null>;
  /** A stored translation of the excerpt. Contacts nothing. */
  cachedOpeningTranslation?(request: OpeningTranslationRequest): Promise<OpeningTranslation | null>;
  /** Send the excerpt to the Ask Coach provider for translation; `id` is for cancelling. */
  translateOpening?(id: number, request: OpeningTranslationRequest): Promise<OpeningTranslation>;
  cancelOpeningTranslation?(id: number): Promise<void>;
  /** Open an allowed external page in the browser: the desktop webview blocks new windows. */
  openExternalLink?(url: string): Promise<void>;
  /** Own games and next moves at one position, plus the public/token-backed remote explorer. */
  archiveOpeningExplorer?(fen: string): Promise<ArchiveExplorer>;
  /** `gameId` names the archived game on screen: it decides whether `fen` may be sent. */
  openingExplorer?(database: ExplorerDatabase, fen: string, gameId?: string | null): Promise<RemoteExplorer>;
  listAnalysisStudies?(): Promise<AnalysisStudy[]>;
  saveAnalysisStudy?(study: AnalysisStudy): Promise<void>;
  deleteAnalysisStudy?(id: string): Promise<void>;

  /** Local-first puzzle training. Desktop commands mirror these method names in snake_case. */
  puzzleCounts(): Promise<PuzzleCounts>;
  // These drills require the desktop SQLite archive.
  woodpeckerSets?(): Promise<WoodpeckerSet[]>;
  createWoodpecker?(options: WoodpeckerOptions): Promise<WoodpeckerSet>;
  saveWoodpecker?(progress: WoodpeckerProgress): Promise<WoodpeckerSet>;
  renameWoodpecker?(id: number, name: string): Promise<WoodpeckerSet>;
  deleteWoodpecker?(id: number): Promise<boolean>;
  blunderShield?(limit: number): Promise<ShieldDrill[]>;
  /** Store one finished drill; false when its game was deleted. Desktop: `record_training_result`. */
  recordTrainingResult?(result: TrainingResult): Promise<boolean>;
  /** Carry over totals from before results were stored; only the first per section counts. */
  importTrainingBaseline?(section: TrainingSection, baseline: TrainingBaseline): Promise<boolean>;
  trainingTotals?(section: TrainingSection): Promise<TrainingTotals>;
  listPuzzles(query: PuzzleQuery): Promise<Puzzle[]>;
  dailyPuzzle(date: string): Promise<Puzzle | null>;
  generatePuzzles(includeOpponent: boolean): Promise<PuzzleGeneration>;
  /** "Train this" on a blunder-cause claim: only the owner's positions with that recorded cause.
   *  Desktop: `cause_training_puzzles`. */
  causeTraining?(cause: BlunderCause, gameIds: readonly string[]): Promise<CauseTraining>;
  /** "Add to training": one reviewed error becomes a puzzle. Desktop: `add_training_puzzle`. */
  addTrainingPuzzle?(gameId: string, ply: number): Promise<TrainingAdd>;
  /** An unrated attempt counts for everything but the rating. The mode `rated` always counts. */
  recordPuzzleAttempt(puzzleId: string, solved: boolean, mode: string, rated: boolean): Promise<AttemptOutcome>;
  puzzleStats(): Promise<PuzzleStats>;
  puzzleHistory(limit: number, ratedOnly?: boolean): Promise<AttemptRecord[]>;
  puzzleThemeRates(): Promise<ThemeSolveRate[]>;
  removePuzzleDatabase(): Promise<number>;
  lichessPuzzleInfo(): Promise<LichessPuzzleInfo>;
  downloadPuzzleDatabase(): Promise<PuzzleImportReport>;
  puzzleDownloadStatus(): Promise<PuzzleDownloadStatus>;
  cancelPuzzleDownload(): Promise<boolean>;

  /** `target` = how deep to go; without it the depth chosen in the settings, never more. */
  /** Grade one branch move with the mainline grading pipeline, when the backend supports it. */
  gradeBranchMove?(input: BranchGradeInput): Promise<BranchGrade>;
  /** Batch-hydrate openings, locally available/cached evaluations, and graded plies before Pass 0 completes. */
  getReviewSeed?(id: string, options?: GetBundleOptions): Promise<ReviewSeed>;

  requestAnalysis(id: string, target?: AnalysisDepth): Promise<RequestOutcome>;
  /**
   * Give a game priority without interrupting the active one. `asked` when the user pressed
   * Prioritise, else because its review opened; the queue settings decide what each does.
   */
  prioritiseAnalysis(id: string, asked?: boolean, focusPly?: number | null): Promise<boolean>;
  /** Many games in one round trip; the queue still runs them one at a time, in order. */
  requestAnalysisBatch(ids: string[], target?: AnalysisDepth): Promise<BatchReport>;
  cancelAnalysis(id: string): Promise<boolean>;
  /** Stop the running game and clear the queue. Resolves with how many games were stopped. */
  cancelAllAnalysis(): Promise<number>;
  pauseAnalysis(): Promise<void>;
  resumeAnalysis(): Promise<void>;
  analysisQueue(): Promise<QueueSnapshot>;
  engineStatus(): Promise<EngineStatus>;
  /** Installable Stockfish releases, newest first. */
  stockfishReleases?(check: boolean): Promise<StockfishRelease[]>;
  /** Install a release, or switch to it when it is already installed. */
  installStockfish?(version: string, buildId: string, progress: (event: EngineInstallProgress) => void): Promise<EngineStatus>;
  pickEngineFile?(): Promise<string | null>;
  pickCompareEngineFile?(): Promise<string | null>;
  pickUpdateBuildFolder?(): Promise<string | null>;
  pickSyzygyFolder?(): Promise<string | null>;

  /** Desktop only: why the user has to be asked before the archive is opened, or null once it is open. */
  startStatus?(): Promise<ArchiveCopyFailure | null>;
  /** Desktop only: null once the archive is open, or why another try to copy it failed. */
  startChoose?(choice: StartChoice): Promise<ArchiveCopyFailure | null>;
  quitApp?(): Promise<void>;

  /** Save a copy of the archive where the user chooses (null when cancelled). */
  backupArchive?(options?: BackupOptions): Promise<BackupSaved | null>;
  /** Check a backup the user picks and restore it at the next start (null when cancelled). */
  stageArchiveRestore?(): Promise<BackupInfo | null>;
  /** Choose separately whether the staged restore uses the preferences in the backup. */
  setArchiveRestorePreferences?(usePreferences: boolean): Promise<void>;
  cancelArchiveRestore?(): Promise<void>;
  archiveBackupStatus?(): Promise<ArchiveBackupStatus>;
  /** Preferences stored in the webview that a restore brought back; consumed once at startup. */
  takeRestoredWebPreferences?(): Promise<import('./webPrefs').WebPreferences | null>;
  dismissRestoreResult?(): Promise<void>;
  dismissUpgradeNotice?(): Promise<void>;
  deleteUpgradeCopy?(name: string): Promise<void>;
  /** Desktop only: restart OpenPly (the promise never settles). */
  restartApp?(): Promise<void>;
  /** Desktop only: the text for a bug report, already without names, games and keys. */
  diagnosticsText?(): Promise<string>;
  /** Desktop only: show the log files in the file manager. */
  openLogFolder?(): Promise<void>;

  sealedLiveWarning(): Promise<SealedLiveWarning>;
  /** Registers the host for one browser (Firefox when omitted). `extensionId` is a second Chromium extension to allow. */
  installLinkHost(browser?: LinkBrowserId, extensionId?: string): Promise<LinkHostReport>;
  /** Removes one browser's registration (Firefox when omitted). */
  uninstallLinkHost(browser?: LinkBrowserId): Promise<LinkHostReport>;
  linkHostStatus(): Promise<LinkHostReport>;
  /** Starts the registered host the way the browser does and reports what it answered. */
  checkLinkHost(browser: LinkBrowserId): Promise<LinkCheckReport>;

  onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe>;
  onAnalysisPartial?(cb: (ev: AnalysisPartialEvent) => void): () => void;
  /** The queue itself changed: games added, started, finished or cancelled; paused or resumed. */
  onAnalysisQueue(handler: (snapshot: QueueSnapshot) => void): Promise<Unsubscribe>;
  /** Tell continuous open-game deepening which game (if any) is open in Review. */
  setReviewGame?(id: string | null): Promise<void>;
  /** Current status of continuous open-game deepening. */
  continuousStatus?(): Promise<ContinuousStatus>;
  /** Subscribe to continuous open-game deepening updates. */
  onContinuousAnalysis?(handler: (status: ContinuousStatus) => void): Promise<Unsubscribe>;
  onSyncProgress(handler: (progress: SyncProgress) => void): Promise<Unsubscribe>;
  onDeepLink(handler: (link: DeepLinkEvent) => void): Promise<Unsubscribe>;

  practiceLessons(): Promise<PracticeLesson[]>;
  practiceOverview(): Promise<PracticeOverview>;
  practiceTablebase(fen: string): Promise<TablebaseResponse>;
  practiceJudge(before: TablebaseResponse, uci: string, goal: PracticeGoal): Promise<PracticeMoveJudgement>;
  practiceBestDefence(before: TablebaseResponse): Promise<TablebaseMove | null>;
  practiceTablebaseEnabled(): Promise<boolean>;
  practiceSetTablebase(enabled: boolean): Promise<boolean>;
  practiceRecordLesson(lessonId: string, succeeded: boolean, plies: number): Promise<LessonProgress>;
  practiceMineRepertoire(name: string, color: Color, maxPlies: number): Promise<OpeningRepertoire>;
  practiceImportRepertoire(name: string, color: Color, pgn: string, maxPlies: number): Promise<OpeningRepertoire>;
  practiceRepertoires(): Promise<OpeningRepertoire[]>;
  practiceRenameRepertoire?(repertoireId: string, name: string): Promise<OpeningRepertoire>;
  practiceDeleteRepertoire?(repertoireId: string): Promise<boolean>;
  practiceAddRepertoireReply(input: RepertoireReply): Promise<void>;
  practiceOpeningStats(repertoireId: string, fen: string): Promise<RepertoireMoveStat[]>;
  practiceReviewMove(repertoireId: string, fen: string, uci: string, correct: boolean): Promise<ReviewSchedule>;
  practiceDueReviews(repertoireId: string): Promise<ReviewItem[]>;
  /** `opponent` when the player set the engine's strength; else the move is chosen by `rating`. */
  practiceChooseMove(fen: string, rating: number | null, seed: number, opponent?: EngineOpponent | null): Promise<PracticeMoveChoice>;
  /** The strength limits of the installed engine, which is started when it does not run yet. */
  practiceEngineStrength(): Promise<EngineStrength>;
  practiceFromGame(gameId: string, ply: number): Promise<PracticeGameInput>;
  practiceFinish(input: PracticeGameInput, evaluations: PositionEvaluation[]): Promise<PracticeMiniReview>;
  /** Predict human move probabilities at targetElo (800–2200), falling back to Stockfish softmax. */
  practicePredictHumanMoves?(fen: string, targetElo: number): Promise<HumanMovePrediction>;
  /** Evaluate a single user move asynchronously with Stockfish + openply-coach motifs/hints. */
  practiceCoachMove?(input: PracticeCoachMoveInput): Promise<PracticeCoachFeedback>;
  /** Pull missed wins (+3.0 or higher thrown away) with exact pre-ply clocks from the archive. */
  practiceConversionChallenges?(limit?: number): Promise<ConversionChallenge[]>;

  reviewThreat?(input: {
    gameId?: string | null;
    ply?: number | null;
    fenBefore: string;
    fenAfter: string;
    playedUci?: string | null;
    depth?: number;
  }): Promise<ThreatReport>;
  /** "Why not <move>?" with the local engine. Desktop command: `explain_candidate_move`. */
  explainCandidateMove?(input: ExplainCandidateInput): Promise<CandidateExplanation>;
  /** Opt-in grounded chat. Desktop command: `coach_ai_chat`; refused while Coach AI is off. */
  coachChat?(request: CoachChatRequest, progress?: (event: CoachProgressEvent) => void): Promise<CoachChatReply>;
  /** Discover the models a Coach AI server offers. Desktop command: `coach_ai_list_models`. */
  coachListModels?(request: CoachModelListRequest): Promise<CoachModelList>;
  /** Try a server and model; sends no chess data. Desktop command: `coach_ai_test_connection`. */
  coachTestConnection?(request: CoachConnectionTestRequest): Promise<CoachConnectionTest>;
  reviewTablebase?(fen: string, gameId?: string | null): Promise<ReviewTablebaseReport>;
  /** Record screenshot-derived positions before a handoff. Desktop command: `mark_local_only_positions`. */
  markLocalOnlyPositions?(fens: string[]): Promise<void>;
  /** Whether an archived game is screenshot-derived. Desktop command: `game_is_local_only`. */
  gameIsLocalOnly?(gameId: string): Promise<boolean>;
  /** Whether this position, reached in `gameId` if given, came from a screenshot. */
  positionIsLocalOnly?(fen: string, gameId?: string | null): Promise<boolean>;
  reviewFindPosition?(fen: string, currentGameId?: string | null, limit?: number): Promise<PositionLookupResult>;
  exportAnnotatedPgn?(options: ExportPgnOptions): Promise<AnnotatedPgnExport>;
  /**
   * Export the selected Library games as one PGN file. Desktop streams to a chosen path; the
   * browser preview builds the file and downloads it. `signal` aborts the export.
   */
  exportLibraryPgn?(
    request: LibraryPgnExportRequest,
    onProgress?: (done: number, total: number) => void,
    signal?: AbortSignal,
  ): Promise<LibraryPgnExportResult>;

  /** In-app updater (Releases and Branch modes). */
  updaterStatus?(): Promise<UpdaterStatus>;
  updaterCheckPrerequisites?(): Promise<BranchPrerequisites>;
  updaterListBranches?(): Promise<RemoteBranch[]>;
  updaterCheck?(mode?: UpdateMode, branch?: string): Promise<UpdateCheckResult>;
  updaterStart?(mode?: UpdateMode, branch?: string): Promise<UpdaterStatus>;
  updaterCancel?(): Promise<boolean>;
  updaterInstallAndRestart?(): Promise<void>;
  onUpdaterStatus?(handler: (status: UpdaterStatus) => void): Promise<Unsubscribe>;
  /** Archive vs the current grading rules: how many analysed games are graded under older ones. */
  gradingStatus?(): Promise<GradingStatus>;
  /** Regrade one batch, excluding `(game_id, profile_id)` failures from earlier batches. */
  regradeStaleGames?(limit: number, exclude: Array<[string, string]>): Promise<RegradeReport>;
  /** Remember the update notice for the current grading rules as seen. */
  dismissGradingNotice?(): Promise<void>;
}

export interface GradingReleaseNote {
  version: string;
  title: string;
  highlights: string[];
}

export interface GradingStatus {
  current_version: string;
  stale_count: number;
  /** Stale games whose own engine profile has saved evals and can be updated locally. */
  regradable_count: number;
  oldest_version: string | null;
  notes: GradingReleaseNote[];
  notice_seen: boolean;
}

export interface RegradeReport {
  updated: number;
  skipped: number;
  failed: number;
  /** Failed `(game_id, profile_id)` keys; pass them back as `exclude` on the next batch. */
  failed_keys: Array<[string, string]>;
  changed_plies: number;
  /** Net change in plies per move class, e.g. `{ brilliant: 12, good: -3 }`. */
  class_deltas: Record<string, number>;
  remaining: number;
}

export type UpdateInstallKind = 'nsis' | 'msi' | 'appimage' | 'deb' | 'dmg' | 'portable';

export interface UpdateBuildInfo {
  version: string;
  git_sha: string | null;
  git_short_sha: string | null;
  git_branch: string | null;
  git_commit_date: string | null;
  git_dirty: boolean;
  target_os: string;
  target_arch: string;
  install_kind: UpdateInstallKind;
}

export interface RemoteBranch {
  name: string;
  sha: string;
  short_sha: string;
}

export interface ToolStatus {
  name: string;
  available: boolean;
  version: string | null;
  path: string | null;
}

export interface BranchPrerequisites {
  ready: boolean;
  tools: ToolStatus[];
  missing: string[];
}

export type UpdateCheckStatus = 'up_to_date' | 'update_available' | 'no_releases' | 'asset_unavailable';

export interface ReleaseInfo {
  tag: string;
  version: string;
  name: string;
  published_at: string | null;
  html_url: string;
  body: string | null;
  prerelease: boolean;
  asset_name: string | null;
  asset_url: string | null;
  asset_size: number | null;
  checksum_url: string | null;
}

export interface BranchUpdateInfo {
  branch: string;
  remote_sha: string;
  remote_short_sha: string;
  commit_message: string | null;
  commit_date: string | null;
  commit_author: string | null;
  commit_url: string | null;
}

export interface UpdateCheckResult {
  channel?: UpdateChannel;
  hidden_prerelease?: string | null;
  mode: UpdateMode;
  checked_at_ms: number;
  status: UpdateCheckStatus;
  summary: string;
  release: ReleaseInfo | null;
  branch_info: BranchUpdateInfo | null;
}

export type UpdatePhase =
  | 'idle'
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'fetching'
  | 'installing_deps'
  | 'building_ui'
  | 'building_app'
  | 'ready_to_install'
  | 'launching'
  | 'cancelled'
  | 'failed';

export interface UpdateJobState {
  channel?: UpdateChannel;
  phase: UpdatePhase;
  mode: UpdateMode | null;
  target_label: string | null;
  step: string | null;
  downloaded_bytes: number;
  total_bytes: number;
  installer_path: string | null;
  installer_kind: UpdateInstallKind | null;
  logs: string[];
  error: string | null;
}

export interface UpdaterStatus {
  build: UpdateBuildInfo;
  repo: string;
  default_build_dir: string;
  effective_build_dir: string;
  last_check: UpdateCheckResult | null;
  job: UpdateJobState;
  prerequisites: BranchPrerequisites | null;
}

export interface ThreatLine {
  fen_start: string;
  ucis: string[];
  sans: string[];
  score: Score;
  arrows: Arrow[];
}

export interface ThreatReport {
  fen_before: string;
  fen_after: string;
  threat: ThreatLine | null;
  threat_note: string;
  punishment: ThreatLine | null;
  punishment_note: string;
  defence: ThreatLine | null;
  defence_supported: boolean;
  defence_note: string;
}

/** One move in a "Why not…?" card, scored from the mover's side (`review_tools::CandidateMoveFacts`). */
export interface CandidateMoveFacts {
  uci: string;
  san: string;
  score: Score | null;
  ep: number | null;
}

/**
 * Mirrors `review_tools::CandidateExplanation`: the local engine's verdict on any legal candidate,
 * built deterministically from engine lines and motifs. Never written by a language model.
 */
export interface CandidateExplanation {
  fen: string;
  fen_after: string;
  candidate: CandidateMoveFacts;
  best: CandidateMoveFacts | null;
  played: CandidateMoveFacts | null;
  is_best: boolean;
  is_played: boolean;
  ep_loss_vs_best: number | null;
  ep_delta_vs_played: number | null;
  class: MoveClass;
  motifs_created: string[];
  opponent_threats: string[];
  refutation_motifs: string[];
  /** The candidate followed by the engine's best play, from `fen`. */
  refutation: ThreatLine | null;
  note: CoachNote;
  depth: number;
  source: 'engine' | 'cache' | 'preview';
}

export interface ExplainCandidateInput {
  fen: string;
  playedUci?: string | null;
  candidateUci: string;
  depth?: number | null;
  gameId?: string | null;
  ply?: number | null;
}

/* ------------------------------------------------------------- Coach AI (opt-in) */

export type CoachAiProvider = 'off' | 'ollama' | 'openai';
export type CoachChatRole = 'user' | 'assistant';
export type MoveCheck = 'engine' | 'legal' | 'illegal' | 'unverifiable';

export interface CoachChatTurn {
  role: CoachChatRole;
  content: string;
  /** Answered by the built-in coach from the stored analysis; no model wrote it. */
  built_in?: boolean;
}

/** Mirrors `openply_coach::grounding::ReplySegment`. */
export type ReplySegment =
  | { kind: 'text'; text: string }
  | {
      kind: 'move';
      text: string;
      check: MoveCheck;
      san: string | null;
      uci: string | null;
      fen: string | null;
      line: string[];
      line_san: string[];
    };

export interface ValidatedReply {
  segments: ReplySegment[];
  engine_moves: number;
  legal_moves: number;
  illegal_moves: string[];
  unverifiable_moves: number;
}

/** What a question is about: one position, one reviewed game as a whole, or the archive. */
export type CoachChatScope = 'position' | 'game' | 'archive';

export interface CoachChatRequest {
  scope: CoachChatScope;
  /** `rewrite_note` words the move's built-in note in a richer way; refused unless switched on. */
  task?: 'ask' | 'rewrite_note';
  gameId?: string | null;
  ply?: number | null;
  fen?: string | null;
  insightsFilter?: InsightsFilterWire | null;
  history: CoachChatTurn[];
  /** The position is from a screenshot study: the backend asks only a model on this computer. */
  localOnly?: boolean;
  /** A finished training exercise at `fen`: its solution (UCI) may be discussed. */
  exercise?: { solution: string[]; solved: boolean } | null;
  /** The interface language, for text the user did not ask for in their own words. */
  language?: string | null;
  question: string;
  /** The model this chat box picked; absent = the configured default. */
  model?: string | null;
}

/** Mirrors `openply_coach::grounding::CoachSkill`: a part of the coach's guidance. */
export type CoachSkill = 'opening_theory' | 'middlegame_plans' | 'endgame_technique' | 'tactics' | 'game_review' | 'archive_patterns';

/** What the coach is doing while an answer is pending (`coach_ai::CoachProgress`). */
export type CoachProgressEvent =
  | { kind: 'skills'; skills: CoachSkill[] }
  /** The end of the model's reasoning so far; only some models share it. */
  | { kind: 'thinking'; text: string }
  | { kind: 'writing' };

export interface CoachModelListRequest {
  provider: 'ollama' | 'openai';
  /** The URL as typed in Settings; empty uses the saved one. */
  url?: string | null;
  /** A key typed in Settings, used for this request only; empty uses the saved key. */
  apiKey?: string | null;
}

export interface CoachModelList {
  provider: CoachAiProvider;
  models: string[];
}

/** Ask one model for one word, with the server as typed in Settings. */
export interface CoachConnectionTestRequest extends CoachModelListRequest {
  /** Absent: the configured default. */
  model?: string | null;
}

export interface CoachConnectionTest {
  model: string;
  elapsed_ms: number;
  /** Whether prompts stay on this computer with this server and model. */
  on_this_computer: boolean;
  /** It answered, but only without the chosen reasoning level. */
  reasoning_refused: boolean;
}

export interface CoachChatReply {
  reply: ValidatedReply;
  /** The grounded facts the model was given (`openply_coach::grounding::GroundingContext`). */
  context: { scope: CoachChatScope } & Record<string, unknown>;
  provider: CoachAiProvider;
  model: string;
  /** Archive answers: the games the answer names. */
  games?: { id: string; label: string }[];
}

export interface ReviewTablebaseMove {
  uci: string;
  san: string;
  outcome: 'win' | 'draw' | 'loss';
  raw_category: string;
  fifty_move_draw: boolean;
  zeroing: boolean;
  dtm: number | null;
  dtz: number | null;
  checkmate: boolean;
  stalemate: boolean;
  insufficient_material: boolean;
  plies_to_fifty: number;
}

export interface ReviewTablebaseReport {
  fen: string;
  eligible: boolean;
  piece_count: number;
  halfmove_clock: number;
  plies_to_fifty: number;
  reason: string | null;
  outcome: 'win' | 'draw' | 'loss' | string | null;
  raw_category: string | null;
  fifty_move_draw: boolean;
  dtm: number | null;
  dtz: number | null;
  moves: ReviewTablebaseMove[];
  network_enabled: boolean;
  requires_opt_in: boolean;
}

export interface PositionMatch {
  game_id: string;
  ply: number;
  white: string;
  black: string;
  user_color: Color | null;
  result: GameResult;
  started_at: number | null;
  opening: string | null;
  played_san: string | null;
  played_uci: string | null;
  is_current_game: boolean;
}

export interface PositionLookupResult {
  fen: string;
  normalized_epd: string;
  total_matches: number;
  matches: PositionMatch[];
  indexed_games?: number;
  total_games?: number;
  index_complete?: boolean;
}

export interface ExportVariationNode {
  uci: string;
  san: string;
  note?: string | null;
  children?: ExportVariationNode[];
}

export interface ExportVariation {
  ply: number;
  name?: string | null;
  moves: ExportVariationNode[];
}

export interface ExportNote {
  ply: number;
  text: string;
}

export interface ExportPgnOptions {
  game_id: string;
  include_grades: boolean;
  selected_classes: string[];
  include_evals: boolean;
  include_clocks: boolean;
  include_coach_notes: boolean;
  variations: ExportVariation[];
  notes: ExportNote[];
}

/** The global annotated-PGN options a batch export shares with the single-game export. */
export interface LibraryPgnExportOptions {
  include_grades: boolean;
  selected_classes: string[];
  include_evals: boolean;
  include_clocks: boolean;
  include_coach_notes: boolean;
}

export interface LibraryPgnExportRequest {
  ids: string[];
  options: LibraryPgnExportOptions;
  filename: string;
}

export interface LibraryPgnExportFailure {
  game_id: string;
  error: string;
}

export interface LibraryPgnExportResult {
  exported: number;
  /** How many exported games were not analysed and went in as plain PGN. */
  plain: number;
  failed: LibraryPgnExportFailure[];
  /** Cancelled: no file was written. */
  cancelled: boolean;
}

export interface AnnotatedPgnExport {
  pgn: string;
  verified: boolean;
  reimported_plies: number;
  warning: string | null;
}

export type PracticeGoal = { kind: 'win' | 'draw' } | { kind: 'mate_in'; moves: number };

export interface PracticeLesson {
  id: string;
  category: string;
  title: string;
  fen: string;
  goal: PracticeGoal;
  lesson: string;
  success_check: string;
}

export interface LessonProgress {
  lesson_id: string;
  attempts: number;
  completions: number;
  best_result: string | null;
  current_streak: number;
  best_streak: number;
  last_played_at: number;
  last_completed_at: number | null;
}

export interface PracticeCategoryMastery {
  category: string;
  lessons: number;
  completed: number;
  attempts: number;
  completions: number;
  mastery: number;
}

export interface PracticeOverview {
  progress: LessonProgress[];
  categories: PracticeCategoryMastery[];
  current_streak: number;
}

export interface TablebaseMove {
  uci: string;
  san: string;
  category: string;
  dtm: number | null;
  dtz: number | null;
  checkmate: boolean;
  zeroing?: boolean;
  stalemate?: boolean;
  insufficient_material?: boolean;
}

export interface TablebaseResponse {
  category: string;
  dtm: number | null;
  dtz: number | null;
  checkmate: boolean;
  stalemate: boolean;
  insufficient_material: boolean;
  moves: TablebaseMove[];
}

export interface PracticeMoveJudgement {
  uci: string;
  san: string;
  keeps_result: boolean;
  best_uci: string | null;
  best_san: string | null;
  drawing_move: string | null;
  dtm_cost: number | null;
  dtz_cost: number | null;
  feedback: string;
}

/** A Stockfish opponent whose strength and thinking the player set. */
export interface EngineOpponent {
  strength: { kind: 'elo' | 'skill'; value: number } | { kind: 'full' };
  thinking: { kind: 'depth' | 'time_ms'; value: number };
}

/** Lowest and highest value of each strength limit the engine offers, or null without that option. */
export interface EngineStrength {
  elo: [number, number] | null;
  skill: [number, number] | null;
}

export interface PracticeMoveChoice {
  uci: string;
  probabilities: number[];
}

export interface RepertoireReply {
  repertoire_id: string;
  fen_before: string;
  deviation_ply: number;
  played_uci: string;
  reply_uci: string;
}

export interface RepertoireMoveStat {
  uci: string;
  san: string;
  games: number;
  wins: number;
  draws: number;
  losses: number;
  book_weight: number;
}

export interface RepertoirePosition {
  fen: string;
  moves: RepertoireMoveStat[];
}

export interface OpeningRepertoire {
  id: string;
  name: string;
  color: Color;
  source: string;
  max_plies: number;
  updated_at: number;
  positions: RepertoirePosition[];
  initial_fen?: string;
}

export interface ReviewSchedule {
  due_at: number;
  interval_days: number;
  ease: number;
  repetitions: number;
  lapses: number;
}

export interface ReviewItem {
  fen: string;
  uci: string;
  schedule: ReviewSchedule;
}

export type HumanPolicySource = 'maia_onnx' | 'mock_policy' | 'engine_fallback';

export interface HumanMoveProb {
  uci: string;
  san: string;
  probability: number;
}

export interface HumanMovePrediction {
  fen: string;
  target_elo: number;
  moves: HumanMoveProb[];
  win_probability: number | null;
  source: HumanPolicySource;
}

export interface PracticeCoachMoveInput {
  fenBefore: string;
  uci: string;
  userColor: Color;
  beforeEval?: PositionEvaluation | null;
}

export interface PracticeCoachFeedback {
  class: MoveClass;
  is_nudge: boolean;
  ep_loss: number;
  best_uci: string | null;
  best_san: string | null;
  note: CoachNote | null;
  before_eval: PositionEvaluation;
  after_eval: PositionEvaluation;
}

export interface ConversionChallenge {
  id: string;
  game_id: string;
  /** 1-based ply of the fatal blunder; practice starts immediately before this ply. */
  ply: number;
  fen: string;
  user_color: Color;
  played_san: string;
  best_uci: string | null;
  eval_before: string;
  eval_after: string;
  cp_before: number;
  white_clock_ms: number | null;
  black_clock_ms: number | null;
  increment_ms: number;
  time_control_raw: string;
  opponent_rating: number | null;
  label: string;
  short_label?: string | null;
  started_at: number | null;
  recovered: boolean;
  origin: GameOrigin;
}

export interface PracticeGameInput {
  initial_fen: string;
  user_color: Color;
  result: GameResult;
  started_at: number;
  moves: MoveRecord[];
  origin?: GameOrigin | null;
  time_control?: Game['time_control'] | null;
  opponent_name?: string | null;
  opponent_rating?: number | null;
}

export interface PracticeMistake {
  ply: number;
  san: string;
  class: MoveClass;
  best_uci: string | null;
}

export interface PracticeMiniReview {
  game_id: string;
  accuracy: number | null;
  mistakes: PracticeMistake[];
  analysis: GameAnalysis;
}

export type { Game, ReviewSettings };
