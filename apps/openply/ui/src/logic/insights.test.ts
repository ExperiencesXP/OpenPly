import { describe, expect, it } from 'vitest';
import game1 from '../../fixtures/game-1.json';
import { FixtureSource } from '../data/fixtureSource';
import {
  classCounts,
  conversion,
  gradeFromAccuracy,
  keyMoments,
  moveLabel,
  openingReport,
  pliesOfClass,
  principles,
} from './insights';

const src = new FixtureSource();

describe('insights on game-1', () => {
  it('class counts match the counts shipped in the fixture', async () => {
    const b = await src.getBundle('game-1');
    const counts = classCounts(b.analysis);
    const fx = (game1 as unknown as { counts: { w: Record<string, number>; b: Record<string, number> } }).counts;
    for (const side of ['w', 'b'] as const) {
      for (const [cls, n] of Object.entries(fx[side])) {
        expect(counts[side][cls as keyof typeof counts.w]).toBe(n);
      }
    }
  });

  it('key moments are the key classes in game order, matching fixture keyPlies', async () => {
    const b = await src.getBundle('game-1');
    const plies = keyMoments(b.analysis).map((k) => k.ply);
    expect(plies).toEqual((game1 as unknown as { keyPlies: number[] }).keyPlies);
    expect([...plies].sort((a, c) => a - c)).toEqual(plies);
  });

  it('lists plies of a class per colour', async () => {
    const b = await src.getBundle('game-1');
    expect(pliesOfClass(b.analysis, 'blunder', 'w')).toEqual([23, 29]);
    expect(pliesOfClass(b.analysis, 'blunder', 'b')).toEqual([8, 26]);
  });

  it('opening report finds the book depth and the first mistake', async () => {
    const b = await src.getBundle('game-1');
    const r = openingReport(b.game, b.analysis);
    expect(r.bookPlies).toBe(7);
    expect(r.bookMoves).toBe(4);
    expect(r.firstMistake?.ply).toBe(8);
  });

  it('computes eight principles per side', async () => {
    const b = await src.getBundle('game-1');
    const p = principles(b.game, b.analysis);
    expect(p).toHaveLength(8);
    expect(p.find((x) => x.id === 'blunders')?.w).toBe(false);
  });

  it('conversion counts reaching a winning position', async () => {
    const b = await src.getBundle('game-1');
    expect(conversion(b.game, b.analysis, 'b').result).toBe('won');
    expect(conversion(b.game, b.analysis, 'b').reached).toBeGreaterThan(0);
  });
});

describe('helpers', () => {
  it('labels moves with the correct dots', () => {
    expect(moveLabel({ ply: 25, san: 'Qf2', color: 'w' })).toBe('13. Qf2');
    expect(moveLabel({ ply: 26, san: 'Ne4', color: 'b' })).toBe('13\u2026 Ne4');
  });
  it('maps accuracy to a grade icon', () => {
    expect(gradeFromAccuracy(null)).toBeNull();
    expect(gradeFromAccuracy(95)).toBe('best');
    expect(gradeFromAccuracy(30)).toBe('blunder');
  });
});
