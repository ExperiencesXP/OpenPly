import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { emptyTotals, resetTrainingResults, type TrainingResult } from '../../data/trainingResults';
import type { WoodpeckerSet } from '../../data/puzzleTypes';
import { mountBlunderShield } from './blunder-shield/view';
import { mountWoodpecker } from './woodpecker/view';
import { chart, target } from './woodpecker/stats';
import type { TrainSectionDeps } from './registry';
import type { CoachExercise } from '../trainCoach';

const board = vi.hoisted(() => ({ update: vi.fn(), dispose: vi.fn(), move: (_uci: string) => {} }));
vi.mock('./practice/board', () => ({
  PracticeBoard: class {
    constructor(_host: HTMLElement, move: typeof board.move) { board.move = move; }
    update = board.update;
    dispose = board.dispose;
  },
}));

class Host extends EventTarget {
  innerHTML = '';
  dataset = {};
  nodes = new Map<string, { innerHTML: string; textContent: string; value: number }>();
  querySelector(selector: string) {
    if (!this.nodes.has(selector)) this.nodes.set(selector, { innerHTML: '', textContent: '', value: 0 });
    return this.nodes.get(selector)!;
  }
  closest() { return this; }
  click(action: string, value = 0) {
    this.dataset = { action, value: String(value), id: '1' };
    this.dispatchEvent(new Event('click'));
  }
}

const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const drill = {
  fen, game_id: 'test', ply: 1, safe: 'e2e4', trap: 'f2f3', refutation: ['e7e5', 'g2g4', 'd8h4'],
  note: { why: [{ kind: 'text', text: 'Weakens the diagonal.' }], better: [] },
};
const set: WoodpeckerSet = {
  id: 1, options: { size: 25, source: 'game', themes: [], min_rating: null, max_rating: null },
  cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 500, last_played: null }],
  puzzle: {
    id: 'one', fen, convention: 'solver-first', moves: ['e2e4', 'e7e5', 'g1f3'], accepted_moves: [],
    rating: 1500, rating_deviation: 80, popularity: 90, plays: 10, themes: [],
    game_url: null, opening_tags: [], source: 'game', origin: null, daily_date: null,
  },
  step: 0, pending_ms: 500,
};

function setup(source: object, mount = mountBlunderShield, coach?: TrainSectionDeps['coach']) {
  const host = new Host();
  const go = vi.fn();
  const dispose = mount(host as unknown as HTMLElement, { source, go, toast: vi.fn(), coach } as TrainSectionDeps);
  return { host, go, dispose };
}

beforeEach(() => {
  resetTrainingResults();
  vi.useFakeTimers();
  vi.spyOn(Math, 'random').mockReturnValue(0);
});
afterEach(() => {
  vi.clearAllMocks();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('Blunder Shield', () => {
  it('draws both candidates, scores once, and refutes the trap even on a correct answer', async () => {
    const { host, go, dispose } = setup({ blunderShield: async () => [drill] });
    await Promise.resolve();
    host.click('time', 10);
    host.click('start');
    expect(board.update.mock.lastCall![0].arrows).toEqual([
      { uci: 'e2e4', brush: 'blue' }, { uci: 'f2f3', brush: 'orange' },
    ]);
    vi.advanceTimersByTime(2000);
    expect(host.querySelector('[role="timer"]').textContent).toBe('8s');
    host.click('choose', 0);
    host.click('choose', 1);
    expect(host.querySelector('[data-streak]').textContent).toBe('Streak · 1');
    expect(host.querySelector('.practice-coach').innerHTML).toContain('e5 g4 Qh4#');
    expect(host.querySelector('.practice-coach').innerHTML).toContain('Weakens the diagonal.');
    expect(board.update.mock.lastCall![0]).toMatchObject({ lastMove: 'f2f3', arrows: [{ uci: 'e7e5', brush: 'red' }] });
    expect(vi.getTimerCount()).toBe(0);
    host.click('game');
    expect(go).toHaveBeenCalledWith({ name: 'review', gameId: 'test', ply: 1 });
    vi.mocked(Math.random).mockReturnValue(0.9);
    host.click('next');
    host.click('choose', 0);
    expect(host.querySelector('[data-streak]').textContent).toBe('Streak · 0');
    host.click('next');
    vi.advanceTimersByTime(10000);
    expect(host.querySelector('.practice-coach').innerHTML).toContain('Time’s up');
    host.click('next');
    dispose();
    expect(vi.getTimerCount()).toBe(0);
    expect(board.dispose).toHaveBeenCalledTimes(4);
  });

  it('saves each answer with its game, result and time, and shows the running total', async () => {
    const recordTrainingResult = vi.fn(async (_result: TrainingResult) => true);
    const trainingTotals = async () => ({ ...emptyTotals(), completed: 3, solved: 1 });
    const { host, dispose } = setup({ blunderShield: async () => [drill], recordTrainingResult, trainingTotals });
    await vi.advanceTimersByTimeAsync(0);
    expect(host.querySelector('[data-shield-totals]').textContent).toBe('3 traps practised · 33% avoided');
    host.click('time', 10);
    host.click('start');
    vi.advanceTimersByTime(2000);
    host.click('choose', 0);
    host.click('choose', 1);
    host.click('next');
    vi.advanceTimersByTime(10000);
    await vi.advanceTimersByTimeAsync(0);
    const saved = recordTrainingResult.mock.calls.map(([result]) => result);
    expect(saved).toMatchObject([
      { section: 'blunder_shield', drill_id: 'game:test:shield:1', game_id: 'test', ply: 1, solved: true, elapsed_ms: 2000 },
      { solved: false, elapsed_ms: 10000, details: { limit_ms: 10000 } },
    ]);
    expect(new Set(saved.map((result) => result.id)).size).toBe(2);
    host.click('end');
    expect(host.innerHTML).toContain('5 traps practised · 40% avoided');
    dispose();
  });

  it('ignores a delayed result after switching tabs', async () => {
    const { host, dispose } = setup({ blunderShield: async () => [drill] });
    dispose();
    host.innerHTML = 'Next tab';
    await Promise.resolve();
    expect(host.innerHTML).toBe('Next tab');
  });
});

describe('Woodpecker Method', () => {
  it('checkpoints an unfinished line on disposal and excludes time spent away', async () => {
    const saveWoodpecker = vi.fn(async () => set);
    const source = { woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker };
    const { host, dispose } = setup(source, mountWoodpecker);
    await Promise.resolve();
    host.click('resume');
    vi.advanceTimersByTime(1500);
    board.move('e2e4');
    expect(host.querySelector('[role="timer"]').textContent).toBe('0:02.0');
    expect(saveWoodpecker).toHaveBeenCalledWith(expect.objectContaining({ step: 1, elapsed_ms: 2000, solved: null }));
    vi.advanceTimersByTime(250);
    dispose();
    expect(vi.getTimerCount()).toBe(0);
    await vi.advanceTimersByTimeAsync(0); // The checkpoint waits for the save of the move before it.
    expect(saveWoodpecker).toHaveBeenCalledWith({ set_id: 1, cycle: 1, slot: 0, elapsed_ms: 2250, step: 1, solved: null });
    vi.advanceTimersByTime(60000);
    const resumed = setup({ ...source, woodpeckerSets: async () => [{ ...set, step: 1, pending_ms: 2250 }] }, mountWoodpecker);
    await Promise.resolve();
    resumed.host.click('resume');
    vi.advanceTimersByTime(1000);
    board.move('g1f3');
    expect(saveWoodpecker).toHaveBeenLastCalledWith(expect.objectContaining({ solved: true, elapsed_ms: 3250 }));
    expect(vi.getTimerCount()).toBe(0);
    resumed.dispose();
    expect(saveWoodpecker).toHaveBeenCalledTimes(3);
  });

  it('sends the result only after the step before it is saved', async () => {
    let stepSaved = (_set: WoodpeckerSet) => {};
    const saveWoodpecker = vi.fn()
      .mockImplementationOnce(() => new Promise<WoodpeckerSet>((resolve) => { stepSaved = resolve; }))
      .mockResolvedValue(set);
    const { host, dispose } = setup({ woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker }, mountWoodpecker);
    await Promise.resolve();
    host.click('resume');
    board.move('e2e4');
    board.move('g1f3');
    await vi.advanceTimersByTimeAsync(0);
    expect(saveWoodpecker).toHaveBeenCalledTimes(1);
    stepSaved(set);
    await vi.advanceTimersByTimeAsync(0);
    expect(saveWoodpecker.mock.calls.map(([progress]) => progress.solved)).toEqual([null, true]);
    dispose();
  });

  it('counts a miss once, freezes time on failure and retries the same write', async () => {
    const saveWoodpecker = vi.fn().mockRejectedValueOnce(new Error('database busy')).mockResolvedValue(set);
    const { host, dispose } = setup({ woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker }, mountWoodpecker);
    await Promise.resolve();
    host.click('resume');
    board.move('f2f3');
    // The move is offered to the engine for a grade first; there is none here.
    await vi.advanceTimersByTimeAsync(0);
    expect(host.querySelector('.drill-actions').innerHTML).toContain('database busy');
    vi.advanceTimersByTime(3000);
    host.click('retry');
    expect(saveWoodpecker.mock.calls[0]![0]).toMatchObject({ solved: false, elapsed_ms: 500 });
    expect(saveWoodpecker.mock.calls[1]).toEqual(saveWoodpecker.mock.calls[0]);
    dispose();
  });

  it('takes a strong move that is not the answer back without a miss or lost time', async () => {
    const saveWoodpecker = vi.fn().mockResolvedValue(set);
    let grade = 'excellent';
    const practiceCoachMove = vi.fn(() => new Promise((resolve) => setTimeout(() => resolve({ class: grade }), 800)));
    const { host, dispose } = setup({ woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker, practiceCoachMove } as never, mountWoodpecker);
    await Promise.resolve();
    host.click('resume');
    board.move('f2f3');
    board.move('a2a3');
    await vi.advanceTimersByTimeAsync(5000);
    expect(practiceCoachMove).toHaveBeenCalledTimes(1);
    expect(saveWoodpecker).not.toHaveBeenCalled();
    grade = 'mistake';
    board.move('f2f3');
    await vi.advanceTimersByTimeAsync(800);
    expect(saveWoodpecker).toHaveBeenCalledTimes(1);
    // 5 s passed since the first move, 2.3 s of them waiting for the grade and the badge.
    expect(saveWoodpecker.mock.calls[0]![0]).toMatchObject({ solved: false, elapsed_ms: set.pending_ms + 2700 });
    dispose();
  });

  it('halves the first cycle time and charts speed and accuracy across completed cycles', () => {
    const history = { ...set, cycles: [
      { cycle: 1, completed: 25, solved: 20, elapsed_ms: 120000, last_played: 1 },
      { cycle: 2, completed: 25, solved: 25, elapsed_ms: 75000, last_played: 2 },
      { ...set.cycles[0]!, cycle: 3 },
    ] };
    expect(target(history)).toBe('Target · 0:30.0');
    expect(chart(history)).toContain('80%');
    expect(chart(history)).toContain('12.5');
    expect(chart(history)).toContain('20.0');
  });
});

describe('Ask Coach in Train', () => {
  /** What the coach is showing right now, or null. */
  function coachSpy() {
    const spy = { now: null as CoachExercise | null, show(exercise: CoachExercise) { spy.now = exercise; }, hide() { spy.now = null; } };
    return spy;
  }

  it('waits for the answer in Blunder Shield and leaves with the drill', async () => {
    const coach = coachSpy();
    const { host, dispose } = setup({ blunderShield: async () => [drill] }, mountBlunderShield, coach);
    await Promise.resolve();
    host.click('time', 10);
    host.click('start');
    expect(coach.now).toBeNull();
    host.click('choose', 1);
    expect(coach.now).toMatchObject({ fen, solution: ['e2e4'], solved: false, gameId: 'test', ply: 1 });
    host.click('next');
    expect(coach.now).toBeNull();
    dispose();
  });

  it('waits for the end of a Woodpecker puzzle', async () => {
    const coach = coachSpy();
    const source = { woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker: vi.fn(async () => set) };
    const { host, dispose } = setup(source, mountWoodpecker, coach);
    await Promise.resolve();
    host.click('resume');
    board.move('e2e4');
    expect(coach.now).toBeNull();
    board.move('g1f3');
    expect(coach.now).toMatchObject({ key: 'puzzle:one', fen, solution: ['e2e4', 'e7e5', 'g1f3'], solved: true, gameId: null });
    dispose();
  });
});

it.each([mountBlunderShield, mountWoodpecker])('explains unavailable desktop storage', (mount) => {
  const { host, dispose } = setup({}, mount);
  expect(host.innerHTML).toContain('desktop app');
  dispose();
});
