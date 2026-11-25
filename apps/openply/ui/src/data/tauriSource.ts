import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  Account,
  AccountPlatform,
  AnalysisProgress,
  AppSource,
  DeepLinkEvent,
  EngineStatus,
  GameQuery,
  ImportOutcome,
  LibraryRow,
  LinkHostReport,
  Platform,
  RequestOutcome,
  SealedLiveWarning,
  SyncOutcome,
  SyncProgress,
  Unsubscribe,
} from './appTypes';
import { withBookExplanations } from './coachGen';
import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate,
} from './puzzleTypes';
import type { SetSettingsOptions } from './source';
import type { CoachNote, Game, GameAnalysis, PositionEvaluation, ReviewBundle, ReviewSettings, Span } from './types';

/**
 * The desktop `AppSource`: every method is one Tauri command whose JSON is the Rust serde shape of
 * `./types.ts` / `./appTypes.ts`, so nothing is transformed here. Command arguments are snake_case.
 */

/** True inside the Tauri webview, false in a plain browser. */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** The wire form of a query: `GameQuery` has non-optional booleans, so every key is explicit. */
export function wireQuery(query: GameQuery): Required<GameQuery> {
  return {
    platform: query.platform ?? null,
    speed: query.speed ?? null,
    user_color: query.user_color ?? null,
    result: query.result ?? null,
    player: query.player?.trim() ? query.player.trim() : null,
    opening_eco: query.opening_eco?.trim() ? query.opening_eco.trim() : null,
    tag: query.tag ?? null,
    favourite_only: query.favourite_only ?? false,
    analysed_only: query.analysed_only ?? false,
    started_after: query.started_after ?? null,
    started_before: query.started_before ?? null,
    sort: query.sort ?? null,
    limit: query.limit ?? null,
    offset: query.offset ?? null,
  };
}

/** Tauri rejects with the `AppError` string; make sure callers always get an `Error`. */
function fail(error: unknown): Error {
  if (error instanceof Error) return error;
  return new Error(typeof error === 'string' ? error : JSON.stringify(error));
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw fail(error);
  }
}

export class TauriSource implements AppSource {
  readonly kind = 'tauri' as const;

  async listGames(): Promise<{ id: string; title: string; subtitle: string }[]> {
    const rows = await call<LibraryRow[]>('list_games', { query: wireQuery({ limit: 200 }) });
    return rows.map((row) => ({ id: row.id, title: row.title, subtitle: row.subtitle }));
  }

  listLibrary(query: GameQuery): Promise<LibraryRow[]> {
    return call<LibraryRow[]>('list_games', { query: wireQuery(query) });
  }

  getGame(id: string): Promise<Game> {
    return call<Game>('get_game', { id });
  }

  getAnalysis(id: string): Promise<GameAnalysis> {
    return call<GameAnalysis>('get_analysis', { id });
  }

  async getCoachNotes(id: string): Promise<CoachNote[]> {
    return (await this.getBundle(id)).coach;
  }

  getSummaryLine(id: string): Promise<Span[]> {
    return call<Span[]>('get_summary_line', { id });
  }

  async getBundle(id: string): Promise<ReviewBundle> {
    return withBookExplanations(await call<ReviewBundle>('get_bundle', { id }));
  }

  analysePosition(fen: string, depth: number): Promise<PositionEvaluation> {
    return call<PositionEvaluation>('analyse_position', { fen, depth });
  }

  getSettings(): Promise<ReviewSettings> {
    return call<ReviewSettings>('get_settings');
  }

  setSettings(settings: ReviewSettings, options: SetSettingsOptions = {}): Promise<ReviewSettings> {
    return call<ReviewSettings>('set_settings', {
      settings,
      acknowledged_warning: options.acknowledgedWarning ?? null,
    });
  }

  /** Needs `set_favourite(id: String, favourite: bool) -> ()` in the shell (not there yet). */
  async setFavourite(id: string, favourite: boolean): Promise<void> {
    await call<void>('set_favourite', { id, favourite });
  }

  importPgn(text: string, platformHint?: Platform | null): Promise<ImportOutcome> {
    return call<ImportOutcome>('import_pgn', { text, platform_hint: platformHint ?? null });
  }

  syncAccount(platform: AccountPlatform, username: string): Promise<SyncOutcome> {
    return call<SyncOutcome>('sync_account', { platform, username });
  }

  listAccounts(): Promise<Account[]> {
    return call<Account[]>('list_accounts');
  }

  addAccount(platform: AccountPlatform, username: string): Promise<Account> {
    return call<Account>('add_account', { platform, username });
  }

  async removeAccount(platform: string, username: string): Promise<void> {
    await call<void>('remove_account', { platform, username });
  }

  getInsights(filter: InsightsFilterWire): Promise<InsightsReport> {
    return call<InsightsReport>('get_insights', { filter });
  }

  puzzleCounts(): Promise<PuzzleCounts> {
    return call<PuzzleCounts>('puzzle_counts');
  }

  listPuzzles(query: PuzzleQuery): Promise<Puzzle[]> {
    return call<Puzzle[]>('list_puzzles', { query });
  }

  dailyPuzzle(date: string): Promise<Puzzle | null> {
    return call<Puzzle | null>('daily_puzzle', { date });
  }

  generatePuzzles(includeOpponent: boolean): Promise<PuzzleGeneration> {
    return call<PuzzleGeneration>('generate_puzzles', { include_opponent: includeOpponent });
  }

  recordPuzzleAttempt(puzzleId: string, solved: boolean, mode: string): Promise<AttemptOutcome> {
    return call<AttemptOutcome>('record_puzzle_attempt', { puzzle_id: puzzleId, solved, mode });
  }

  puzzleStats(): Promise<PuzzleStats> {
    return call<PuzzleStats>('puzzle_stats');
  }

  puzzleHistory(limit: number): Promise<AttemptRecord[]> {
    return call<AttemptRecord[]>('puzzle_history', { limit });
  }

  puzzleThemeRates(): Promise<ThemeSolveRate[]> {
    return call<ThemeSolveRate[]>('puzzle_theme_rates');
  }

  removePuzzleDatabase(): Promise<number> {
    return call<number>('remove_puzzle_database');
  }

  lichessPuzzleInfo(): Promise<LichessPuzzleInfo> {
    return call<LichessPuzzleInfo>('lichess_puzzle_info');
  }

  downloadPuzzleDatabase(): Promise<PuzzleImportReport> {
    return call<PuzzleImportReport>('download_puzzle_database');
  }

  puzzleDownloadStatus(): Promise<PuzzleDownloadStatus> {
    return call<PuzzleDownloadStatus>('puzzle_download_status');
  }

  cancelPuzzleDownload(): Promise<boolean> {
    return call<boolean>('cancel_puzzle_download');
  }

  requestAnalysis(id: string): Promise<RequestOutcome> {
    return call<RequestOutcome>('request_analysis', { id });
  }

  cancelAnalysis(id: string): Promise<boolean> {
    return call<boolean>('cancel_analysis', { id });
  }

  engineStatus(): Promise<EngineStatus> {
    return call<EngineStatus>('engine_status');
  }

  sealedLiveWarning(): Promise<SealedLiveWarning> {
    return call<SealedLiveWarning>('get_sealed_live_warning');
  }

  /** Explicit user action only: registers the Ply Link native-messaging host. */
  installLinkHost(): Promise<LinkHostReport> {
    return call<LinkHostReport>('install_link_host');
  }

  uninstallLinkHost(): Promise<LinkHostReport> {
    return call<LinkHostReport>('uninstall_link_host');
  }

  linkHostStatus(): Promise<LinkHostReport> {
    return call<LinkHostReport>('link_host_status');
  }

  async onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe> {
    return listen<AnalysisProgress>('analysis-progress', (event) => handler(event.payload));
  }

  async onSyncProgress(handler: (progress: SyncProgress) => void): Promise<Unsubscribe> {
    return listen<SyncProgress>('sync-progress', (event) => handler(event.payload));
  }

  async onDeepLink(handler: (link: DeepLinkEvent) => void): Promise<Unsubscribe> {
    return listen<DeepLinkEvent>('deep-link', (event) => handler(event.payload));
  }
}
