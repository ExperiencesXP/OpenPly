import { afterEach, describe, expect, it, vi } from 'vitest';
import { PuzzleRushSession, RushTicker } from './puzzleRush';
import { puzzle } from './puzzles.test';

const pool = () => [
  puzzle({ id: 'one', rating: 1200 }),
  puzzle({ id: 'two', rating: 1600, moves: ['b1b8'] }),
  puzzle({ id: 'three', rating: 1800 }),
  puzzle({ id: 'four', rating: 2000 }),
];

afterEach(() => vi.useRealTimers());

describe('Puzzle Rush', () => {
  it('is deterministic, scores solves and ends on three strikes', () => {
    const a = PuzzleRushSession.start({ puzzles: pool(), seed: 7, now: 0, minutes: 3 });
    const b = PuzzleRushSession.start({ puzzles: pool(), seed: 7, now: 0, minutes: 3 });
    expect(a.snapshot(0).current?.puzzle.id).toBe(b.snapshot(0).current?.puzzle.id);
    const first = a.snapshot(0).current!;
    const solved = a.playMove(first.remaining[0]!, 100);
    expect(solved.solvedPuzzle).toBe(true);
    expect(solved.move?.cls).toBe('best');
    expect(solved.move?.after).not.toBe(a.snapshot(100).current?.fen);
    expect(a.snapshot(100).score).toBeGreaterThan(0);
    a.playMove('a1a2', 200);
    a.playMove('a1a2', 300);
    const last = a.playMove('a1a2', 400);
    expect(last.strikes).toBe(3);
    expect(last.move?.cls).toBe('miss');
    expect(last.finished).toBe(true);
    expect(a.snapshot(400).endReason).toBe('strikes');
  });

  it('ends on the timer with fake timers and supports an untimed survival run', () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const session = PuzzleRushSession.start({ puzzles: pool(), seed: 1, now: 0, minutes: 3 });
    const ticker = new RushTicker(session, () => Date.now());
    ticker.start();
    vi.advanceTimersByTime(180_000);
    ticker.stop();
    expect(session.snapshot(Date.now()).endReason).toBe('time');

    const survival = PuzzleRushSession.start({ puzzles: pool(), seed: 1, now: 0, minutes: null });
    expect(survival.snapshot(999_999_999).remainingMs).toBeNull();
    expect(survival.snapshot(999_999_999).status).toBe('running');
  });
});
