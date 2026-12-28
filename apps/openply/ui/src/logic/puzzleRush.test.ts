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

  it('fills the run with playable puzzles when hundreds are broken', () => {
    const broken = Array.from({ length: 250 }, (_, i) => puzzle({ id: `broken${i}`, rating: 2000, fen: 'broken' }));
    const session = PuzzleRushSession.start({ puzzles: [...broken, ...Array.from({ length: 5 }, (_, i) => puzzle({ id: `good${i}`, rating: 2000 }))], seed: 3, now: 0, minutes: null });
    for (let i = 0; i < 5; i += 1) {
      const current = session.snapshot(0).current!;
      expect(current.puzzle.id).toMatch(/^good/);
      session.playMove(current.remaining[0]!, 0);
    }
  });

  it('climbs from easy to hard and differs between runs', () => {
    const many = Array.from({ length: 300 }, (_, i) => puzzle({ id: `p${i}`, rating: 900 + (i % 30) * 50 }));
    const run = (seed: number) => {
      const session = PuzzleRushSession.start({ puzzles: many, seed, now: 0, minutes: null });
      return Array.from({ length: 60 }, () => {
        const { puzzle: current } = session.snapshot(0).current!;
        session.playMove('a1a8', 0);
        return current;
      });
    };
    const first = run(1);
    const ratings = first.map((item) => item.rating);
    expect(ratings).toEqual([...ratings].sort((a, b) => a - b));
    expect([ratings[0], ratings.at(-1)]).toEqual([900, 2350]);
    expect(run(2).map((item) => item.id)).not.toEqual(first.map((item) => item.id));
  });
});
