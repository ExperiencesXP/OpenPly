import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { readDeeperPinned } from '../data/coachPrefs';
import { Controller } from './actions';
import { LiveModel } from './live';
import { initialState, Store } from './store';
import { renderCoach } from '../ui/coach';

function stubStorage(): void {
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
}

async function setup(): Promise<{ store: Store; ctl: Controller }> {
  const source = new PreviewSource(2);
  const games = await source.listGames();
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame(games[0]!.id, 1);
  return { store, ctl };
}

async function gotoFlush(ctl: Controller, ply: number): Promise<void> {
  ctl.goto(ply);
  await new Promise((r) => setTimeout(r, 30));
}

describe('pinning the coach "More" section', () => {
  beforeEach(stubStorage);
  afterEach(() => vi.unstubAllGlobals());

  it('closes More on the next move unless it is pinned', async () => {
    const { store, ctl } = await setup();
    await gotoFlush(ctl, 3);
    ctl.toggleDeeper();
    expect(store.state.deeperOpen).toBe(true);
    await gotoFlush(ctl, 4);
    expect(store.state.deeperOpen).toBe(false);

    ctl.toggleDeeperPin();
    expect(store.state.deeperOpen).toBe(true);
    expect(store.state.deeperPinned).toBe(true);
    await gotoFlush(ctl, 5);
    await gotoFlush(ctl, 2);
    expect(store.state.deeperOpen).toBe(true);
  });

  it('remembers the pin, and closing More releases it', async () => {
    const { store, ctl } = await setup();
    ctl.toggleDeeperPin();
    expect(readDeeperPinned()).toBe(true);
    expect(initialState(1280, 800).deeperOpen).toBe(true);

    ctl.toggleDeeper();
    expect(store.state.deeperOpen).toBe(false);
    expect(store.state.deeperPinned).toBe(false);
    expect(readDeeperPinned()).toBe(false);
  });

  it('draws a pressed pin button beside More', async () => {
    const { store, ctl } = await setup();
    // Only the Classic layout folds the details; the wide one has nothing to pin.
    store.set({ layout: { ...store.state.layout, moves: 0 } });
    await gotoFlush(ctl, 3);
    const note = store.state.bundle!.coach[2];
    if (!note?.deeper.length) return;
    expect(renderCoach(store.state).html).toContain('data-action="deeperPin" aria-pressed="false"');
    ctl.toggleDeeperPin();
    const html = renderCoach(store.state).html;
    expect(html).toContain('aria-pressed="true"');
    expect(html).toContain('class="deeper"');
  });
});
