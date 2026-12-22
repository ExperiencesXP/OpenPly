import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { FixtureSource } from '../data/fixtureSource';
import type { ReviewBundle } from '../data/types';
import { practicePlan } from '../logic/practicePlan';
import { unanalysedBundle } from '../logic/unanalysed';
import { Controller } from '../state/actions';
import { LiveModel } from '../state/live';
import { guideView, reviewTargets } from '../state/selectors';
import { Store, initialState } from '../state/store';
import { guideStatus, renderGuide } from './guideBar';
import { renderReviewTools } from './reviewTools';

describe('stepping with the key-moments guide', () => {
  let bundle: ReviewBundle;
  let next: ReviewBundle;
  let store: Store;
  let live: LiveModel;
  let ctl: Controller;

  const frame = () => vi.advanceTimersByTimeAsync(17);
  const html = () => renderGuide(store.state);
  const key = async (action: Parameters<Controller['handleKey']>[0]) => {
    ctl.handleKey(action);
    await frame();
  };

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(16), 16));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
    bundle = await new FixtureSource().getBundle('game-1');
    next = structuredClone(bundle);
    const source = {
      onAnalysisProgress: vi.fn(async () => () => undefined),
      requestAnalysis: vi.fn(async () => 'queued'),
      getBundle: vi.fn(async () => structuredClone(next)),
    } as unknown as AppSource;
    store = new Store({ ...initialState(1280, 860), gameId: 'game-1', bundle, screen: 'summary' });
    live = new LiveModel(source);
    ctl = new Controller(store, source, live);
    vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);
  });

  afterEach(() => {
    ctl.dispose();
    live.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('starts from the keyboard and moves by key, on exact plies, to the end', async () => {
    const stops = reviewTargets(store.state);
    await key('nextKey');
    expect(store.state).toMatchObject({ screen: 'review', ply: stops[0], guide: { side: null } });
    for (const ply of stops.slice(1)) {
      await key('nextKey');
      expect(store.state.ply).toBe(ply);
      expect(html()).toContain(`data-ply="${ply}" data-gk="ply:${ply}" aria-current="step"`);
    }
    expect(guideView(store.state)).toMatchObject({ next: null, firstUnseen: null });
    expect(html()).toMatch(/data-action="nextKey"[^>]* disabled/);
    await key('prevKey');
    expect(store.state.ply).toBe(stops.at(-2));
  });

  it('limits the keys, the list highlights and the figures to the chosen side', async () => {
    for (const side of ['w', 'b'] as const) {
      ctl.startTour(side);
      const stops = reviewTargets(store.state, null);
      expect(stops.every((ply) => bundle.analysis.plies[ply - 1]!.color === side)).toBe(true);
      expect(store.state.ply).toBe(stops[0]);
      await key('nextKey');
      expect(store.state.ply).toBe(stops[1]);
      expect(html()).toContain(side === 'w' ? 'Expected score for White' : 'Expected score for Black');
    }
    // Another side never moves the board; it only finds its place in the new list.
    const ply = store.state.ply;
    ctl.setGuideSide('w');
    expect(store.state.ply).toBe(ply);
    expect(guideView(store.state)!.index).toBe(-1);
  });

  it('takes the default side from the settings, and names sides by colour without an owner', async () => {
    const settings = { ...store.state.settings, highlight_key_moves_for: 'opponent' as const };
    store.set({ settings, bundle: { ...bundle, game: { ...bundle.game, user_color: 'w' } } });
    ctl.startTour();
    expect(store.state.guide!.side).toBe('b');
    expect(html()).toContain('>You<');
    store.set({ bundle: { ...bundle, game: { ...bundle.game, user_color: null } } });
    ctl.startTour();
    expect(store.state.guide!.side).toBeNull();
    expect(html()).toContain('>White<');
    expect(html()).not.toContain('>You<');
  });

  it('opens from the More menu without moving the board, and closes without a trace', async () => {
    ctl.startReview({ cls: 'blunder', color: null }, 21);
    expect(renderReviewTools(store.state)).toContain('data-action="openGuide"');
    ctl.openGuide();
    expect(store.state).toMatchObject({ ply: 21, filter: null });
    expect(html()).toContain('8 moments');
    expect(renderReviewTools(store.state)).not.toContain('data-action="openGuide"');
    ctl.closeGuide();
    expect(html()).toBe('');
    expect(store.state.ply).toBe(21);
  });

  it('points to skipped moments first, then to the unsolved errors among these moves', async () => {
    ctl.startTour();
    const stops = reviewTargets(store.state);
    ctl.goto(stops.at(-1)!);
    await frame();
    expect(html()).toContain(`data-ply="${stops[1]}" data-gk="unseen"`);
    expect(html()).toContain(`${stops.length - 2} not seen yet`);
    expect(html()).not.toContain('practiceMove');
    for (const ply of stops.slice(1)) {
      ctl.goto(ply);
      await frame();
    }
    expect(html()).toContain(`All ${stops.length} seen`);
    const errors = practicePlan(bundle, []).remaining.filter((p) => stops.includes(p.ply));
    expect(html()).toContain(`data-action="practiceMove" data-ply="${errors[0]!.ply}"`);
    ctl.practiceMove(errors[0]!.ply);
    expect(store.state).toMatchObject({ retry: { ply: errors[0]!.ply, status: 'try' }, guide: { side: null } });
    expect(html()).not.toContain('practiceMove');
  });

  it('follows a deeper pass: the list changes, the board and the seen marks stay', async () => {
    ctl.startTour();
    await key('nextKey');
    expect(store.state.ply).toBe(9);
    next.analysis.plies[8]!.class = 'good';
    next.analysis.plies[29]!.class = 'blunder';
    next.analysis.created_at += 1;
    await ctl.refresh();
    expect(store.state.ply).toBe(9);
    const v = guideView(store.state)!;
    expect(v.moments.map((m) => m.ply)).toEqual([8, 20, 23, 24, 26, 27, 29, 30]);
    expect(v.moments[0]!.seen).toBe(true);
    expect(html()).toContain('No longer a key moment after deeper analysis.');
    // Regraded back while it is on the board: a stop again, and already seen.
    next.analysis.plies[8]!.class = 'miss';
    await ctl.refresh();
    await key('nextKey');
    expect(guideView(store.state)!.moments.find((m) => m.ply === 9)).toMatchObject({ seen: true, regraded: false });
  });

  it('says so while the analysis runs, stopped early or covers part of the game', () => {
    ctl.startTour();
    expect(html()).not.toContain('gd-note');
    store.set({ analysis: { status: 'running', pass: 1, index: 3, total: 40, depth: 16 } });
    expect(html()).toContain('still running');
    const partial = { ...bundle, analysis: { ...bundle.analysis, status: 'partial' as const } };
    store.set({ analysis: null, bundle: partial });
    expect(html()).toContain('unfinished');
    store.set({ bundle: { ...bundle, analysis: { ...bundle.analysis, plies: bundle.analysis.plies.slice(0, 10) } }, ply: 9 });
    expect(html()).toContain(`Only 10 of ${bundle.game.moves.length} moves are analysed.`);
    expect(html()).toContain('gd-finish');
    expect(html()).not.toContain('All 2 seen');
  });

  it('explains an empty list instead of calling an unfinished game clean', () => {
    const quiet = structuredClone(bundle);
    for (const p of quiet.analysis.plies) p.class = 'good';
    store.set({ bundle: quiet });
    ctl.startTour();
    expect(store.state.ply).toBe(0);
    expect(html()).toContain('No key moments for this selection.');
    quiet.analysis.status = 'partial';
    expect(html()).toContain('No key moments found so far.');
    store.set({ settings: { ...store.state.settings, pause_on_move_types: [] } });
    expect(html()).toContain('No move types are selected');
    expect(html()).toContain('data-action="openSettings"');
    store.set({ bundle: unanalysedBundle(bundle.game) });
    expect(guideStatus(guideView(store.state)!)).toBe('Key moments appear once the game has been analysed.');
  });

  it('shows nothing while grades are hidden, and does not count hidden visits', async () => {
    ctl.startTour();
    ctl.startSpoilerFree();
    expect(store.state.guide).toBeNull();
    ctl.openGuide();
    expect(store.state.guide).toBeNull();
    // The blind decision journal hides grades too, with a guide already open.
    ctl.exitSpoilerFree();
    ctl.startTour();
    const seen = store.state.guide!.seen.slice();
    ctl.toggleDecisionJournal();
    ctl.goto(20);
    await frame();
    expect(html()).toBe('');
    expect(store.state.guide!.seen).toEqual(expect.arrayContaining(seen));
    expect(store.state.guide!.seen).not.toContain(20);
  });

  it('ends with the summary, a class tour or another game', async () => {
    ctl.startTour();
    ctl.backToSummary();
    expect(store.state.guide).toBeNull();
    ctl.startTour();
    ctl.startReview({ cls: 'blunder', color: 'w' });
    expect(store.state.guide).toBeNull();
    ctl.startTour();
    const loading = ctl.loadGame('game-1');
    expect(store.state.guide).toBeNull();
    await loading;
    ctl.startTour();
    ctl.closeGame();
    expect(store.state.guide).toBeNull();
  });

  it('labels every control and escapes custom class names', () => {
    store.set({ settings: { ...store.state.settings, class_labels: { blunder: '<b>"Oops"</b>' } } });
    ctl.startTour();
    expect(html()).not.toContain('<b>"Oops"');
    expect(html()).toContain('&lt;b&gt;');
    for (const tag of html().match(/<button class="icon-btn"[^>]*>/g)!) expect(tag).toMatch(/aria-label="[^"]+"/);
    expect(guideStatus(guideView(store.state)!)).toBe('Key moment 1 of 8: 4\u2026 Bg4');
  });
});
