import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { writeReviewProgress } from '../data/reviewProgress';
import { markReviewComplete } from '../logic/reviewProgress';
import { Controller } from './actions';
import { boardModel } from './boardModel';
import { LiveModel } from './live';
import { displayedScore, fenAtPly, isSpoilerHidden, totalPlies } from './selectors';
import { initialState, Store, type AppState } from './store';

/** Open a game the way the spoiler-free Library does, recording every state on the way. */
async function open(analysed = true) {
  const source = new PreviewSource(40);
  const rows = await source.listLibrary({ limit: 40, offset: 0 } as never);
  const id = rows.find((r) => r.analysed === analysed)!.id;
  const store = new Store(initialState(1280, 800));
  const seen: AppState[] = [];
  store.subscribe((s) => seen.push(s));
  const ctl = new Controller(store, source, new LiveModel(source));
  return { source, store, ctl, id, seen };
}

describe('opening a game as a replay without spoilers', () => {
  beforeEach(() => {
    const values = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => values.get(k) ?? null,
      setItem: (k: string, v: string) => values.set(k, v),
      removeItem: (k: string) => values.delete(k),
    });
    vi.stubGlobal('window', {
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
    });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('starts hidden on the first position and never passes through the summary', async () => {
    const { store, ctl, id, seen } = await open();
    await ctl.loadGame(id, null, true);
    await Promise.resolve();
    expect(seen.length).toBeGreaterThan(0);
    for (const s of seen) {
      expect(isSpoilerHidden(s)).toBe(true);
      if (s.bundle) expect(s).toMatchObject({ screen: 'review', ply: 0 });
    }
    const s = store.state;
    expect(displayedScore(s)).toBeNull();
    expect(boardModel(s)).toMatchObject({ fen: fenAtPly(s, 0), badge: null });
    expect(s.spoilerFree!.side).toBe(s.bundle!.game.user_color ?? 'both');
  });

  it('does not resume a review in progress at a decisive moment', async () => {
    const { store, ctl, id, source } = await open();
    const bundle = await source.getBundle(id);
    writeReviewProgress({ ...markReviewComplete(null, id, bundle.analysis), status: 'in_review', examinedPlies: [] });
    await ctl.loadGame(id, null, true);
    expect(store.state).toMatchObject({ screen: 'review', ply: 0 });
  });

  it('stays hidden for a game without an analysis, and when that analysis is retried', async () => {
    const { store, ctl, id } = await open(false);
    await ctl.loadGame(id, null, true);
    expect(store.state).toMatchObject({ screen: 'review', ply: 0 });
    expect(isSpoilerHidden(store.state)).toBe(true);
    ctl.retryAnalysis();
    expect(isSpoilerHidden(store.state)).toBe(true);
  });

  it('keeps shortcuts and speech from giving the game away until it is revealed', async () => {
    const { store, ctl, id } = await open();
    await ctl.loadGame(id, null, true);
    store.set({ settings: { ...store.state.settings, voice: true } });
    const speak = vi.spyOn(ctl.voice, 'speakNote').mockImplementation(() => undefined);
    ctl.handleKey('next');
    await new Promise((r) => setTimeout(r, 30));
    expect(store.state.ply).toBe(1);
    for (const key of ['last', 'best', 'retry', 'toggleShow', 'nextKey', 'prevKey'] as const) ctl.handleKey(key);
    await new Promise((r) => setTimeout(r, 30));
    expect(store.state).toMatchObject({ ply: 1, variation: null, retry: null, toast: null });
    expect(speak).not.toHaveBeenCalled();

    ctl.revealSpoilerFree();
    expect(isSpoilerHidden(store.state)).toBe(false);
    ctl.handleKey('last');
    await new Promise((r) => setTimeout(r, 30));
    expect(store.state.ply).toBe(totalPlies(store.state));
    expect(speak).toHaveBeenCalled();
    ctl.backToSummary();
    expect(store.state.screen).toBe('summary');
  });

  it('still opens the summary when the replay is not asked for', async () => {
    const { store, ctl, id } = await open();
    await ctl.loadGame(id);
    expect(store.state).toMatchObject({ screen: 'summary', spoilerFree: null });
  });
});
