import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { FixtureSource } from '../data/fixtureSource';
import type { ReviewBundle } from '../data/types';
import { boardModel } from './boardModel';
import { Controller } from './actions';
import { LiveModel } from './live';
import { fenAtPly, totalPlies } from './selectors';
import { Store, initialState } from './store';

describe('Controller navigation scheduling', () => {
  let bundle: ReviewBundle;
  let store: Store;
  let ctl: Controller;
  let live: LiveModel;
  let source: AppSource;

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(16), 16));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
    bundle = await new FixtureSource().getBundle('game-1');
    store = new Store({ ...initialState(1440, 900), bundle, screen: 'review', ply: 20 });
    source = {
      requestAnalysis: vi.fn(),
      onAnalysisProgress: vi.fn(async () => () => undefined),
    } as unknown as AppSource;
    live = new LiveModel(source);
    ctl = new Controller(store, source, live);
  });

  afterEach(() => {
    ctl.dispose();
    live.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('coalesces 100 held-arrow requests to one frame of work and the final ply', async () => {
    const set = vi.spyOn(store, 'set');
    const render = vi.fn();
    store.subscribe(render);
    const speak = vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);

    for (let i = 0; i < 100; i++) {
      ctl.next();
      // Browser key events are separate tasks: the old microtask batching rendered every one.
      await Promise.resolve();
    }

    expect(store.state.ply).toBe(20);
    expect(set).not.toHaveBeenCalled();
    expect(render).not.toHaveBeenCalled();
    expect(speak).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(16);

    expect(store.state.ply).toBe(totalPlies(store.state));
    expect(set).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenCalledTimes(1);
    expect(speak).toHaveBeenCalledTimes(1);
    expect(boardModel(store.state).fen).toBe(fenAtPly(store.state, totalPlies(store.state)));
    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('keeps only the latest graph scrub target but renders the first frame promptly', async () => {
    const set = vi.spyOn(store, 'set');
    for (let i = 0; i < 100; i++) {
      ctl.goto(i % 37);
      await Promise.resolve();
    }
    expect(set).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(25);
    expect(set).toHaveBeenCalledTimes(1);

    ctl.prev();
    await vi.advanceTimersByTimeAsync(16);
    expect(store.state.ply).toBe(24);
    expect(set).toHaveBeenCalledTimes(2);
  });

  it('drops repeated requests at a boundary instead of rendering forever while held', async () => {
    store.set({ ply: 0 });
    await Promise.resolve();
    const set = vi.spyOn(store, 'set');
    const speak = vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);

    for (let i = 0; i < 100; i++) {
      ctl.prev();
      await Promise.resolve();
    }
    await vi.advanceTimersByTimeAsync(100);

    expect(store.state.ply).toBe(0);
    expect(set).not.toHaveBeenCalled();
    expect(speak).not.toHaveBeenCalled();
  });

  it('cancels a stale navigation frame when another mode takes over', async () => {
    const originalPly = store.state.ply;
    ctl.goto(3);
    ctl.startExplore();
    await vi.advanceTimersByTimeAsync(50);

    expect(store.state.ply).toBe(originalPly);
    expect(store.state.explore?.from).toBe(originalPly);
  });

  it('does not request analysis when a maximum-depth review is opened', async () => {
    const complete = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 24 } };
    source.getBundle = vi.fn(async () => complete);

    await ctl.loadGame('game-1');

    expect(source.requestAnalysis).not.toHaveBeenCalled();
  });

  it('continues a complete deep pass until the configured maximum', async () => {
    const deep = { ...bundle, analysis: { ...bundle.analysis, status: 'complete' as const, depth: 18 } };
    source.getBundle = vi.fn(async () => deep);

    await ctl.loadGame('game-1');

    expect(source.requestAnalysis).toHaveBeenCalledTimes(1);
    expect(source.requestAnalysis).toHaveBeenCalledWith('game-1');
  });
});
