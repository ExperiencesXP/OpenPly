import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type {
  Color,
  Game,
  GameAnalysis,
  GameResult,
  MoveClass,
  MoveRecord,
  Player,
  PositionEvaluation,
  ReviewSettings,
  Speed,
} from './types';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate,
} from './puzzleTypes';
import type { ReviewSource } from './source';

/**
 * App-level wire types: the library, import, accounts, analysis queue, engine, Ply Link host and
 * deep links. They mirror the serde JSON of apps/openply/src-tauri (commands.rs, queue.rs,
 * deeplink.rs); field names are snake_case except the events, which are camelCase on the wire.
 */

export type Platform = 'chesscom' | 'lichess' | 'otb' | 'unknown';

/** Platforms an account can be linked for. */
export type AccountPlatform = 'chesscom' | 'lichess';

export const PLATFORM_LABEL: Readonly<Record<string, string>> = {
  chesscom: 'chess.com',
  lichess: 'Lichess',
  otb: 'Over the board',
  unknown: 'Other',
};

export type GameSort = 'newest_first' | 'oldest_first' | 'accuracy_first' | 'rating_first';

/** `openply_core::archive::GameQuery`. Every filter is optional and they combine with AND. */
export interface GameQuery {
  platform?: Platform | null;
  speed?: Speed | null;
  user_color?: Color | null;
  result?: GameResult | null;
  player?: string | null;
  opening_eco?: string | null;
  tag?: string | null;
  favourite_only?: boolean;
  analysed_only?: boolean;
  started_after?: number | null;
  started_before?: number | null;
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
  time_control_raw?: string | null;
  opening?: { eco: string | null; name: string } | null;
  favourite?: boolean;
  analysis_depth?: number | null;
  ply_count?: number;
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
  status: AnalysisPhase;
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

export interface EngineStatus {
  path: string | null;
  name: string | null;
  running: boolean;
  candidates: EngineCandidate[];
  threads: number;
  hash_mb: number;
  queued: number;
  active: string | null;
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
}

export interface ImportOutcome {
  parsed: number;
  inserted: number;
  updated: number;
  duplicates: number;
  errors: string[];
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

export interface LinkHostReport {
  installed: boolean;
  host: string;
  manifest_path: string;
  registry_key: string | null;
}

export type RequestOutcome = 'queued' | 'already_queued' | 'already_running';

export type Unsubscribe = () => void;

/** Everything the desktop shell does, on top of the review reads. */
export interface AppSource extends ReviewSource {
  /** `tauri` inside the desktop app, `preview` for the browser build with fixture data. */
  readonly kind: 'tauri' | 'preview';

  listLibrary(query: GameQuery): Promise<LibraryRow[]>;
  /** Needs the `set_favourite` command; rejects when the backend does not have it yet. */
  setFavourite(id: string, favourite: boolean): Promise<void>;

  importPgn(text: string, platformHint?: Platform | null): Promise<ImportOutcome>;
  listAccounts(): Promise<Account[]>;
  addAccount(platform: AccountPlatform, username: string): Promise<Account>;
  removeAccount(platform: string, username: string): Promise<void>;
  syncAccount(platform: AccountPlatform, username: string): Promise<SyncOutcome>;

  /** The insights report (claims, focus list, trend series) for the archive owner's games. Desktop command: `get_insights`. */
  getInsights(filter: InsightsFilterWire): Promise<InsightsReport>;

  /** Local-first puzzle training. Desktop commands mirror these method names in snake_case. */
  puzzleCounts(): Promise<PuzzleCounts>;
  listPuzzles(query: PuzzleQuery): Promise<Puzzle[]>;
  dailyPuzzle(date: string): Promise<Puzzle | null>;
  generatePuzzles(includeOpponent: boolean): Promise<PuzzleGeneration>;
  recordPuzzleAttempt(puzzleId: string, solved: boolean, mode: string): Promise<AttemptOutcome>;
  puzzleStats(): Promise<PuzzleStats>;
  puzzleHistory(limit: number): Promise<AttemptRecord[]>;
  puzzleThemeRates(): Promise<ThemeSolveRate[]>;
  removePuzzleDatabase(): Promise<number>;
  lichessPuzzleInfo(): Promise<LichessPuzzleInfo>;
  downloadPuzzleDatabase(): Promise<PuzzleImportReport>;
  puzzleDownloadStatus(): Promise<PuzzleDownloadStatus>;
  cancelPuzzleDownload(): Promise<boolean>;

  requestAnalysis(id: string): Promise<RequestOutcome>;
  cancelAnalysis(id: string): Promise<boolean>;
  engineStatus(): Promise<EngineStatus>;

  sealedLiveWarning(): Promise<SealedLiveWarning>;
  installLinkHost(): Promise<LinkHostReport>;
  uninstallLinkHost(): Promise<LinkHostReport>;
  linkHostStatus(): Promise<LinkHostReport>;

  onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe>;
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
  practiceOpeningStats(repertoireId: string, fen: string): Promise<RepertoireMoveStat[]>;
  practiceReviewMove(repertoireId: string, fen: string, uci: string, correct: boolean): Promise<ReviewSchedule>;
  practiceDueReviews(repertoireId: string): Promise<ReviewItem[]>;
  practiceChooseMove(fen: string, rating: number | null, seed: number): Promise<PracticeMoveChoice>;
  practiceFromGame(gameId: string, ply: number): Promise<PracticeGameInput>;
  practiceFinish(input: PracticeGameInput, evaluations: PositionEvaluation[]): Promise<PracticeMiniReview>;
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

export interface PracticeMoveChoice {
  uci: string;
  probabilities: number[];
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

export interface PracticeGameInput {
  initial_fen: string;
  user_color: Color;
  result: GameResult;
  started_at: number;
  moves: MoveRecord[];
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
