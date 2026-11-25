import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type { AnalysisDepth, Color, Game, GameResult, Player, ReviewSettings, Speed } from './types';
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
  queued: QueueEntry[];
  queuedCount: number;
  /** Measured milliseconds per searched position at each rung; null until that rung was timed. */
  msPerPosition: (number | null)[];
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
  | { kind: 'insights' };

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
  /** Most threads the Threads setting accepts here (every core but one). */
  max_threads?: number;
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

  /** `target` = how deep to go; without it the depth chosen in the settings, never more. */
  requestAnalysis(id: string, target?: AnalysisDepth): Promise<RequestOutcome>;
  /** Many games in one round trip; the queue still runs them one at a time, in order. */
  requestAnalysisBatch(ids: string[], target?: AnalysisDepth): Promise<BatchReport>;
  cancelAnalysis(id: string): Promise<boolean>;
  /** Stop the running game and clear the queue. Resolves with how many games were stopped. */
  cancelAllAnalysis(): Promise<number>;
  pauseAnalysis(): Promise<void>;
  resumeAnalysis(): Promise<void>;
  analysisQueue(): Promise<QueueSnapshot>;
  engineStatus(): Promise<EngineStatus>;

  sealedLiveWarning(): Promise<SealedLiveWarning>;
  installLinkHost(): Promise<LinkHostReport>;
  uninstallLinkHost(): Promise<LinkHostReport>;
  linkHostStatus(): Promise<LinkHostReport>;

  onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe>;
  /** The queue itself changed: games added, started, finished or cancelled; paused or resumed. */
  onAnalysisQueue(handler: (snapshot: QueueSnapshot) => void): Promise<Unsubscribe>;
  onSyncProgress(handler: (progress: SyncProgress) => void): Promise<Unsubscribe>;
  onDeepLink(handler: (link: DeepLinkEvent) => void): Promise<Unsubscribe>;
}

export type { Game, ReviewSettings };
