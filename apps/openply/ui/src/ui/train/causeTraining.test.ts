import { afterEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { AppSource } from '../../data/appTypes';
import type { Claim } from '../../data/insightsTypes';
import { PreviewPuzzleStore } from '../../data/previewPuzzles';
import type { Puzzle } from '../../data/puzzleTypes';
import { TauriSource } from '../../data/tauriSource';
import type { ReviewBundle } from '../../data/types';
import { t, tn } from '../../i18n';
import { claimFocus, focusToday, planCause, type TrainingFocus } from '../../logic/trainingToday';
import { trainSections, type TrainSectionDeps } from './registry';
import './today';

const board = vi.hoisted(() => ({ move: (_uci: string) => {} }));
vi.mock('./practice/board', () => ({
  PracticeBoard: class {
    constructor(_host: unknown, move: typeof board.move) { board.move = move; }
    update() {}
    dispose() {}
  },
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), Channel: class { onmessage: unknown = null; } }));

class Host extends EventTarget {
  innerHTML = '';
  dataset: Record<string, string> = {};
  nodes = new Map<string, { innerHTML: string; textContent: string }>();
  querySelector(selector: string) {
    if (!this.nodes.has(selector)) this.nodes.set(selector, { innerHTML: '', textContent: '' });
    return this.nodes.get(selector)!;
  }
  closest() { return this; }
  click(todayAction: string) {
    this.dataset = { todayAction };
    this.dispatchEvent(new Event('click'));
  }
}

const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const puzzle: Puzzle = {
  id: 'game:one:1', fen, convention: 'solver-first', moves: ['e2e4'], accepted_moves: [],
  rating: 1500, rating_deviation: 200, popularity: 0, plays: 0, themes: [],
  game_url: null, opening_tags: [], source: 'game', daily_date: null,
  origin: { game_id: 'one', ply: 1, opponent: 'o', player_color: 'w', mistake_class: 'blunder', blunder_cause: 'allowed_fork' },
};
const focus: TrainingFocus = { title: 'Forks', cause: 'allowed_fork', gameIds: ['one', 'two'] };

/** A source whose other training data is unrelated to the claim, to show none of it is used. */
function source(puzzles: Puzzle[], unavailable = 0) {
  return {
    causeTraining: vi.fn(async () => ({ puzzles, games: 2, unavailable })),
    recordPuzzleAttempt: vi.fn(async () => ({})),
    listPuzzles: vi.fn(async () => [{ ...puzzle, id: 'unrelated' }]),
    practiceRepertoires: vi.fn(async () => []),
    practiceLessons: vi.fn(async () => [{ id: 'lesson', category: 'basic_mates' }]),
    practiceOverview: vi.fn(async () => ({ progress: [] })),
    getInsights: vi.fn(async () => ({ claims: [] })),
    getBundle: vi.fn(),
    getGame: vi.fn(),
  };
}

function unrelatedCalls(data: ReturnType<typeof source>): number {
  return [data.listPuzzles, data.practiceRepertoires, data.practiceLessons, data.getInsights, data.getBundle, data.getGame]
    .reduce((calls, spy) => calls + spy.mock.calls.length, 0);
}

const disposers: (() => void)[] = [];
function mount(data: object, requested?: TrainingFocus): Host {
  if (requested) focusToday(requested);
  const host = new Host();
  const section = trainSections.find((candidate) => candidate.id === 'today')!;
  const dispose = section.mount(host as unknown as HTMLElement, { source: data, go: vi.fn(), toast: vi.fn() } as unknown as TrainSectionDeps);
  if (dispose) disposers.push(dispose);
  return host;
}
const shows = (host: Host, text: string) => vi.waitFor(() => expect(host.innerHTML).toContain(text));

afterEach(() => {
  for (const dispose of disposers.splice(0)) dispose();
  vi.clearAllMocks();
});

describe('Insights claim to training focus', () => {
  const claim = (id: string) => ({ id, family: 'errors', title: 'Title', example_ids: ['b'], game_ids: ['a', 'b'] }) as unknown as Claim;

  it('takes the exact cause from a cause claim and leaves other claims unfiltered', () => {
    expect(claimFocus(claim('errors:cause:allowed_fork'))).toMatchObject({ cause: 'allowed_fork', gameIds: ['b', 'a'] });
    expect(claimFocus(claim('errors:time:scramble'))).not.toHaveProperty('cause');
  });

  it('marks a cause it does not know instead of dropping the restriction', () => {
    for (const id of ['errors:cause:from_the_future', 'errors:cause:', 'errors:cause:toString', 'errors:cause:Allowed_Fork']) {
      expect(claimFocus(claim(id)).cause).toBeNull();
    }
  });
});

describe('cause session', () => {
  it('is built from the matching puzzles only', async () => {
    const data = source([puzzle]);
    const plan = await planCause(data as unknown as AppSource, focus);
    expect(plan).toEqual({ exercises: [{ kind: 'puzzle', puzzle }], games: 2, unavailable: 0 });
    expect(data.causeTraining).toHaveBeenCalledWith('allowed_fork', ['one', 'two']);
    expect(unrelatedCalls(data)).toBe(0);
  });

  it('plays a matching puzzle and records the attempt', async () => {
    const data = source([puzzle]);
    const host = mount(data, focus);
    await shows(host, tn('training.today.causeReady', 1));
    host.click('start');
    await vi.waitFor(() => expect(host.querySelector('.training-actions').innerHTML).toContain('data-today-action="next"'));
    board.move('e2e4');
    await vi.waitFor(() => expect(data.recordPuzzleAttempt).toHaveBeenCalledWith('game:one:1', true, 'today', false));
    expect(unrelatedCalls(data)).toBe(0);
  });

  it('says so when nothing matches, with no substitute exercises', async () => {
    const data = source([], 1);
    const host = mount(data, focus);
    await shows(host, t('training.today.causeEmpty'));
    expect(host.innerHTML).toContain(tn('training.today.causeUnavailable', 2, { value: 1 }));
    expect(host.innerHTML).not.toContain('data-today-action="start"');
    expect(unrelatedCalls(data)).toBe(0);
  });

  it('reports partly unreadable games beside the puzzles it did find', async () => {
    const host = mount(source([puzzle], 1), focus);
    await shows(host, tn('training.today.causeUnavailable', 2, { value: 1 }));
    expect(host.innerHTML).toContain('data-today-action="start"');
  });

  it('does not ask for anything when the cause or the source is unsupported', async () => {
    const data = source([puzzle]);
    await shows(mount(data, { ...focus, cause: null }), t('training.today.causeUnsupported'));
    expect(data.causeTraining).not.toHaveBeenCalled();
    const { causeTraining: _, ...older } = data;
    await shows(mount(older, focus), t('training.today.causeUnsupported'));
    expect(unrelatedCalls(data)).toBe(0);
  });

  it('keeps the cause when retrying, and leaves it only through Back to Today', async () => {
    const data = source([]);
    data.causeTraining.mockRejectedValueOnce(new Error('archive busy'));
    const host = mount(data, focus);
    await shows(host, 'archive busy');
    const focusHeading = vi.fn();
    Object.assign(host.querySelector('h2'), { focus: focusHeading });
    host.click('retry');
    await shows(host, t('training.today.causeEmpty'));
    await vi.waitFor(() => expect(focusHeading).toHaveBeenCalled());
    expect(data.causeTraining).toHaveBeenCalledTimes(2);
    expect(unrelatedCalls(data)).toBe(0);
    host.click('reload');
    await shows(host, t('training.today.findPuzzlesFromYourMistakes'));
    expect(data.listPuzzles).toHaveBeenCalled();
    expect(data.causeTraining).toHaveBeenCalledTimes(2);
  });

  it('leaves ordinary Today alone', async () => {
    const data = source([puzzle]);
    await shows(mount(data), t('training.today.findPuzzlesFromYourMistakes'));
    expect(data.causeTraining).not.toHaveBeenCalled();
  });
});

describe('cause selection in the data sources', () => {
  it('calls the desktop command with its argument names', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ puzzles: [], games: 1, unavailable: 0 });
    await new TauriSource().causeTraining('mate', ['one']);
    expect(invoke).toHaveBeenLastCalledWith('cause_training_puzzles', { cause: 'mate', game_ids: ['one'] });
  });

  it('selects only the owner\'s matching plies in the browser preview', () => {
    const ply = (number: number, color: 'w' | 'b', blunder_cause: string | null, cls = 'blunder') => ({
      ply: number, color, class: cls, uci: 'g1f3', best_pv: ['e2e4'], motifs: [],
      score_before: { kind: 'cp', value: 0 }, blunder_cause,
    });
    const bundle = (user_color: 'w' | null) => ({
      game: { id: 'one', user_color, url: null, opening: null, white: { name: 'a', rating: 1500 }, black: { name: 'b', rating: 1500 } },
      analysis: { plies: [
        ply(1, 'w', 'allowed_fork'), ply(2, 'b', 'allowed_fork'), ply(3, 'w', 'hung_piece'),
        ply(4, 'w', null), ply(5, 'w', 'allowed_fork', 'mistake'),
      ] },
      positions: [1, 2, 3, 4, 5].map((number) => ({ ply: number, fen_before: fen, lines: [] })),
    }) as unknown as ReviewBundle;
    const store = new PreviewPuzzleStore();
    const selected = store.generateForCause([bundle('w')], 'allowed_fork');
    expect(selected.map((item) => [item.origin?.ply, item.origin?.blunder_cause])).toEqual([[1, 'allowed_fork']]);
    expect(store.generateForCause([bundle('w')], 'mate')).toEqual([]);
    expect(store.generateForCause([bundle(null)], 'allowed_fork')).toEqual([]);
  });
});
