import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { ReviewSource } from './source';
import type { CoachNote, Game, GameAnalysis, ReviewBundle, ReviewSettings, Span } from './types';

/**
 * The desktop implementation of `ReviewSource`: every method is one Tauri command whose JSON is the
 * Rust serde shape of `./types.ts`, so nothing is transformed here.
 *
 * The shell-only calls (analysis queue, engine, accounts, Ply Link host, sealed live) are extra
 * methods on this class rather than additions to `ReviewSource`, so `FixtureSource` stays a valid
 * browser stand-in. Command arguments are snake_case, matching the wire types.
 */

/** A row of the game list; the UI only uses id/title/subtitle. */
export interface GameListItem {
  id: string;
  title: string;
  subtitle: string;
  platform: string;
  result: string;
  speed: string | null;
  started_at: number | null;
  accuracy: number | null;
  analysed: boolean;
}

export type AnalysisPhase = 'queued' | 'running' | 'partial' | 'complete' | 'cancelled' | 'failed';

/** Payload of the `analysis-progress` event. */
export interface AnalysisProgress {
  gameId: string;
  pass: number;
  /** Position index inside the pass; absent on pass-level events. */
  index?: number;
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
  | { kind: 'insights' };

export type DeepLinkEvent = DeepLinkRoute & { url: string };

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

export interface LinkHostReport {
  installed: boolean;
  host: string;
  manifest_path: string;
  registry_key: string | null;
}

/** Shell-only settings the desktop source passes through untouched. */
export interface ShellSettings {
  engine_path?: string | null;
  engine_depths?: { fast: number; deep: number; maximum: number } | null;
  /** Off by default; turning it on needs `acknowledged_warning: true`. */
  sealed_live?: boolean | null;
}

export type SettingsPayload = ReviewSettings & ShellSettings;

export interface SetSettingsOptions {
  /** Required to turn `sealed_live` on from off (docs/review-spec.md section 8). */
  acknowledgedWarning?: boolean;
}

/** True inside the Tauri webview, false in a plain browser. */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** The desktop `ReviewSource`. */
export class TauriSource implements ReviewSource {
  async listGames(): Promise<{ id: string; title: string; subtitle: string }[]> {
    const rows = await invoke<GameListItem[]>('list_games', { query: null });
    return rows.map((row) => ({ id: row.id, title: row.title, subtitle: row.subtitle }));
  }

  async getGame(id: string): Promise<Game> {
    return invoke<Game>('get_game', { id });
  }

  async getAnalysis(id: string): Promise<GameAnalysis> {
    return invoke<GameAnalysis>('get_analysis', { id });
  }

  async getCoachNotes(id: string): Promise<CoachNote[]> {
    return invoke<CoachNote[]>('get_coach_notes', { id });
  }

  async getSummaryLine(id: string): Promise<Span[]> {
    return invoke<Span[]>('get_summary_line', { id });
  }

  async getBundle(id: string): Promise<ReviewBundle> {
    return invoke<ReviewBundle>('get_bundle', { id });
  }

  async getSettings(): Promise<ReviewSettings> {
    return invoke<SettingsPayload>('get_settings');
  }

  async setSettings(settings: ReviewSettings, options: SetSettingsOptions = {}): Promise<void> {
    await invoke<SettingsPayload>('set_settings', {
      settings,
      acknowledged_warning: options.acknowledgedWarning ?? null,
    });
  }

  /* ------------------------------------------------------------ shell-only surface */

  /** Import PGN text; one bad game does not stop the rest. */
  async importPgn(text: string, platformHint?: string): Promise<ImportOutcome> {
    return invoke<ImportOutcome>('import_pgn', { text, platform_hint: platformHint ?? null });
  }

  async syncAccount(platform: string, username: string): Promise<SyncOutcome> {
    return invoke<SyncOutcome>('sync_account', { platform, username });
  }

  async listAccounts(): Promise<Account[]> {
    return invoke<Account[]>('list_accounts');
  }

  async addAccount(platform: string, username: string): Promise<Account> {
    return invoke<Account>('add_account', { platform, username });
  }

  async removeAccount(platform: string, username: string): Promise<void> {
    await invoke('remove_account', { platform, username });
  }

  /** Queue a game for analysis; resolves with the queue's answer for that id. */
  async requestAnalysis(id: string): Promise<'queued' | 'already_queued' | 'already_running'> {
    return invoke('request_analysis', { id });
  }

  async cancelAnalysis(id: string): Promise<boolean> {
    return invoke<boolean>('cancel_analysis', { id });
  }

  async engineStatus(): Promise<EngineStatus> {
    return invoke<EngineStatus>('engine_status');
  }

  /** The sealed-live policy text and the current state of the toggle. */
  async sealedLiveWarning(): Promise<SealedLiveWarning> {
    return invoke<SealedLiveWarning>('get_sealed_live_warning');
  }

  /** Explicit user action only: registers the Ply Link native-messaging host. */
  async installLinkHost(): Promise<LinkHostReport> {
    return invoke<LinkHostReport>('install_link_host');
  }

  async uninstallLinkHost(): Promise<LinkHostReport> {
    return invoke<LinkHostReport>('uninstall_link_host');
  }
}

/** Live analysis progress (`{gameId, pass, total, depth, status}`), one unlisten per subscriber. */
export function subscribeAnalysisProgress(
  handler: (progress: AnalysisProgress) => void,
): Promise<UnlistenFn> {
  return listen<AnalysisProgress>('analysis-progress', (event) => handler(event.payload));
}

/** `openply://` routes the shell received, already validated. */
export function subscribeDeepLink(handler: (link: DeepLinkEvent) => void): Promise<UnlistenFn> {
  return listen<DeepLinkEvent>('deep-link', (event) => handler(event.payload));
}
