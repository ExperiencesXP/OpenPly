import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
import { DEFAULT_FILTERS, PAGE_SIZE } from '../logic/library';
import { gameLink, LibraryView, playerLink } from './library';

afterEach(() => setLanguage('auto'));

const text = (html: string) => html.replace(/<[^>]+>/g, '');
const attr = (html: string, name: string) => new RegExp(` ${name}="([^"]*)"`).exec(html)?.[1];

describe('Library row links', () => {
  it.each([
    ['en', 'Open game', 'Player page for rival'],
    ['es', 'Abrir partida', 'Perfil de rival'],
    ['de', 'Partie öffnen', 'Spielerprofil von rival'],
  ] as const)('names the game and player actions apart in %s', (language, open, player) => {
    setLanguage(language);
    const game = gameLink('game-1', 'Won, against rival');
    // The link covers the row and shows no text, so its name has to say what it does.
    expect(text(game)).toBe('');
    expect(attr(game, 'aria-label')).toBe(`${open}: Won, against rival`);
    expect(attr(game, 'href')).toBe('#/review/game-1');

    const profile = playerLink('lichess', 'rival');
    expect(text(profile)).toBe('rival');
    expect(attr(profile, 'aria-label')).toBe(player);
    expect(attr(profile, 'title')).toBe(player);
    expect(attr(profile, 'href')).toBe('#/player/lichess/rival');
  });

  it('escapes names and links no player where the source has no player pages', () => {
    expect(gameLink('g', 'against "<b>')).toContain('against &quot;&lt;b&gt;"');
    expect(playerLink('pgn', '<b>')).toBe('&lt;b&gt;');
  });

  it('opens the replay without spoilers while the Library is spoiler-free', () => {
    const hidden = gameLink('game-1', 'result hidden, against rival', true);
    expect(attr(hidden, 'href')).toBe('#/review/game-1?spoiler-free=1');
    expect(attr(hidden, 'aria-label')).toBe('Open game: result hidden, against rival');
  });

  it('lets a long owner label wrap inside the result column', () => {
    const css = readFileSync(new URL('../styles/library.css', import.meta.url), 'utf8');
    expect(css).toMatch(/\.lr-res\.has-owner-marker \{[^}]*max-width: 100%;/);
    expect(css).toMatch(/\.lr-owner-marker \{[^}]*white-space: normal;/);
  });

  it('keeps the checkbox gutter out of the game link', () => {
    const css = (file: string) => readFileSync(new URL(`../styles/${file}`, import.meta.url), 'utf8');
    expect(css('library.css')).toMatch(/\.lr-main \{[^}]*inset: 0 0 0 var\(--lr-gutter\);/);
    expect(css('batch.css').match(/--lr-gutter: \d+px;\s+padding-left: var\(--lr-gutter\);/g)).toHaveLength(2);
  });
});

describe('Library selected games export', () => {
  it('extends the existing Export PGN action with the annotated export dialog', async () => {
    const exportDialog = { open: vi.fn() };
    const source = { exportLibraryPgn: vi.fn(), getEditablePgn: vi.fn() };
    const view = {
      selected: new Set(['game-1', 'game-2']),
      busy: false,
      exportDialog,
      deps: { source },
      renderBatch: vi.fn(),
    };
    await (LibraryView.prototype as unknown as { exportSelected(this: typeof view): Promise<void> })
      .exportSelected.call(view);
    expect(exportDialog.open).toHaveBeenCalledWith(['game-1', 'game-2']);
    expect(source.getEditablePgn).not.toHaveBeenCalled();
    expect(view.busy).toBe(false);
  });

  it('does nothing without a selection or while another batch action runs', async () => {
    for (const state of [{ selected: new Set<string>() }, { selected: new Set(['game-1']), busy: true }]) {
      const exportDialog = { open: vi.fn() };
      const view = {
        busy: false,
        exportDialog,
        deps: { source: { exportLibraryPgn: vi.fn() } },
        renderBatch: vi.fn(),
        ...state,
      };
      await (LibraryView.prototype as unknown as { exportSelected(this: typeof view): Promise<void> })
        .exportSelected.call(view);
      expect(exportDialog.open).not.toHaveBeenCalled();
    }
  });
});

describe('Typed Library filters', () => {
  const setup = (typed: Record<string, string>, filters = {}) => {
    const inputs = ['eco', 'dateFrom', 'dateTo', 'opponentFrom', 'opponentTo'].map((filter) => ({ dataset: { filter }, value: typed[filter] ?? '' }));
    return Object.assign(Object.create(LibraryView.prototype), {
      filters: { ...DEFAULT_FILTERS, ...filters }, searchTimer: 1, currentCollection: '',
      els: { search: { value: typed['player'] ?? '' }, tools: { querySelectorAll: () => inputs } },
      syncControls: vi.fn(), load: vi.fn(),
    });
  };

  it('takes every field typed into before the pause ended, and other changes with them', () => {
    vi.stubGlobal('window', { clearTimeout: vi.fn() });
    const view = setup({ player: 'rival', opponentFrom: '1500', opponentTo: '1800' });
    view.setFilters({ speed: 'blitz' });
    expect(view.filters).toEqual({ ...DEFAULT_FILTERS, player: 'rival', opponentFrom: '1500', opponentTo: '1800', speed: 'blitz' });
    expect(view.searchTimer).toBeNull();
    vi.unstubAllGlobals();
  });

  it('clears a range with its one chip and everything at once, keeping the order', () => {
    vi.stubGlobal('window', { clearTimeout: vi.fn() });
    const typed = { eco: 'sicilian', dateFrom: '2026-03-03', dateTo: '2026-04-05' };
    const view = setup(typed, { period: '7d', sort: 'rating_first' });
    view.clearOne('opponentFrom');
    expect(view.filters).toEqual({ ...DEFAULT_FILTERS, ...typed, sort: 'rating_first' });
    view.clearOne('dateFrom dateTo');
    expect(view.filters).toEqual({ ...DEFAULT_FILTERS, eco: 'sicilian', sort: 'rating_first' });
    view.searchTimer = 1;
    view.clearAll();
    expect(view.filters).toEqual({ ...DEFAULT_FILTERS, sort: 'rating_first' });
    vi.unstubAllGlobals();
  });
});

describe('Games stored by another process', () => {
  const check = async (state: Record<string, unknown>, count: () => Promise<number>) => {
    const view = {
      active: true, loaded: true, loading: false, total: 3, version: 1, query: {}, done: true, items: [1, 2, 3], selected: new Set<string>(),
      deps: { source: { countLibrary: vi.fn(count) } }, reload: vi.fn(), ...state,
    };
    await (LibraryView.prototype as unknown as { checkForNewGames(this: typeof view): Promise<void> }).checkForNewGames.call(view);
    return view.reload.mock.calls.length;
  };

  it('reloads the open library only when the number of games changed', async () => {
    expect(await check({}, async () => 4)).toBe(1);
    expect(await check({}, async () => 3)).toBe(0);
    // Stored between reading the list and the count.
    expect(await check({ items: [1, 2] }, async () => 3)).toBe(1);
    expect(await check({ items: [1, 2], done: false }, async () => 3)).toBe(0);
    expect(await check({}, async () => { throw new Error('busy'); })).toBe(0);
  });

  it('leaves a hidden library, a running load and a selection alone', async () => {
    for (const state of [{ active: false }, { loading: true }, { total: null }, { selected: new Set(['game-1']) }]) {
      expect(await check(state, async () => 4)).toBe(0);
    }
  });
});

describe('Accuracy of a game whose analysis just finished', () => {
  const report = (overall: number) => ({ method: 'lichess', white: { overall }, black: { overall: 1 } });
  const setup = (getAnalysis: () => Promise<unknown>, accuracy: number | null = null) => {
    const row = {
      id: 'g', white: { name: 'a' }, black: { name: 'b' }, user_color: 'w', time_control_raw: '180+2', favourite: false,
      analysed: accuracy != null, analysis_depth: accuracy != null ? 12 : null, accuracy,
    };
    return Object.assign(Object.create(LibraryView.prototype), {
      items: [row], viewRows: [], details: new Map(), stale: new Set(), inflight: new Set(), wanted: [], sigs: new Map(), nodes: new Map(),
      version: 1, active: false, scheduleQueue: vi.fn(),
      deps: {
        live: { map: new Map(), forget: vi.fn() }, getAccuracyMethod: () => 'lichess',
        source: { getGame: async () => ({ user_color: 'w', time_control: { raw: '180+2' }, moves: [] }), getAnalysis: vi.fn(getAnalysis) },
      },
    });
  };
  const done = (depth: number) => ({ gameId: 'g', status: 'complete', depth, pass: 0, total: 9 });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

  it('is read while other games are still being analysed, and replaces the old figure', async () => {
    for (const before of [null, 70]) {
      const view = setup(async () => ({ depth: 18, accuracy: report(91), alt_accuracy: report(0) }), before);
      view.queueDetails(0, 1);
      expect(view.deps.source.getAnalysis).not.toHaveBeenCalled();
      view.onProgress(done(18));
      expect(view.items[0].accuracy).toBe(before);
      view.queueDetails(0, 1);
      await settle();
      expect(view.merge(view.items[0]).accuracy).toBe(91);
      view.queueDetails(0, 1);
      expect(view.deps.source.getAnalysis).toHaveBeenCalledTimes(1);
    }
  });

  it('is read again when another pass is stored during the read', async () => {
    const answers: ((value: unknown) => void)[] = [];
    const view = setup(() => new Promise((resolve) => answers.push(resolve)));
    view.onProgress(done(18));
    view.queueDetails(0, 1);
    view.onProgress(done(19));
    answers[0]?.({ depth: 18, accuracy: report(80), alt_accuracy: report(0) });
    await settle();
    expect(answers).toHaveLength(2);
    answers[1]?.({ depth: 19, accuracy: report(85), alt_accuracy: report(0) });
    await settle();
    expect(view.items[0].accuracy).toBe(85);
  });
});

describe('Library initial page loading order', () => {
  const makeView = (listLibrary: ReturnType<typeof vi.fn>, countLibrary: ReturnType<typeof vi.fn>) =>
    Object.assign(Object.create(LibraryView.prototype), {
      filters: { ...DEFAULT_FILTERS },
      query: {},
      version: 0,
      items: [],
      total: null,
      countFailed: false,
      done: false,
      loading: false,
      error: null,
      nodes: new Map(),
      sigs: new Map(),
      details: new Map(),
      stale: new Set(),
      els: { scroll: { scrollTop: 0 } },
      focusIndex: 0,
      selected: new Set(),
      anchor: null,
      viewRows: [],
      deps: { source: { listLibrary, countLibrary } },
      syncControls: vi.fn(),
      paint: vi.fn(),
      renderCount: vi.fn(),
      renderBatch: vi.fn(),
    });

  it('waits for a full first page before asking for the count and full view', async () => {
    const order: string[] = [];
    let finishPage!: (rows: { id: string; title: string; analysed: boolean; analysis_depth: number | null }[]) => void;
    let finishCount!: (n: number) => void;
    const listLibrary = vi.fn((query: { limit?: number }) => {
      if (query.limit === 1_000_000) {
        order.push('view');
        return Promise.resolve([]);
      }
      order.push('page');
      return new Promise((resolve) => { finishPage = resolve; });
    });
    const countLibrary = vi.fn(() => {
      order.push('count');
      return new Promise<number>((resolve) => { finishCount = resolve; });
    });
    const view = makeView(listLibrary, countLibrary);

    const pending = view.load(true);
    expect(order).toEqual(['page']);
    expect(countLibrary).not.toHaveBeenCalled();

    finishPage(Array.from({ length: PAGE_SIZE }, (_, i) => ({
      id: `game-${i}`, title: `A vs B ${i}`, analysed: false, analysis_depth: null,
    })));
    await pending;
    expect(order).toEqual(['page', 'count']);

    finishCount(500);
    await Promise.resolve();
    await Promise.resolve();
    expect(order).toEqual(['page', 'count', 'view']);
  });

  it('reuses a short first page without extra count or full-view requests', async () => {
    const listLibrary = vi.fn(async () => [{ id: 'game-1', title: 'A vs B', analysed: false, analysis_depth: null }]);
    const countLibrary = vi.fn(async () => 1);
    const onUnfilteredCount = vi.fn();
    const view = makeView(listLibrary, countLibrary);
    view.deps.onUnfilteredCount = onUnfilteredCount;

    await view.load(true);
    expect(view.total).toBe(1);
    expect(view.viewRows).toHaveLength(1);
    expect(onUnfilteredCount).toHaveBeenCalledWith(1);
    expect(countLibrary).not.toHaveBeenCalled();
    expect(listLibrary).toHaveBeenCalledTimes(1);
  });

  it('updates a row in place after a continuous deepening pass without reloading or dropping selection', async () => {
    const listLibrary = vi.fn(async () => [
      { id: 'game-1', title: 'A vs B', analysed: true, analysis_depth: 18, analysis_search_ms: 2000 },
      { id: 'game-2', title: 'C vs D', analysed: true, analysis_depth: 12, analysis_search_ms: 500 },
    ]);
    const countLibrary = vi.fn(async () => 2);
    const view = makeView(listLibrary, countLibrary);
    await view.load(true);
    view.selected.add('game-2');
    view.active = true;
    view.els.scroll.scrollTop = 340;

    view.updateAnalysisInPlace('game-1', 20, 4000);

    expect(listLibrary).toHaveBeenCalledTimes(1);
    expect(view.items[0]).toMatchObject({
      id: 'game-1',
      analysed: true,
      analysis_depth: 20,
      analysis_search_ms: 4000,
    });
    expect(view.viewRows[0]).toMatchObject({
      id: 'game-1',
      analysed: true,
      analysis_depth: 20,
      analysis_search_ms: 4000,
    });
    expect(view.selected.has('game-2')).toBe(true);
    expect(view.els.scroll.scrollTop).toBe(340);
  });
});
