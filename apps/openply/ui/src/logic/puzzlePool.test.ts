import { describe, expect, it, vi } from 'vitest';
import type { Puzzle, PuzzleQuery } from '../data/puzzleTypes';
import { ratedPool, rushPool, themePool } from './puzzlePool';
import { puzzle } from './puzzles.test';

/** Own-game puzzles first, then ascending rating, as the archive lists them. */
function archive(puzzles: Puzzle[]) {
  const rank = (item: Puzzle) => item.source === 'game' ? 0 : 3;
  const sorted = [...puzzles].sort((a, b) => rank(a) - rank(b) || a.rating - b.rating || a.id.localeCompare(b.id));
  return vi.fn(async (query: PuzzleQuery) => sorted
    .filter((item) => (!query.theme || item.themes.includes(query.theme))
      && item.rating >= (query.min_rating ?? 0) && item.rating <= (query.max_rating ?? 9999))
    .slice(0, query.limit));
}
const lichess = Array.from({ length: 4000 }, (_, i) => puzzle({ id: `L${i}`, rating: 500 + (i % 2000) }));
const ownGames = Array.from({ length: 400 }, (_, i) => puzzle({ id: `game:${i}`, rating: 2100, source: 'game' }));
const farthest = (pool: Puzzle[], rating: number) => Math.max(...pool.map((item) => Math.abs(item.rating - rating)));

describe('rated pool', () => {
  it('stays near the rating however many own-game puzzles there are', async () => {
    const list = archive([...ownGames, ...lichess]);
    const pool = await ratedPool(list, 1500.4);
    expect(pool).toHaveLength(200);
    expect(farthest(pool, 1500)).toBeLessThanOrEqual(75);
    // Every search has a rating range, which the archive answers from its index.
    expect(list.mock.calls.every(([query]) => query.max_rating !== undefined)).toBe(true);
  });

  it('uses all of a small collection, nearest first', async () => {
    const small = [400, 1450, 1500, 2900].map((rating) => puzzle({ id: `s${rating}`, rating }));
    expect((await ratedPool(archive(small), 1500)).map((item) => item.rating)).toEqual([1500, 1450, 400, 2900]);
  });
});

describe('theme pool', () => {
  it('stays near the rating within the chosen theme however many easier puzzles it has', async () => {
    const forks = Array.from({ length: 4000 }, (_, i) => puzzle({
      id: `F${i}`, rating: 500 + (i % 2000), themes: ['fork'],
    }));
    const other = puzzle({ id: 'pin:1500', rating: 1500, themes: ['pin'] });
    const list = archive([...forks, other]);
    const pool = await themePool(list, 'fork', 1500.4);
    expect(pool).toHaveLength(200);
    expect(pool.every((item) => item.themes.includes('fork'))).toBe(true);
    expect(farthest(pool, 1500)).toBeLessThanOrEqual(75);
    expect(list.mock.calls.every(([query]) => query.theme === 'fork' && query.max_rating !== undefined)).toBe(true);
  });

  it('uses all of a rare theme, nearest first, widening past the rating bands', async () => {
    const rare = [400, 1450, 1500, 2900].map((rating) => puzzle({
      id: `r${rating}`, rating, themes: ['smotheredMate'],
    }));
    const distractors = Array.from({ length: 500 }, (_, i) => puzzle({
      id: `f${i}`, rating: 500 + i, themes: ['fork'],
    }));
    const pool = await themePool(archive([...rare, ...distractors]), 'smotheredMate', 1500);
    expect(pool.map((item) => item.rating)).toEqual([1500, 1450, 400, 2900]);
  });
});

describe('rush pool', () => {
  it('covers easy to hard around the rating and depends on chance', async () => {
    const list = archive([...ownGames, ...lichess]);
    const pool = await rushPool(list, 1500, () => 0);
    const ratings = pool.map((item) => item.rating);
    expect(Math.min(...ratings)).toBe(900);
    expect(Math.max(...ratings)).toBeGreaterThan(2300);
    const step = (from: number) => pool.filter((item) => item.rating >= from && item.rating < from + 50);
    for (let from = 900; from < 2400; from += 50) expect(step(from), String(from)).toHaveLength(30);
    const other = await rushPool(list, 1500, () => 0.3);
    expect(other.map((item) => item.id)).not.toEqual(pool.map((item) => item.id));
  });

  it('falls back to everything when little is near the rating', async () => {
    const small = [400, 2900].map((rating) => puzzle({ id: `s${rating}`, rating }));
    expect(await rushPool(archive(small), 1500)).toHaveLength(2);
  });
});
