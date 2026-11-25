import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate,
} from './puzzleTypes';
import type { Color, Game, GameResult, Player, ReviewSettings, Speed } from './types';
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
}

export type { Game, ReviewSettings };
