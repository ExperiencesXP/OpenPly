import type { Account, AccountPlatform, AppSource, SyncOutcome, SyncProgress } from '../data/appTypes';

export interface SyncState {
  platform: string;
  username: string;
  startedAt: number;
  fetched: number;
  inserted: number;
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

  constructor(private readonly source: Pick<AppSource, 'listAccounts' | 'addAccount' | 'setAccountOwner' | 'removeAccount' | 'syncAccount' | 'onSyncProgress'>) {
    void this.source.onSyncProgress((progress) => this.onProgress(progress));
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
    }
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

  async remove(platform: string, username: string): Promise<void> {
    await this.source.removeAccount(platform, username);
    const results = { ...this.state.results };
    delete results[accountKey(platform, username)];
    this.set({ results });
    await this.refresh();
    this.onOwnershipChanged?.();
  }

  isSyncing(platform: string, username: string): boolean {
    return this.state.syncing.some((s) => s.platform === platform && s.username === username);
  }

  async sync(platform: AccountPlatform, username: string): Promise<SyncOutcome | null> {
    if (this.isSyncing(platform, username)) return null;
    const key = accountKey(platform, username);
    const results = { ...this.state.results };
    delete results[key];
    this.set({ syncing: [...this.state.syncing, { platform, username, startedAt: Date.now(), fetched: 0, inserted: 0 }], results });
    try {
      const outcome = await this.source.syncAccount(platform, username);
      this.set({ results: { ...this.state.results, [key]: { outcome } } });
      if (outcome.inserted + outcome.updated > 0) this.onGamesChanged?.();
      return outcome;
    } catch (e) {
      this.set({ results: { ...this.state.results, [key]: { error: message(e) } } });
      return null;
    } finally {
      this.set({ syncing: this.state.syncing.filter((s) => !(s.platform === platform && s.username === username)) });
      await this.refresh();
    }
  }
}

export function message(e: unknown): string {
  if (e instanceof Error) return e.message;
  return typeof e === 'string' ? e : JSON.stringify(e);
}
