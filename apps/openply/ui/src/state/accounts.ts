import { flushDecisionJournal, forgetDecisionEntriesOfGames } from '../data/decisionJournal';
import { flushReviewBookmarks, forgetReviewBookmarksOfGames } from '../data/reviewBookmarks';
import type { Account, AccountGameCounts, AccountPlatform, AppSource, RemoveGames, SyncOutcome, SyncProgress, Unsubscribe } from '../data/appTypes';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { AUTO_SYNC_TICK_MS, isAutoSyncDue } from '../logic/autoSync';

export interface SyncState {
  platform: string;
  username: string;
  startedAt: number;
  fetched: number;
  inserted: number;
  /** Started by the auto-sync schedule rather than by the user. */
  auto?: boolean;
}

export interface AccountsState {
  loaded: boolean;
  error: string | null;
  accounts: Account[];
  /** Accounts being synced right now (several can run; each is keyed by platform + name). */
  syncing: SyncState[];
  /** Last finished sync per account key, shown until the next one starts. */
  results: Record<string, { outcome: SyncOutcome } | { error: string }>;
}

export const accountKey = (platform: string, username: string): string => `${platform}:${username.toLowerCase()}`;

type Listener = (s: AccountsState) => void;

/** Linked accounts and their syncs, shared by the Import and Settings screens and the library. */
export class AccountsModel {
  state: AccountsState = { loaded: false, error: null, accounts: [], syncing: [], results: {} };
  private readonly listeners = new Set<Listener>();
  /** Called after any sync that stored games, so the library can reload. */
  onGamesChanged: (() => void) | null = null;
  /** Called when linked-owner identity changes and owner-derived queries must rerun. */
  onOwnershipChanged: (() => void) | null = null;
  /** Games left the library together with their account. */
  onGamesRemoved: ((ids: string[]) => void) | null = null;

  /** Last automatic attempt per account key, so a failing sync is retried an interval later. */
  private readonly autoAttempts = new Map<string, number>();
  private autoTimer: ReturnType<typeof setInterval> | null = null;
  private autoRun: Promise<void> | null = null;
  private autoStarted = false;
  /** Accounts being removed: a sync now would store their games again. */
  private readonly removing = new Set<string>();
  private unlisten: Unsubscribe | null = null;
  private disposed = false;

  constructor(
    private readonly source: Pick<AppSource, 'listAccounts' | 'addAccount' | 'setAccountOwner' | 'setAccountAutoSync' | 'accountGameCounts' | 'removeAccount' | 'syncAccount' | 'onSyncProgress'>,
    private readonly opts: { autoSync?: boolean; now?: () => number } = {},
  ) {
    void this.source.onSyncProgress((progress) => this.onProgress(progress)).then((off) => {
      if (this.disposed) off();
      else this.unlisten = off;
    });
  }

  dispose(): void {
    this.disposed = true;
    this.unlisten?.();
    this.unlisten = null;
    this.stopAutoSync();
    this.listeners.clear();
  }

  private now(): number {
    return this.opts.now?.() ?? Date.now();
  }

  private onProgress(progress: SyncProgress): void {
    const key = accountKey(progress.platform, progress.username);
    if (!this.state.syncing.some((sync) => accountKey(sync.platform, sync.username) === key)) return;
    this.set({
      syncing: this.state.syncing.map((sync) =>
        accountKey(sync.platform, sync.username) === key
          ? { ...sync, fetched: progress.fetched, inserted: progress.inserted }
          : sync),
    });
  }

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private set(patch: Partial<AccountsState>): void {
    this.state = { ...this.state, ...patch };
    for (const l of this.listeners) l(this.state);
  }

  names(): Set<string> {
    return new Set(this.state.accounts.filter((a) => a.is_owner).map((a) => a.username.toLowerCase()));
  }

  async refresh(): Promise<void> {
    try {
      this.set({ accounts: await this.source.listAccounts(), loaded: true, error: null });
    } catch (e) {
      this.set({ loaded: true, error: message(e) });
      return;
    }
    // The first read of the accounts is the app starting: catch up the auto-sync accounts, then
    // keep checking. Tests and other hosts opt out with `autoSync: false`.
    if (!this.disposed && !this.autoStarted && (this.opts.autoSync ?? typeof window !== 'undefined')) {
      this.autoStarted = true;
      void this.runAutoSync(true);
      this.autoTimer = setInterval(() => void this.runAutoSync(false), AUTO_SYNC_TICK_MS);
    }
  }

  /** Stop the auto-sync schedule (tests, teardown). */
  stopAutoSync(): void {
    if (this.autoTimer != null) clearInterval(this.autoTimer);
    this.autoTimer = null;
  }

  /**
   * Sync every auto-sync account that is due, one after another (gentle on the platforms' APIs).
   * `startup` is the app start: an account is synced then unless it was synced moments ago.
   */
  runAutoSync(startup = false): Promise<void> {
    if (this.autoRun) return this.autoRun;
    // `.finally` runs after the assignment even when nothing is due and the pass ends at once.
    const run = this.autoSyncPass(startup).finally(() => {
      if (this.autoRun === run) this.autoRun = null;
    });
    this.autoRun = run;
    return run;
  }

  private async autoSyncPass(startup: boolean): Promise<void> {
    const now = this.now();
    const due = this.state.accounts.filter((a) => {
      const key = accountKey(a.platform, a.username);
      return isAutoSyncDue(a, now, { startup, lastAttemptAt: this.autoAttempts.get(key) ?? null }) && !this.isSyncing(a.platform, a.username);
    });
    for (const a of due) {
      if (this.disposed) return;
      // Still linked and still on: the list may have changed while an earlier sync ran.
      const key = accountKey(a.platform, a.username);
      const current = this.state.accounts.find((x) => accountKey(x.platform, x.username) === key);
      if (!current?.auto_sync_minutes) continue;
      this.autoAttempts.set(key, this.now());
      await this.sync(a.platform as AccountPlatform, a.username, true);
    }
  }

  /** Turn automatic syncing on (every `minutes`) or off (null). Turning it on syncs when due. */
  async setAutoSync(platform: AccountPlatform, username: string, minutes: number | null): Promise<void> {
    await this.source.setAccountAutoSync(platform, username, minutes);
    this.autoAttempts.delete(accountKey(platform, username));
    await this.refresh();
    if (minutes != null && this.autoStarted) await this.runAutoSync(false);
  }

  /** Link an account (and sync it right away unless told otherwise). */
  async link(platform: AccountPlatform, username: string, sync = true): Promise<void> {
    await this.source.addAccount(platform, username);
    await this.refresh();
    this.onOwnershipChanged?.();
    if (sync) await this.sync(platform, username.trim());
  }

  async setOwner(platform: AccountPlatform, username: string, isOwner: boolean): Promise<void> {
    await this.source.setAccountOwner(platform, username, isOwner);
    await this.refresh();
    this.onOwnershipChanged?.();
  }

  gameCounts(platform: string, username: string): Promise<AccountGameCounts> {
    return this.source.accountGameCounts(platform, username);
  }

  /** Unlink an account, with the games the user chose. Returns how many games went with it. */
  async remove(platform: string, username: string, games: RemoveGames = 'none'): Promise<number> {
    const key = accountKey(platform, username);
    // A running sync would put the removed games back, without their account.
    if (this.isSyncing(platform, username)) throw new Error(tr('accounts.removal.syncing', { username }));
    this.removing.add(key);
    let removed: string[];
    try {
      // A save still on its way could reach the archive after the delete and bring notes back.
      if (games !== 'none') await Promise.all([flushReviewBookmarks(), flushDecisionJournal()]);
      removed = await this.source.removeAccount(platform, username, games);
    } catch (error) {
      // Some of the games may be gone already; the lists must not go on showing them.
      if (games !== 'none') this.onGamesChanged?.();
      throw error;
    } finally {
      this.removing.delete(key);
    }
    if (removed.length > 0) {
      await Promise.all([forgetReviewBookmarksOfGames(removed), forgetDecisionEntriesOfGames(removed)]);
    }
    const results = { ...this.state.results };
    delete results[key];
    this.autoAttempts.delete(key);
    this.set({ results });
    await this.refresh();
    this.onOwnershipChanged?.();
    if (removed.length > 0) this.onGamesRemoved?.(removed);
    return removed.length;
  }

  get syncableAccounts(): (Account & { platform: AccountPlatform })[] {
    return this.state.accounts.filter((account): account is Account & { platform: AccountPlatform } =>
      account.enabled && (account.platform === 'chesscom' || account.platform === 'lichess'));
  }

  async syncLinkedAccounts(): Promise<{ inserted: number; updated: number; errors: string[] }> {
    const summary = { inserted: 0, updated: 0, errors: [] as string[] };
    const keys = this.syncableAccounts
      .filter((account) => !this.isSyncing(account.platform, account.username))
      .map((account) => accountKey(account.platform, account.username));
    for (const key of keys) {
      // An account can be removed or start syncing elsewhere while another one runs.
      const account = this.syncableAccounts.find((a) => accountKey(a.platform, a.username) === key);
      if (!account || this.isSyncing(account.platform, account.username)) continue;
      const outcome = await this.sync(account.platform, account.username);
      if (outcome) {
        summary.inserted += outcome.inserted;
        summary.updated += outcome.updated;
      } else {
        const result = this.state.results[key];
        if (result && 'error' in result) summary.errors.push(`${account.username}: ${result.error}`);
      }
    }
    return summary;
  }

  isSyncing(platform: string, username: string): boolean {
    const key = accountKey(platform, username);
    return this.state.syncing.some((s) => accountKey(s.platform, s.username) === key);
  }

  async sync(platform: AccountPlatform, username: string, auto = false): Promise<SyncOutcome | null> {
    const key = accountKey(platform, username);
    if (this.isSyncing(platform, username) || this.removing.has(key)) return null;
    const results = { ...this.state.results };
    delete results[key];
    this.set({ syncing: [...this.state.syncing, { platform, username, startedAt: Date.now(), fetched: 0, inserted: 0, ...(auto ? { auto } : {}) }], results });
    try {
      const outcome = await this.source.syncAccount(platform, username);
      this.set({ results: { ...this.state.results, [key]: { outcome } } });
      if (outcome.inserted + outcome.updated > 0) this.onGamesChanged?.();
      return outcome;
    } catch (e) {
      // Games stored or updated before the error stay in the library.
      const stored = this.state.syncing.some((s) => accountKey(s.platform, s.username) === key && s.fetched > 0);
      this.set({ results: { ...this.state.results, [key]: { error: message(e) } } });
      if (stored) this.onGamesChanged?.();
      return null;
    } finally {
      this.set({ syncing: this.state.syncing.filter((s) => !(s.platform === platform && s.username === username)) });
      await this.refresh();
    }
  }
}

export function message(e: unknown): string {
  return localizeError(e);
}
