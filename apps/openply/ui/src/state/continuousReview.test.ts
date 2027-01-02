import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { Controller } from './actions';
import { LiveModel } from './live';
import { initialState, Store } from './store';

describe('continuous review game synchronisation', () => {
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

  async function setup() {
    const source = new PreviewSource(40, 0);
    const rows = await source.listLibrary({ limit: 40, offset: 0 } as never);
    const analysedId = rows.find((r) => r.analysed)!.id;
    const unanalysedId = rows.find((r) => !r.analysed)!.id;
    const sent: (string | null)[] = [];
    const origSet = source.setReviewGame.bind(source);
    vi.spyOn(source, 'setReviewGame').mockImplementation(async (id) => {
      sent.push(id);
      return origSet(id);
    });
    const store = new Store(initialState(1280, 800));
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);
    return { source, store, ctl, sent, analysedId, unanalysedId };
  }

  it('clears backend open game on startup outside Review after a webview reload', async () => {
    const { ctl, sent } = await setup();
    ctl.setReviewActive(false);
    expect(sent).toEqual([null]);
    ctl.dispose();
  });

  it('notifies backend when an unanalysed game finishes its first analysis inside Review', async () => {
    const { source, ctl, sent, unanalysedId } = await setup();
    const load = ctl.loadGame(unanalysedId);
    ctl.setReviewActive(true);
    await load;
    // While unanalysed, backend must only receive null (never the unanalysed game id).
    expect(sent).toEqual([null]);

    // Wait for PreviewSource's analysis queue to finish the first pass and trigger refresh().
    await vi.waitFor(
      () => {
        expect(sent).toContain(unanalysedId);
      },
      { timeout: 20_000 },
    );
    expect(sent[sent.length - 1]).toBe(unanalysedId);
    expect(await source.continuousStatus()).toBeDefined();
    ctl.dispose();
  }, 25_000);

  it('never sends the previous game when opening an unanalysed game, and clears A immediately', async () => {
    const { ctl, sent, analysedId, unanalysedId } = await setup();

    // Open analysed game A in Review.
    const loadA = ctl.loadGame(analysedId);
    ctl.setReviewActive(true);
    await loadA;
    expect(sent[sent.length - 1]).toBe(analysedId);

    // Leave Review (Library).
    ctl.setReviewActive(false);
    expect(sent[sent.length - 1]).toBeNull();
    const afterLeave = sent.length;

    // Open unanalysed game B (Shell.apply calls open() before setActive(true)).
    const loadB = ctl.loadGame(unanalysedId);
    ctl.setReviewActive(true);
    // Must NEVER re-send analysedId A!
    expect(sent.slice(afterLeave)).not.toContain(analysedId);
    await loadB;
    expect(sent.slice(afterLeave)).not.toContain(analysedId);
    ctl.dispose();
  });
});
