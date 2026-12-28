import { describe, expect, it } from 'vitest';
import { PreviewPuzzleStore } from '../data/previewPuzzles';
import { DEFAULT_SETTINGS } from '../data/types';
import { DEFAULT_MISS_DELAY, MAX_MISS_DAYS, pickMissDays, readMissDelay, validateMissDelay } from './missDelay';

describe('when missed puzzles come back', () => {
  it('waits the chosen days, or a random number between both ends', () => {
    expect(pickMissDays({ days: 2, up_to: null }, () => 0.999)).toBe(2);
    expect([0, 0.34, 0.999].map((value) => pickMissDays({ days: 2, up_to: 4 }, () => value))).toEqual([2, 3, 4]);
  });

  it('refuses damaged values and starts at one day', () => {
    expect(DEFAULT_SETTINGS.missed_puzzle_delay).toEqual(DEFAULT_MISS_DELAY);
    expect(readMissDelay({ days: 3 })).toEqual({ days: 3, up_to: null });
    expect(readMissDelay({ days: 3, up_to: 3 })).toEqual({ days: 3, up_to: 3 });
    for (const damaged of [null, 'soon', 3, {}, { days: 0 }, { days: '2' }, { days: 1.5 }, { days: 366 }, { days: 3, up_to: 2 }, { days: 3, up_to: 366 }]) {
      expect(readMissDelay(damaged), JSON.stringify(damaged)).toBeNull();
    }
  });

  it('reads the form, where an empty upper end means no range', () => {
    expect(validateMissDelay(' 2 ', '')).toEqual({ ok: true, delay: { days: 2, up_to: null } });
    expect(validateMissDelay('2', '5')).toEqual({ ok: true, delay: { days: 2, up_to: 5 } });
    expect(validateMissDelay('5', '2')).toMatchObject({ ok: false, message: expect.stringContaining('Up to') });
    for (const [days, upTo] of [['', ''], ['0', ''], ['1.5', ''], ['1e1', ''], ['-1', ''], ['366', ''], ['1', 'x'], ['1', '999']] as const) {
      expect(validateMissDelay(days, upTo), `${days}/${upTo}`).toMatchObject({ ok: false, message: expect.stringContaining(String(MAX_MISS_DAYS)) });
    }
  });
});

describe('the preview puzzle store', () => {
  const day = 86_400_000;

  it('brings every miss back after the chosen days, however often it was missed', async () => {
    const store = new PreviewPuzzleStore();
    const id = (await store.list({ limit: 1 }))[0]!.id;
    for (let miss = 0; miss < 4; miss++) {
      const before = Date.now();
      const { due_at } = await store.record(id, false, 'themes', false, { days: 2, up_to: null });
      expect(Math.floor((due_at! - before) / day)).toBe(2);
    }
  });

  it('keeps the rating and its chart out of unrated attempts, and counts the rest', async () => {
    const store = new PreviewPuzzleStore();
    const id = (await store.list({ limit: 1 }))[0]!.id;
    const { rating } = await store.stats();
    expect((await store.record(id, false, 'rush', false)).rating).toEqual(rating);
    expect((await store.record(id, true, 'rush', false)).rating).toEqual(rating);
    expect(await store.stats()).toMatchObject({ rating, attempts: 2, solved: 1, rated_attempts: 0, current_streak: 1 });
    expect((await store.themeRates())[0]!.attempts).toBe(2);
    expect(await store.history(10)).toHaveLength(2);
    expect(await store.history(10, true)).toEqual([]);

    const rated = (await store.record(id, true, 'rated', false)).rating.rating;
    expect(rated).toBeGreaterThan(rating.rating);
    expect((await store.record(id, true, 'rush', true)).rating.rating).toBeGreaterThan(rated);
    await store.record(id, false, 'rush', false);
    expect(await store.history(2, true)).toMatchObject([{ mode: 'rush', rated: true }, { mode: 'rated', rated: true }]);
  });
});
