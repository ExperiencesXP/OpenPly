import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Puzzle } from '../../data/puzzleTypes';
import { DEFAULT_SETTINGS } from '../../data/types';
import { en } from '../../i18n/messages';
import type { CoachExercise } from '../trainCoach';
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

class Host extends EventTarget {
  innerHTML = '';
  dataset: Record<string, string> = {};
  nodes = new Map<string, { innerHTML: string; textContent: string; hidden?: boolean }>();
  querySelector(selector: string) {
    if (!this.nodes.has(selector)) this.nodes.set(selector, { innerHTML: '', textContent: '' });
    return this.nodes.get(selector)!;
  }
  closest() { return this; }
  setAttribute() {}
  click(todayAction: string) {
    this.dataset = { todayAction };
    this.dispatchEvent(new Event('click'));
  }
  get says() { return this.querySelector('.today-coach p').textContent; }
}

const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const puzzle: Puzzle = {
  id: 'one', fen, convention: 'solver-first', moves: ['e2e4'], accepted_moves: [],
  rating: 1000, rating_deviation: 80, popularity: 0, plays: 0, themes: ['short', 'fork', 'master', 'oneMove'],
  game_url: null, opening_tags: [], source: 'lichess_starter', daily_date: null, origin: null,
};

function mount(overrides: object = {}) {
  const host = new Host();
  const shown: CoachExercise[] = [];
  const coach = { visible: false, show(x: CoachExercise) { shown.push(x); this.visible = true; }, hide() { this.visible = false; } };
  const source = {
    practiceRepertoires: async () => [], practiceLessons: async () => [], practiceOverview: async () => ({ progress: [] }),
    practiceDueReviews: async () => [], getInsights: async () => ({ claims: [] }),
    listPuzzles: async (query: { unscheduled?: boolean }) => query.unscheduled ? [puzzle] : [],
    recordPuzzleAttempt: vi.fn(async (_id: string, solved: boolean) => ({ due_at: solved ? null : Date.UTC(2026, 0, 10, 12) })),
    ...overrides,
  };
  const section = trainSections.find((candidate) => candidate.id === 'today')!;
  const dispose = section.mount(host as unknown as HTMLElement, {
    source, coach, go: vi.fn(), toast: vi.fn(), getSettings: () => DEFAULT_SETTINGS,
  } as unknown as TrainSectionDeps)!;
  disposers.push(dispose);
  return { host, coach, shown, source };
}
const disposers: (() => void)[] = [];
const ready = (host: Host) => vi.waitFor(() => expect(host.innerHTML).toContain('data-today-action="start"'));
const playing = (host: Host) => vi.waitFor(() => expect(host.querySelector('.training-actions').innerHTML).toContain('next'));

beforeEach(() => {
  const storage = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (key: string) => storage.get(key) ?? null, setItem: storage.set.bind(storage) });
});
afterEach(() => {
  for (const dispose of disposers.splice(0)) dispose();
  vi.unstubAllGlobals();
});

describe('the coach through a session in Today', () => {
  it('opens, reacts and closes, and offers Ask Coach only once the solution is out', async () => {
    const { host, coach, shown, source } = mount();
    await ready(host);
    await vi.waitFor(() => expect(host.says).toBe(en['todayCoach.open.classic.new']));
    host.click('start');
    await playing(host);
    expect(host.says).toBe('');
    board.move('a2a3');
    await vi.waitFor(() => expect(host.says).toBe(en['todayCoach.react.classic.missed1']));
    expect(shown).toHaveLength(0);
    host.click('reveal');
    await vi.waitFor(() => expect(coach.visible).toBe(true));
    expect(host.says).toBe(en['todayCoach.react.classic.shown']);
    expect(shown.at(-1)).toMatchObject({ key: 'puzzle:one', fen, solution: ['e2e4'], solved: false });
    shown.at(-1)!.again!();
    expect(coach.visible).toBe(false);
    board.move('e2e4');
    await vi.waitFor(() => expect(host.says).toBe(en['todayCoach.react.classic.retried']));
    expect(source.recordPuzzleAttempt).toHaveBeenCalledTimes(1);
    host.click('next');
    await vi.waitFor(() => expect(host.says).toContain('1 position comes back'));
    expect(coach.visible).toBe(false);
    expect(host.innerHTML).toContain('Fork');
    for (const label of ['Short', 'Master', 'One Move']) expect(host.innerHTML).not.toContain(label);
  });

  it('counts its puzzles for the rating only when that was on at the start', async () => {
    const play = async (switchOn: boolean) => {
      localStorage.setItem('openply.puzzles.rated.today', 'off');
      const { host, source } = mount();
      await ready(host);
      expect(host.innerHTML).toContain('aria-checked="false" data-today-action="rated"');
      if (switchOn) host.click('rated');
      host.click('start');
      await playing(host);
      expect(host.innerHTML.includes(en['training.puzzles.notRated'])).toBe(!switchOn);
      // The switch belongs to the next session now.
      host.click('rated');
      board.move('e2e4');
      await vi.waitFor(() => expect(source.recordPuzzleAttempt).toHaveBeenCalledWith('one', true, 'today', switchOn));
    };
    await play(false);
    await play(true);
  });

  it('stays quiet, Ask Coach included, when its comments are off', async () => {
    localStorage.setItem('openply.today.coach', 'off');
    const { host, shown } = mount();
    await ready(host);
    expect(host.says).toBe('');
    host.click('start');
    await playing(host);
    board.move('e2e4');
    await vi.waitFor(() => expect(host.querySelector('.training-feedback').textContent).toContain('Solved'));
    expect(host.says).toBe('');
    expect(host.querySelector('.today-coach').hidden).toBe(true);
    host.click('next');
    await vi.waitFor(() => expect(host.innerHTML).toContain('Session complete'));
    expect(host.says).toBe('');
    expect(shown).toHaveLength(0);
  });

  it('shows Ask Coach the prepared move after a repertoire review', async () => {
    const { host, shown } = mount({
      listPuzzles: async () => [],
      practiceRepertoires: async () => [{ id: 'rep', name: 'London', color: 'w' }],
      practiceDueReviews: async () => [{ fen, uci: 'd2d4' }],
      practiceReviewMove: async () => ({ due_at: null }),
    });
    await ready(host);
    host.click('start');
    await playing(host);
    board.move('e2e4');
    await vi.waitFor(() => expect(shown.at(-1)).toMatchObject({ solution: ['d2d4'], solved: false }));
  });
});
