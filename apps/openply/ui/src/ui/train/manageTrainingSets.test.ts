import { afterEach, describe, expect, it, vi } from 'vitest';
import { PreviewPuzzleStore } from '../../data/previewPuzzles';
import type { OpeningRepertoire } from '../../data/appTypes';
import type { WoodpeckerSet } from '../../data/puzzleTypes';
import { setLanguage } from '../../i18n';
import { localizeError } from '../../i18n/errors';
import * as modal from '../modal';
import { PracticeView } from './practice/view';
import { mountWoodpecker } from './woodpecker/view';

vi.mock('./practice/board', () => ({
  PracticeBoard: class {
    update = vi.fn();
    dispose = vi.fn();
  },
}));

const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

function makeSet(id: number, name?: string): WoodpeckerSet {
  return {
    id,
    options: { ...(name ? { name } : {}), source: 'lichess', size: 25, min_rating: null, max_rating: null, themes: [] },
    cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 500, last_played: null }],
    puzzle: {
      id: `p-${id}`, fen, convention: 'solver-first', moves: ['e2e4', 'e7e5', 'g1f3'], accepted_moves: [],
      rating: 1500, rating_deviation: 80, popularity: 90, plays: 10, themes: [],
      game_url: null, opening_tags: [], source: 'lichess', origin: null, daily_date: null,
    },
    step: 0,
    pending_ms: 500,
  };
}

class FakeHost extends EventTarget {
  innerHTML = '';
  dataset: Record<string, string> = {};
  nodes = new Map<string, { innerHTML: string; textContent: string; attrs: Record<string, string>; setAttribute(k: string, v: string): void }>();
  querySelector(selector: string) {
    if (!this.nodes.has(selector)) {
      const node = {
        innerHTML: '',
        textContent: '',
        attrs: {} as Record<string, string>,
        setAttribute(k: string, v: string) { node.attrs[k] = v; },
      };
      this.nodes.set(selector, node);
    }
    return this.nodes.get(selector)!;
  }
  querySelectorAll() { return []; }
  closest() { return this; }
  removeAttribute() {}
  click(action: string, id = '1') {
    this.dataset = { action, id };
    this.dispatchEvent(new Event('click'));
  }
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  setLanguage('en');
});

describe('PreviewPuzzleStore Woodpecker management', () => {
  it('validates names, renames in place, keeps puzzles and stays empty after deleting the last set', async () => {
    const store = new PreviewPuzzleStore();
    const initialCount = (await store.counts()).total;
    const seeded = await store.woodpeckerSets();
    expect(seeded).toHaveLength(1);
    const second = await store.createWoodpecker({
      name: 'Fork sprint', source: 'lichess', size: 25, min_rating: null, max_rating: null, themes: [],
    });

    await expect(store.renameWoodpecker(seeded[0]!.id, '   ')).rejects.toThrow(/empty/);
    await expect(store.renameWoodpecker(seeded[0]!.id, 'ü'.repeat(81))).rejects.toThrow(/80/);
    await expect(store.renameWoodpecker(seeded[0]!.id, 'fork sprint')).rejects.toThrow(/already exists/);
    await expect(store.renameWoodpecker(999, 'Ghost')).rejects.toThrow(/unknown/);

    const renamed = await store.renameWoodpecker(seeded[0]!.id, '  Warm-up  ');
    expect(renamed.options.name).toBe('Warm-up');
    expect((await store.renameWoodpecker(seeded[0]!.id, 'warm-up')).options.name).toBe('warm-up');

    expect(await store.deleteWoodpecker(seeded[0]!.id)).toBe(true);
    expect(await store.deleteWoodpecker(seeded[0]!.id)).toBe(false);
    expect(await store.deleteWoodpecker(second.id)).toBe(true);
    expect(await store.woodpeckerSets()).toHaveLength(0);
    expect((await store.counts()).total).toBe(initialCount);
  });
});

describe('PracticeView repertoire rename and delete when open', () => {
  const rep: OpeningRepertoire = {
    id: 'repertoire:pgn:W:italian',
    name: 'Italian',
    color: 'w',
    source: 'pgn',
    max_plies: 12,
    updated_at: 1,
    positions: [],
  };

  it('puts rename and delete beside each repertoire on the home list and preserves the draft', async () => {
    const host = new FakeHost();
    const renderHome = vi.fn();
    const view = Object.assign(Object.create(PracticeView.prototype), {
      host,
      disposed: false,
      repertoires: [rep],
      statsRepertoire: rep,
      statsHtml: '',
      drill: null,
      session: null,
      deps: {
        source: {
          practiceRenameRepertoire: vi.fn(async (_id: string, name: string) => ({ ...rep, name })),
          practiceDeleteRepertoire: vi.fn(async () => true),
        },
      },
      renderHome,
    });
    const html = (view as unknown as { openingsHtml(): string }).openingsHtml();
    expect(html).toMatch(/data-action="drill"[^>]*>[\s\S]*data-action="play-opening"[^>]*>[\s\S]*data-action="rename-repertoire"/);
    expect(html).toContain('aria-label="More actions for Italian"');
    expect(html).toContain('data-action="delete-repertoire"');

    vi.spyOn(modal, 'openRenameModal').mockImplementation(async (opts) => {
      await opts.onSave('Italian Main');
      return true;
    });
    await (view as unknown as { renameRepertoire(id: string): Promise<void> }).renameRepertoire(rep.id);
    expect(view.repertoires[0].name).toBe('Italian Main');
    expect(view.statsRepertoire.name).toBe('Italian Main');
    expect(renderHome).toHaveBeenCalledOnce();
  });

  it('renames an active drill in place and updates selected explorer state', async () => {
    vi.spyOn(modal, 'openRenameModal').mockImplementation(async (opts) => {
      await opts.onSave('Italian Main');
      return true;
    });
    const host = new FakeHost();
    const view = Object.assign(Object.create(PracticeView.prototype), {
      host,
      disposed: false,
      repertoires: [rep],
      statsRepertoire: rep,
      drill: { repertoire: rep },
      deps: {
        source: { practiceRenameRepertoire: vi.fn(async (_id: string, name: string) => ({ ...rep, name })) },
      },
    });
    await view.renameRepertoire(rep.id);
    expect(view.repertoires[0].name).toBe('Italian Main');
    expect(view.statsRepertoire.name).toBe('Italian Main');
    expect(view.drill.repertoire.name).toBe('Italian Main');
    expect(host.querySelector('.practice-goal-banner h2').textContent).toBe('Italian Main');
  });

  it('confirms what is lost and cleanly closes an active drill on delete', async () => {
    const warning = vi.spyOn(modal, 'openWarningModal').mockImplementation(async (opts) => {
      expect(opts.danger).toBe(true);
      expect(opts.text).toMatch(/review schedules/i);
      expect(opts.text).toMatch(/games are not deleted/i);
      await opts.onConfirm();
      return true;
    });
    const stopSpeech = vi.fn();
    const disposeBoard = vi.fn();
    const go = vi.fn();
    const renderHome = vi.fn();
    const origLocation = globalThis.location;
    Object.defineProperty(globalThis, 'location', { value: { hash: `#/train/practice?repertoire=${rep.id}` }, configurable: true });
    try {
      const view = Object.assign(Object.create(PracticeView.prototype), {
        disposed: false,
        repertoires: [rep],
        statsRepertoire: rep,
        statsHtml: '<table></table>',
        drill: { repertoire: rep },
        board: { dispose: disposeBoard },
        busy: true,
        tab: 'endgames',
        stopClockLoop: vi.fn(),
        renderHome,
        deps: {
          stopSpeech,
          go,
          source: { practiceDeleteRepertoire: vi.fn(async () => true) },
        },
      });
      await view.deleteRepertoire(rep.id);
      expect(warning).toHaveBeenCalledOnce();
      expect(stopSpeech).toHaveBeenCalledOnce();
      expect(disposeBoard).toHaveBeenCalledOnce();
      expect(view.drill).toBeNull();
      expect(view.statsRepertoire).toBeNull();
      expect(view.repertoires).toHaveLength(0);
      expect(view.tab).toBe('openings');
      expect(renderHome).toHaveBeenCalledOnce();
      expect(go).toHaveBeenCalledWith({ name: 'train', section: 'practice' });
    } finally {
      Object.defineProperty(globalThis, 'location', { value: origLocation, configurable: true });
    }
  });
});

describe('WoodpeckerView rename and delete while training', () => {
  it('shows the menu on each set card and renames and deletes from the home list', async () => {
    vi.useFakeTimers();
    const first = makeSet(1, 'Morning');
    const second = makeSet(2, 'Evening');
    const sets = [first, second];
    const renameWoodpecker = vi.fn(async (id: number, name: string) => {
      const target = sets.find((set) => set.id === id)!;
      return { ...target, options: { ...target.options, name } };
    });
    const deleteWoodpecker = vi.fn(async (id: number) => {
      const at = sets.findIndex((set) => set.id === id);
      if (at < 0) return false;
      sets.splice(at, 1);
      return true;
    });
    vi.spyOn(modal, 'openRenameModal').mockImplementation(async (opts) => {
      await opts.onSave('Renamed');
      return true;
    });
    const warning = vi.spyOn(modal, 'openWarningModal').mockImplementation(async (opts) => {
      await opts.onConfirm();
      return true;
    });
    const host = new FakeHost();
    const dispose = mountWoodpecker(host as unknown as HTMLElement, {
      source: { woodpeckerSets: async () => [...sets], createWoodpecker: vi.fn(), saveWoodpecker: vi.fn(), renameWoodpecker, deleteWoodpecker },
      go: vi.fn(),
      toast: vi.fn(),
    } as never);
    await vi.advanceTimersByTimeAsync(0);
    expect(host.innerHTML).toContain('aria-label="More actions for Morning"');
    expect(host.innerHTML).toContain('aria-label="More actions for Evening"');
    expect(host.innerHTML.match(/data-action="rename-set"/g)).toHaveLength(2);
    expect(host.innerHTML.match(/data-action="delete-set"/g)).toHaveLength(2);

    host.click('rename-set', '1');
    await vi.advanceTimersByTimeAsync(0);
    expect(renameWoodpecker).toHaveBeenCalledWith(1, 'Renamed');
    expect(host.innerHTML).toContain('<h3>Renamed</h3>');

    host.click('delete-set', '1');
    await vi.advanceTimersByTimeAsync(0);
    expect(warning).toHaveBeenCalledOnce();
    expect(deleteWoodpecker).toHaveBeenCalledWith(1);
    expect(host.innerHTML).not.toContain('<h3>Renamed</h3>');
    expect(host.innerHTML).toContain('<h3>Evening</h3>');
    dispose();
  });

  it('pauses the clock during rename and updates the live header without losing time', async () => {
    vi.useFakeTimers();
    const active = makeSet(1, 'Original');
    const renameWoodpecker = vi.fn(async (id: number, name: string) => ({
      ...active, id, options: { ...active.options, name },
    }));
    vi.spyOn(modal, 'openRenameModal').mockImplementation(async (opts) => {
      vi.advanceTimersByTime(5000);
      await opts.onSave('Renamed set');
      return true;
    });
    const host = new FakeHost();
    const saveWoodpecker = vi.fn(async () => active);
    const dispose = mountWoodpecker(host as unknown as HTMLElement, {
      source: { woodpeckerSets: async () => [active], createWoodpecker: vi.fn(), saveWoodpecker, renameWoodpecker },
      go: vi.fn(),
      toast: vi.fn(),
    } as never);
    await vi.advanceTimersByTimeAsync(0);
    host.click('resume', '1');
    vi.advanceTimersByTime(1000);
    host.click('rename-set', '1');
    await vi.advanceTimersByTimeAsync(0);
    expect(renameWoodpecker).toHaveBeenCalledWith(1, 'Renamed set');
    expect(host.querySelector('.drill-banner').innerHTML).toContain('Renamed set');
    host.click('pause', '1');
    expect(saveWoodpecker).toHaveBeenCalledWith(expect.objectContaining({ elapsed_ms: 1500, solved: null }));
    dispose();
  });

  it('deletes the active set without saving a checkpoint and explains what is lost', async () => {
    vi.useFakeTimers();
    const active = makeSet(1, 'Endgames');
    const deleteWoodpecker = vi.fn(async () => true);
    const saveWoodpecker = vi.fn(async () => active);
    const warning = vi.spyOn(modal, 'openWarningModal').mockImplementation(async (opts) => {
      expect(opts.danger).toBe(true);
      expect(opts.text).toMatch(/cycles and progress/i);
      expect(opts.text).toMatch(/original puzzles and games are not deleted/i);
      await opts.onConfirm();
      return true;
    });
    const host = new FakeHost();
    const dispose = mountWoodpecker(host as unknown as HTMLElement, {
      source: { woodpeckerSets: async () => [active], createWoodpecker: vi.fn(), saveWoodpecker, deleteWoodpecker },
      go: vi.fn(),
      toast: vi.fn(),
    } as never);
    await vi.advanceTimersByTimeAsync(0);
    host.click('resume', '1');
    host.click('delete-set', '1');
    await vi.advanceTimersByTimeAsync(0);
    expect(warning).toHaveBeenCalledOnce();
    expect(deleteWoodpecker).toHaveBeenCalledWith(1);
    expect(host.innerHTML).toContain('New set');
    dispose();
    expect(saveWoodpecker).not.toHaveBeenCalled();
  });
});

describe('training set error localization', () => {
  it('translates rename validation errors into Spanish and German', () => {
    setLanguage('es');
    expect(localizeError('repertoire name cannot be empty')).toContain('nombre');
    expect(localizeError('repertoire name must be 80 characters or fewer')).toContain('80');
    expect(localizeError('a repertoire with that name already exists for this colour')).toContain('color');
    setLanguage('de');
    expect(localizeError('woodpecker set name cannot be empty')).toContain('Namen');
    expect(localizeError('woodpecker set name must be 80 characters or fewer')).toContain('80');
    expect(localizeError('a woodpecker set with that name already exists')).toContain('Satz');
  });
});
