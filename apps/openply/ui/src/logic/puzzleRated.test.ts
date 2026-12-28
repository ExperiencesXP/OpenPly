import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ratedIn, ratedSwitch, toggleRated } from './puzzleRated';

const storage = new Map<string, string>();
beforeEach(() => {
  storage.clear();
  vi.stubGlobal('localStorage', { getItem: (key: string) => storage.get(key) ?? null, setItem: storage.set.bind(storage) });
});
afterEach(() => vi.unstubAllGlobals());

it('is off in every mode and remembered for each mode on its own', () => {
  const modes = ['rush', 'themes', 'daily', 'mistakes', 'today'] as const;
  expect(modes.map(ratedIn)).toEqual([false, false, false, false, false]);
  toggleRated('rush');
  expect(modes.map(ratedIn)).toEqual([true, false, false, false, false]);
  toggleRated('rush');
  expect(ratedIn('rush')).toBe(false);
});

it('stays unrated when nothing can be stored', () => {
  vi.stubGlobal('localStorage', { getItem() { throw new Error('blocked'); }, setItem() { throw new Error('blocked'); } });
  toggleRated('daily');
  expect(ratedIn('daily')).toBe(false);
});

it('shows a running attempt as a switch that cannot be pressed', () => {
  expect(ratedSwitch(true, 'data-action="rated"')).not.toContain('disabled');
  expect(ratedSwitch(true, 'data-action="rated"', true)).toMatch(/aria-checked="true".* disabled/);
});
