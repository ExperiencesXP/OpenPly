import { describe, expect, it, vi } from 'vitest';
import type { Account, AnalysisProgress, SyncOutcome, SyncProgress } from '../data/appTypes';
import { AccountsModel, accountKey } from './accounts';
import { LiveModel } from './live';

const outcome: SyncOutcome = { platform: 'lichess', username: 'thibault', fetched: 12, inserted: 9, updated: 0, duplicates: 3, synced_until: 5 };

function fakeAccounts() {
  let list: Account[] = [];
  let progressHandler: ((progress: SyncProgress) => void) | undefined;
  return {
    list: () => list,
    emitProgress: (progress: SyncProgress) => progressHandler?.(progress),
    source: {
      listAccounts: vi.fn(async () => list.map((a) => ({ ...a }))),
      addAccount: vi.fn(async (platform: string, username: string) => {
        const a: Account = { platform, username, synced_until: null, last_sync_at: null, enabled: true, is_owner: true };
        list = [...list, a];
        return a;
      }),
      setAccountOwner: vi.fn(async (platform: string, username: string, isOwner: boolean) => {
        list = list.map((a) => (a.platform === platform && a.username.toLowerCase() === username.toLowerCase() ? { ...a, is_owner: isOwner } : a));
      }),
      setAccountAutoSync: vi.fn(async (platform: string, username: string, minutes: number | null) => {
        list = list.map((a) => (a.platform === platform && a.username.toLowerCase() === username.toLowerCase() ? { ...a, auto_sync_minutes: minutes } : a));
      }),
      accountGameCounts: vi.fn(async () => ({ own: 0, shared: 0 })),
      removeAccount: vi.fn(async (platform: string, username: string) => {
        list = list.filter((a) => !(a.platform === platform && a.username === username));
        return [];
      }),
      syncAccount: vi.fn(async () => outcome),
      onSyncProgress: vi.fn(async (handler: (progress: SyncProgress) => void) => {
        progressHandler = handler;
        return () => undefined;
      }),
    },
  };
}

describe('AccountsModel', () => {
  it('links an account, syncs it and keeps the result for the screen', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    const changed = vi.fn();
    model.onGamesChanged = changed;
    await model.link('lichess', 'thibault');
    expect(source.addAccount).toHaveBeenCalledWith('lichess', 'thibault');
    expect(model.state.accounts.map((a) => a.username)).toEqual(['thibault']);
    expect(model.state.results[accountKey('lichess', 'thibault')]).toEqual({ outcome });
    expect(model.state.syncing).toEqual([]);
    expect(changed).toHaveBeenCalledTimes(1);
    expect([...model.names()]).toEqual(['thibault']);
  });

  it('stops listening and syncing when it is disposed', async () => {
    vi.useFakeTimers();
    try {
      const { source } = fakeAccounts();
      const off = vi.fn();
      source.onSyncProgress.mockImplementation(async () => off);
      const model = new AccountsModel(source, { autoSync: true });
      await model.refresh();
      expect(vi.getTimerCount()).toBe(1);
      model.dispose();
      expect(off).toHaveBeenCalledOnce();
      expect(vi.getTimerCount()).toBe(0);
      // A read of the accounts that ends later starts nothing again.
      const late = new AccountsModel(source, { autoSync: true });
      const reading = late.refresh();
      late.dispose();
      await reading;
      expect(off).toHaveBeenCalledTimes(2);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the games stored before a sync failed', async () => {
    const { source, emitProgress } = fakeAccounts();
    const model = new AccountsModel(source);
    const changed = vi.fn();
    model.onGamesChanged = changed;
    source.syncAccount.mockRejectedValueOnce(new Error('offline'));
    await model.sync('lichess', 'thibault');
    expect(changed).not.toHaveBeenCalled();
    source.syncAccount.mockImplementationOnce(async () => {
      emitProgress({ platform: 'lichess', username: 'thibault', fetched: 2, inserted: 0 });
      throw new Error('offline');
    });
    await model.sync('lichess', 'thibault');
    expect(changed).toHaveBeenCalledTimes(1);
  });

  it('changes owner identity and asks the library to reload derived rows', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    const changed = vi.fn();
    model.onOwnershipChanged = changed;
    await model.link('lichess', 'thibault', false);
    expect(changed).toHaveBeenCalledTimes(1);
    await model.setOwner('lichess', 'thibault', false);
    expect(source.setAccountOwner).toHaveBeenCalledWith('lichess', 'thibault', false);
    expect(model.state.accounts[0]?.is_owner).toBe(false);
    expect(model.names().size).toBe(0);
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('shows a sync as running while it is in flight and refuses to start it twice', async () => {
    const { source } = fakeAccounts();
    let release!: (o: SyncOutcome) => void;
    source.syncAccount.mockImplementationOnce(() => new Promise<SyncOutcome>((r) => (release = r)));
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault', false);
    const run = model.sync('lichess', 'thibault');
    expect(model.isSyncing('lichess', 'thibault')).toBe(true);
    expect(await model.sync('lichess', 'thibault')).toBeNull();
    release(outcome);
    await run;
    expect(model.isSyncing('lichess', 'thibault')).toBe(false);
    expect(source.syncAccount).toHaveBeenCalledTimes(1);
  });

  it('syncs idle linked accounts and keeps going after an account fails', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault', false);
    await model.link('chesscom', 'ghost', false);
    await model.link('lichess', 'other', false);

    let release!: (o: SyncOutcome) => void;
    source.syncAccount
      .mockImplementationOnce(() => new Promise<SyncOutcome>((resolve) => { release = resolve; }))
      .mockRejectedValueOnce(new Error('Account unavailable'));
    const existing = model.sync('lichess', 'THIBAULT');

    await expect(model.syncLinkedAccounts()).resolves.toEqual({
      inserted: 9, updated: 0, errors: ['ghost: Account unavailable'],
    });
    expect(source.syncAccount.mock.calls).toEqual([
      ['lichess', 'THIBAULT'], ['chesscom', 'ghost'], ['lichess', 'other'],
    ]);
    release(outcome);
    await existing;
  });

  it('updates the visible sync with live fetched and inserted counts', async () => {
    const { source, emitProgress } = fakeAccounts();
    let release!: (o: SyncOutcome) => void;
    source.syncAccount.mockImplementationOnce(() => new Promise<SyncOutcome>((r) => (release = r)));
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault', false);
    const run = model.sync('lichess', 'thibault');

    emitProgress({ platform: 'lichess', username: 'thibault', fetched: 4, inserted: 2 });
    expect(model.state.syncing[0]).toMatchObject({ fetched: 4, inserted: 2 });
    emitProgress({ platform: 'lichess', username: 'someone-else', fetched: 99, inserted: 99 });
    expect(model.state.syncing[0]).toMatchObject({ fetched: 4, inserted: 2 });

    release(outcome);
    await run;
  });

  it('keeps the error of a failed sync and does not reload the library', async () => {
    const { source } = fakeAccounts();
    source.syncAccount.mockRejectedValueOnce(new Error('import: Lichess has no player called ghost'));
    const model = new AccountsModel(source);
    const changed = vi.fn();
    model.onGamesChanged = changed;
    await model.link('lichess', 'ghost');
    expect(model.state.results[accountKey('lichess', 'ghost')]).toEqual({ error: 'import: Lichess has no player called ghost' });
    expect(changed).not.toHaveBeenCalled();
    expect(model.state.syncing).toEqual([]);
  });

  it('removes an account and forgets its result', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault');
    await model.remove('lichess', 'thibault');
    expect(model.state.accounts).toEqual([]);
    expect(model.state.results[accountKey('lichess', 'thibault')]).toBeUndefined();
  });

  it('does not remove an account while it syncs, nor sync it while it is removed', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault', false);
    let release!: (o: SyncOutcome) => void;
    source.syncAccount.mockImplementationOnce(() => new Promise<SyncOutcome>((resolve) => { release = resolve; }));
    const run = model.sync('lichess', 'thibault');
    await expect(model.remove('lichess', 'Thibault', 'own')).rejects.toThrow('syncing');
    expect(source.removeAccount).not.toHaveBeenCalled();
    release(outcome);
    await run;

    let removed!: (ids: never[]) => void;
    source.removeAccount.mockImplementationOnce(() => new Promise<never[]>((resolve) => { removed = resolve; }));
    const removal = model.remove('lichess', 'thibault', 'own');
    await vi.waitFor(() => expect(source.removeAccount).toHaveBeenCalled());
    await expect(model.sync('lichess', 'thibault')).resolves.toBeNull();
    expect(source.syncAccount).toHaveBeenCalledTimes(1);
    removed([]);
    await removal;
  });

  it('reloads the library when a removal stops halfway', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source);
    await model.link('lichess', 'thibault', false);
    const changed = vi.fn();
    model.onGamesChanged = changed;
    source.removeAccount.mockRejectedValueOnce(new Error('database is locked'));
    await expect(model.remove('lichess', 'thibault', 'all')).rejects.toThrow('locked');
    expect(changed).toHaveBeenCalledTimes(1);
  });

  it('stores the auto-sync interval and syncs a newly enabled account that is due', async () => {
    const { source } = fakeAccounts();
    const model = new AccountsModel(source, { autoSync: false });
    await model.link('lichess', 'thibault', false);
    // Not started (autoSync: false): the setting is saved, nothing runs on its own.
    await model.setAutoSync('lichess', 'thibault', 60);
    expect(source.setAccountAutoSync).toHaveBeenCalledWith('lichess', 'thibault', 60);
    expect(model.state.accounts[0]?.auto_sync_minutes).toBe(60);
    expect(source.syncAccount).not.toHaveBeenCalled();
    await model.runAutoSync(true);
    expect(source.syncAccount).toHaveBeenCalledTimes(1);
    expect(model.state.syncing).toEqual([]);
  });

  it('syncs only the auto-sync accounts that are due, one at a time', async () => {
    const { source, list } = fakeAccounts();
    const now = 1_800_000_000_000;
    const model = new AccountsModel(source, { autoSync: false, now: () => now });
    await model.link('lichess', 'manual', false);
    await model.link('lichess', 'fresh', false);
    await model.link('chesscom', 'stale', false);
    await model.setAutoSync('lichess', 'fresh', 60);
    await model.setAutoSync('chesscom', 'stale', 60);
    for (const a of list()) {
      a.last_sync_at = a.username === 'fresh' ? now - 10 * 60_000 : now - 2 * 3_600_000;
    }
    await model.refresh();
    let running = 0;
    let most = 0;
    source.syncAccount.mockImplementation(async () => {
      running++;
      most = Math.max(most, running);
      await Promise.resolve();
      running--;
      return outcome;
    });
    await model.runAutoSync(false);
    expect(source.syncAccount.mock.calls).toEqual([['chesscom', 'stale']]);
    // At start-up the fresh one (synced 10 min ago) is caught up too; the manual one never is.
    source.syncAccount.mockClear();
    await model.runAutoSync(true);
    expect(source.syncAccount.mock.calls).toEqual([['lichess', 'fresh']]);
    expect(most).toBe(1);
  });

  it('waits a full interval before retrying a failed automatic sync', async () => {
    const { source } = fakeAccounts();
    let now = 1_800_000_000_000;
    const model = new AccountsModel(source, { autoSync: false, now: () => now });
    await model.link('lichess', 'offline', false);
    await model.setAutoSync('lichess', 'offline', 30);
    source.syncAccount.mockRejectedValue(new Error('network unreachable'));
    await model.runAutoSync(true);
    expect(source.syncAccount).toHaveBeenCalledTimes(1);
    now += 60_000;
    await model.runAutoSync(false);
    expect(source.syncAccount).toHaveBeenCalledTimes(1);
    now += 30 * 60_000;
    await model.runAutoSync(false);
    expect(source.syncAccount).toHaveBeenCalledTimes(2);
  });

  it('reports a read error instead of an empty list', async () => {
    const { source } = fakeAccounts();
    source.listAccounts.mockRejectedValueOnce('archive error: locked');
    const model = new AccountsModel(source);
    await model.refresh();
    expect(model.state.error).toBe('archive error: locked');
    expect(model.state.loaded).toBe(true);
  });
});

describe('LiveModel', () => {
  const ev = (over: Partial<AnalysisProgress>): AnalysisProgress => ({ gameId: 'g1', pass: 0, total: 40, depth: 12, status: 'running', index: 3, ...over });

  it('keeps the latest event per game and tells listeners', () => {
    const model = new LiveModel({ onAnalysisProgress: async () => () => undefined });
    const seen: string[] = [];
    const off = model.on((p) => seen.push(`${p.gameId}:${p.status}`));
    model.push(ev({}));
    model.push(ev({ gameId: 'g2', status: 'queued' }));
    model.push(ev({ status: 'partial', index: undefined }));
    expect(model.map.get('g1')?.status).toBe('partial');
    expect(model.map.get('g2')?.status).toBe('queued');
    expect(seen).toEqual(['g1:running', 'g2:queued', 'g1:partial']);
    off();
    model.push(ev({}));
    expect(seen).toHaveLength(3);
  });

  it('drops a cancelled game so the archive shows through again', () => {
    const model = new LiveModel({ onAnalysisProgress: async () => () => undefined });
    model.push(ev({}));
    model.push(ev({ status: 'cancelled' }));
    expect(model.map.has('g1')).toBe(false);
  });

  it('subscribes to the shell once and unsubscribes on dispose', async () => {
    const off = vi.fn();
    let handler: ((p: AnalysisProgress) => void) | undefined;
    const model = new LiveModel({
      onAnalysisProgress: async (h) => {
        handler = h;
        return off;
      },
    });
    await Promise.resolve();
    handler?.(ev({}));
    expect(model.map.get('g1')?.depth).toBe(12);
    model.dispose();
    expect(off).toHaveBeenCalled();
  });
});
