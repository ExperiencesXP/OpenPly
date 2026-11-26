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
      removeAccount: vi.fn(async (platform: string, username: string) => {
        list = list.filter((a) => !(a.platform === platform && a.username === username));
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
