import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Puzzle, WoodpeckerSet } from '../../../data/puzzleTypes';
import { DEFAULT_SETTINGS } from '../../../data/types';
import { playPuzzleMove, showPuzzleSolution, startPuzzle } from '../../../logic/puzzles';
import type { CoachExercise } from '../../trainCoach';
import { trainSections, type TrainSectionDeps } from '../registry';
import { mountWoodpecker } from '../woodpecker/view';
import '../today';
import {
  playSolution,
  SOLUTION_START_MS,
  SOLUTION_STEP_MS,
  solutionLineMarkup,
  solutionPosition,
  updateSolutionLine,
} from './solutionPlayback';

const boardSpy = vi.hoisted(() => ({
  updates: [] as Array<{ fen: string; lastMove: string | null; interactive: boolean }>,
  move: (_uci: string) => {},
  dispose: vi.fn(),
}));

vi.mock('../practice/board', () => ({
  PracticeBoard: class {
    constructor(_host: unknown, move: typeof boardSpy.move) { boardSpy.move = move; }
    update(state: { fen: string; lastMove: string | null; interactive: boolean }) {
      boardSpy.updates.push({ fen: state.fen, lastMove: state.lastMove, interactive: state.interactive });
    }
    dispose() { boardSpy.dispose(); }
  },
}));

const multiMovePuzzle: Puzzle = {
  id: 'playback-multi',
  fen: '4k3/8/8/8/8/8/4P3/4K3 w - - 0 1',
  convention: 'solver-first',
  moves: ['e2e3', 'e8d8', 'e3e4'],
  accepted_moves: [],
  rating: 1400,
  rating_deviation: 80,
  popularity: 90,
  plays: 10,
  themes: ['endgame'],
  game_url: null,
  opening_tags: [],
  source: 'lichess_starter',
  origin: null,
  daily_date: null,
};

const setupPuzzle: Puzzle = {
  ...multiMovePuzzle,
  id: 'playback-setup',
  convention: 'opponent-first',
  moves: ['e2e3', 'e8d8', 'e3e4', 'd8c8'],
};

class MockHost extends EventTarget {
  innerHTML = '';
  dataset: Record<string, string> = {};
  nodes = new Map<string, { innerHTML: string; textContent: string; hidden?: boolean }>();
  querySelector(selector: string) {
    if (!this.nodes.has(selector)) this.nodes.set(selector, { innerHTML: '', textContent: '' });
    return this.nodes.get(selector)!;
  }
  closest() { return this; }
  setAttribute() {}
  click(attrs: Record<string, string>) {
    this.dataset = attrs;
    this.dispatchEvent(new Event('click'));
  }
}

beforeEach(() => {
  boardSpy.updates = [];
  boardSpy.dispose.mockClear();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.clearAllTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('playSolution timing and cancellation', () => {
  it('starts at ply 0 and advances one move at a time until the final ply', () => {
    const steps: number[] = [];
    const playingStates: boolean[] = [];
    const run = playSolution(3, (ply) => {
      steps.push(ply);
      playingStates.push(run.playing);
    }, { reducedMotion: false });

    expect(run.ply).toBe(0);
    expect(run.playing).toBe(true);
    expect(steps).toEqual([]);

    vi.advanceTimersByTime(SOLUTION_START_MS - 1);
    expect(steps).toEqual([]);

    vi.advanceTimersByTime(1);
    expect(steps).toEqual([1]);
    expect(run.ply).toBe(1);
    expect(run.playing).toBe(true);

    vi.advanceTimersByTime(SOLUTION_STEP_MS - 1);
    expect(steps).toEqual([1]);

    vi.advanceTimersByTime(1);
    expect(steps).toEqual([1, 2]);
    expect(run.ply).toBe(2);
    expect(run.playing).toBe(true);

    vi.advanceTimersByTime(SOLUTION_STEP_MS);
    expect(steps).toEqual([1, 2, 3]);
    expect(playingStates).toEqual([true, true, false]);
    expect(run.ply).toBe(3);
    expect(run.playing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);

    vi.advanceTimersByTime(SOLUTION_STEP_MS * 5);
    expect(steps).toEqual([1, 2, 3]);
  });

  it('plays a single-move solution after the start beat and clears timers', () => {
    const steps: number[] = [];
    const run = playSolution(1, (ply) => steps.push(ply), { reducedMotion: false });
    expect(run.ply).toBe(0);
    expect(run.playing).toBe(true);
    vi.advanceTimersByTime(SOLUTION_START_MS);
    expect(steps).toEqual([1]);
    expect(run.ply).toBe(1);
    expect(run.playing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('cancels cleanly before the first move, mid-line, or from inside onStep', () => {
    const earlySteps: number[] = [];
    const early = playSolution(3, (ply) => earlySteps.push(ply), { reducedMotion: false });
    early.stop();
    early.stop(); // idempotent
    expect(early.playing).toBe(false);
    expect(early.ply).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(5000);
    expect(earlySteps).toEqual([]);

    const midSteps: number[] = [];
    const mid = playSolution(4, (ply) => midSteps.push(ply), { reducedMotion: false });
    vi.advanceTimersByTime(SOLUTION_START_MS);
    expect(midSteps).toEqual([1]);
    mid.stop();
    expect(mid.playing).toBe(false);
    expect(mid.ply).toBe(1);
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(5000);
    expect(midSteps).toEqual([1]);

    const insideSteps: number[] = [];
    const inside = playSolution(4, (ply) => {
      insideSteps.push(ply);
      if (ply === 2) inside.stop();
    }, { reducedMotion: false });
    vi.advanceTimersByTime(SOLUTION_START_MS + SOLUTION_STEP_MS * 3);
    expect(insideSteps).toEqual([1, 2]);
    expect(inside.playing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('skips automatic playback under prefers-reduced-motion and lands on ply 1', () => {
    vi.stubGlobal('matchMedia', () => ({ matches: true }));
    const steps: number[] = [];
    const run = playSolution(5, (ply) => steps.push(ply));
    expect(run.ply).toBe(1);
    expect(run.playing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(10000);
    expect(steps).toEqual([]);

    const empty = playSolution(0, (ply) => steps.push(ply));
    expect(empty.ply).toBe(0);
    expect(empty.playing).toBe(false);

    const invalid = playSolution(Number.NaN, (ply) => steps.push(ply), { reducedMotion: false });
    expect(invalid.ply).toBe(0);
    expect(invalid.playing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('computes startFen and per-ply positions with clamping', () => {
    const revealed = showPuzzleSolution(startPuzzle(setupPuzzle));
    expect(solutionPosition(revealed, 0)).toEqual({ fen: revealed.startFen, lastMove: 'e2e3' });
    expect(solutionPosition(revealed, -2)).toEqual({ fen: revealed.startFen, lastMove: 'e2e3' });
    expect(solutionPosition(revealed, 1)).toEqual({ fen: revealed.played[0]!.after, lastMove: 'e8d8' });
    expect(solutionPosition(revealed, 2)).toEqual({ fen: revealed.played[1]!.after, lastMove: 'e3e4' });
    expect(solutionPosition(revealed, 99)).toEqual({ fen: revealed.played.at(-1)!.after, lastMove: 'd8c8' });
    expect(solutionLineMarkup(revealed, 1, 'data-today-action')).toContain('data-today-action="step" data-ply="1" aria-current="true"');
    // Guarded against non-DOM mock containers.
    expect(() => updateSolutionLine(null, 1, 3)).not.toThrow();
  });
});

describe('Today and Woodpecker solution playback integration', () => {
  it('Today plays the solution from startFen after a wrong move, records one miss immediately, and cancels on step/dispose', async () => {
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => storage.get(k) ?? null, setItem: storage.set.bind(storage) });
    vi.stubGlobal('matchMedia', () => ({ matches: false }));

    const host = new MockHost();
    const shown: CoachExercise[] = [];
    const coach = { show(x: CoachExercise) { shown.push(x); }, hide() {} };
    const recordPuzzleAttempt = vi.fn(async () => ({ due_at: null }));
    const source = {
      practiceRepertoires: async () => [],
      practiceLessons: async () => [],
      practiceOverview: async () => ({ progress: [] }),
      practiceDueReviews: async () => [],
      getInsights: async () => ({ claims: [] }),
      listPuzzles: async (query: { unscheduled?: boolean }) => query.unscheduled ? [multiMovePuzzle] : [],
      recordPuzzleAttempt,
    };
    const today = trainSections.find((s) => s.id === 'today')!;
    const dispose = today.mount(host as unknown as HTMLElement, {
      source, coach, go: vi.fn(), toast: vi.fn(), getSettings: () => DEFAULT_SETTINGS,
    } as unknown as TrainSectionDeps)!;

    await vi.advanceTimersByTimeAsync(0);
    host.click({ todayAction: 'start' });
    await vi.advanceTimersByTimeAsync(0);

    // Play a wrong move first so the board leaves startFen.
    boardSpy.move('e1f1');
    await vi.advanceTimersByTimeAsync(0);
    expect(recordPuzzleAttempt).toHaveBeenCalledTimes(1);
    expect(shown).toHaveLength(0);

    const revealed = showPuzzleSolution(startPuzzle(multiMovePuzzle));
    boardSpy.updates = [];
    host.click({ todayAction: 'reveal' });
    await vi.advanceTimersByTimeAsync(0);

    // Miss was recorded once, Ask Coach appeared immediately, and board reset to startFen (ply 0).
    expect(recordPuzzleAttempt).toHaveBeenCalledTimes(1);
    expect(shown).toHaveLength(1);
    expect(boardSpy.updates.at(-1)?.fen).toBe(revealed.startFen);
    expect(host.querySelector('.training-solution').innerHTML).toContain('data-ply="1"');

    // Playback advances move 1, then move 2.
    vi.advanceTimersByTime(SOLUTION_START_MS);
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[0]!.after, lastMove: 'e2e3' });
    vi.advanceTimersByTime(SOLUTION_STEP_MS);
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[1]!.after, lastMove: 'e8d8' });

    // Stepping during playback cancels the remaining timer cleanly.
    host.click({ todayAction: 'step', ply: '0' });
    expect(boardSpy.updates.at(-1)?.fen).toBe(revealed.startFen);
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(SOLUTION_STEP_MS * 3);
    expect(boardSpy.updates.at(-1)?.fen).toBe(revealed.startFen);

    dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('Today respects prefers-reduced-motion: lands on ply 1 with no timers and allows manual stepping', async () => {
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => storage.get(k) ?? null, setItem: storage.set.bind(storage) });
    vi.stubGlobal('matchMedia', () => ({ matches: true }));

    const host = new MockHost();
    const today = trainSections.find((s) => s.id === 'today')!;
    const dispose = today.mount(host as unknown as HTMLElement, {
      source: {
        practiceRepertoires: async () => [],
        practiceLessons: async () => [],
        practiceOverview: async () => ({ progress: [] }),
        practiceDueReviews: async () => [],
        getInsights: async () => ({ claims: [] }),
        listPuzzles: async (query: { unscheduled?: boolean }) => query.unscheduled ? [multiMovePuzzle] : [],
        recordPuzzleAttempt: vi.fn(async () => ({ due_at: null })),
      },
      go: vi.fn(),
      toast: vi.fn(),
      getSettings: () => DEFAULT_SETTINGS,
    } as unknown as TrainSectionDeps)!;

    await vi.advanceTimersByTimeAsync(0);
    host.click({ todayAction: 'start' });
    await vi.advanceTimersByTimeAsync(0);

    const revealed = showPuzzleSolution(startPuzzle(multiMovePuzzle));
    boardSpy.updates = [];
    host.click({ todayAction: 'reveal' });
    await vi.advanceTimersByTimeAsync(0);

    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[0]!.after, lastMove: 'e2e3' });
    expect(vi.getTimerCount()).toBe(0);
    host.click({ todayAction: 'step', ply: '2' });
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[1]!.after, lastMove: 'e8d8' });

    dispose();
  });

  it('Woodpecker plays the solution from startFen on Show solution and cancels cleanly on Next or dispose', async () => {
    vi.stubGlobal('matchMedia', () => ({ matches: false }));
    const set: WoodpeckerSet = {
      id: 1,
      options: { size: 25, source: 'game', themes: [], min_rating: null, max_rating: null },
      cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 500, last_played: null }],
      puzzle: multiMovePuzzle,
      step: 1, // Resumed part-way through the puzzle.
      pending_ms: 500,
    };
    const saveWoodpecker = vi.fn(async () => ({ ...set, step: 0 }));
    const host = new MockHost();
    const shown: CoachExercise[] = [];
    const coach = { show(x: CoachExercise) { shown.push(x); }, hide() {} };
    const dispose = mountWoodpecker(host as unknown as HTMLElement, {
      source: { woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker },
      go: vi.fn(),
      toast: vi.fn(),
      coach,
    } as unknown as TrainSectionDeps);

    await vi.advanceTimersByTimeAsync(0);
    host.click({ action: 'resume', id: '1' });
    const mid = playPuzzleMove(startPuzzle(multiMovePuzzle), 'e2e3');
    expect(boardSpy.updates.at(-1)?.fen).toBe(mid.fen);

    const revealed = showPuzzleSolution(mid);
    boardSpy.updates = [];
    host.click({ action: 'reveal' });
    await vi.advanceTimersByTimeAsync(0);

    // Recorded miss immediately, Ask Coach visible, board reset to startFen (ply 0).
    expect(saveWoodpecker).toHaveBeenCalledTimes(1);
    expect(saveWoodpecker).toHaveBeenCalledWith(expect.objectContaining({ solved: false }));
    expect(shown).toHaveLength(1);
    expect(boardSpy.updates.at(-1)?.fen).toBe(revealed.startFen);

    // Advance to move 1 (intermediate position), then click Next during playback.
    vi.advanceTimersByTime(SOLUTION_START_MS);
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[0]!.after, lastMove: 'e2e3' });

    const beforeNextCount = boardSpy.updates.length;
    host.click({ action: 'next' });
    // Next loads the new puzzle immediately without waiting for playback.
    expect(boardSpy.updates.length).toBeGreaterThan(beforeNextCount);
    expect(boardSpy.updates.at(-1)?.interactive).toBe(true);

    // Disposing clears both the Woodpecker clock and any playback timers.
    dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('Woodpecker plays solution after a wrong move and releases Arrow keys after returning home', async () => {
    vi.stubGlobal('matchMedia', () => ({ matches: false }));
    const doc = new EventTarget();
    vi.stubGlobal('document', doc);
    const set: WoodpeckerSet = {
      id: 1,
      options: { size: 25, source: 'game', themes: [], min_rating: null, max_rating: null },
      cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 500, last_played: null }],
      puzzle: setupPuzzle,
      step: 0,
      pending_ms: 500,
    };
    const saveWoodpecker = vi.fn(async () => set);
    const host = new MockHost();
    const dispose = mountWoodpecker(host as unknown as HTMLElement, {
      source: { woodpeckerSets: async () => [set], createWoodpecker: vi.fn(), saveWoodpecker },
      go: vi.fn(),
      toast: vi.fn(),
    } as unknown as TrainSectionDeps);

    await vi.advanceTimersByTimeAsync(0);
    host.click({ action: 'resume', id: '1' });

    const revealed = showPuzzleSolution(startPuzzle(setupPuzzle));
    boardSpy.updates = [];
    // Wrong move triggers finish(false) and plays solution from startFen (after opponent setup e2e3).
    boardSpy.move('e8f8');
    await vi.advanceTimersByTimeAsync(0);
    expect(saveWoodpecker).toHaveBeenCalledTimes(1);
    expect(saveWoodpecker).toHaveBeenCalledWith(expect.objectContaining({ solved: false }));
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.startFen, lastMove: 'e2e3' });

    vi.advanceTimersByTime(SOLUTION_START_MS);
    expect(boardSpy.updates.at(-1)).toMatchObject({ fen: revealed.played[0]!.after, lastMove: 'e8d8' });

    // Returning to My sets stops playback and stops intercepting ArrowLeft/ArrowRight.
    host.click({ action: 'back' });
    expect(vi.getTimerCount()).toBe(0);
    const arrow = Object.assign(new Event('keydown', { cancelable: true }), { key: 'ArrowRight' });
    doc.dispatchEvent(arrow);
    expect(arrow.defaultPrevented).toBe(false);

    dispose();
  });
});
