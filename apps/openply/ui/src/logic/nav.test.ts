import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { clampPly, navTargets, nextTarget, prevTarget } from './nav';

describe('navigation targets on game-1', async () => {
  const b = await new FixtureSource().getBundle('game-1');
  it('visits the key classes in order', () => {
    const t = navTargets(b.analysis, null, 'both', 'b');
    expect(t).toEqual([8, 9, 20, 23, 24, 26, 27, 29]);
  });
  it('can restrict key moves to me or the opponent', () => {
    const mine = navTargets(b.analysis, null, 'me', 'b');
    expect(mine.every((ply) => b.analysis.plies[ply - 1]?.color === 'b')).toBe(true);
    const theirs = navTargets(b.analysis, null, 'opponent', 'b');
    expect(theirs.every((ply) => b.analysis.plies[ply - 1]?.color === 'w')).toBe(true);
    expect(mine.length + theirs.length).toBe(8);
  });
  it('a class filter overrides the key set', () => {
    expect(navTargets(b.analysis, { cls: 'blunder', color: 'w' }, 'both', null)).toEqual([23, 29]);
    expect(navTargets(b.analysis, { cls: 'blunder', color: null }, 'both', null)).toEqual([8, 23, 26, 29]);
  });
  it('steps forward and back', () => {
    const t = [8, 9, 20];
    expect(nextTarget(t, 0)).toBe(8);
    expect(nextTarget(t, 9)).toBe(20);
    expect(nextTarget(t, 20)).toBeNull();
    expect(prevTarget(t, 20)).toBe(9);
    expect(prevTarget(t, 8)).toBeNull();
  });
  it('clamps plies', () => {
    expect(clampPly(-3, 40)).toBe(0);
    expect(clampPly(99, 40)).toBe(40);
  });
});
