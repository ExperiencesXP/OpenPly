import { describe, expect, it } from 'vitest';
import game1 from '../../fixtures/game-1.json';
import { FixtureSource } from './fixtureSource';
import { spansToText } from './coachGen';
import { MOVE_CLASSES } from './types';

describe('FixtureSource on every fixture', () => {
  const src = new FixtureSource();
  it('lists three games, builds each, and together they cover every class', async () => {
    const games = await src.listGames();
    expect(games.map((g) => g.id)).toEqual(['game-1', 'game-2', 'game-3']);
    const seen = new Set<string>();
    for (const g of games) {
      const b = await src.getBundle(g.id);
      expect(b.coach).toHaveLength(b.analysis.plies.length);
      expect(b.game.user_color).not.toBeNull();
      for (const p of b.analysis.plies) seen.add(p.class);
    }
    for (const c of MOVE_CLASSES) expect(seen.has(c)).toBe(true);
  });
});

describe('FixtureSource on game-1', () => {
  const src = new FixtureSource();

  it('maps every fixture ply to an analysis row and a coach note', async () => {
    const b = await src.getBundle('game-1');
    const n = (game1 as { plies: unknown[] }).plies.length;
    expect(b.game.moves).toHaveLength(n);
    expect(b.analysis.plies).toHaveLength(n);
    expect(b.coach).toHaveLength(n);
    expect(b.positions).toHaveLength(n);
  });

  it('keeps the fixture classes inside the canonical set', async () => {
    const b = await src.getBundle('game-1');
    for (const p of b.analysis.plies) expect(MOVE_CLASSES).toContain(p.class);
  });

  it('reproduces the fixture accuracy within a few points (Lichess formula)', async () => {
    const b = await src.getBundle('game-1');
    const fx = game1 as { accuracy: { white: number; black: number } };
    expect(Math.abs((b.analysis.accuracy.white.overall ?? 0) - fx.accuracy.white)).toBeLessThan(4);
    expect(Math.abs((b.analysis.accuracy.black.overall ?? 0) - fx.accuracy.black)).toBeLessThan(4);
  });

  it('writes coach headlines with the class token and never leaves a note empty', async () => {
    const b = await src.getBundle('game-1');
    for (const note of b.coach) {
      expect(spansToText(note.headline)).toMatch(/\{(a:)?class\}/);
      expect(note.why.length + note.better.length).toBeGreaterThan(0);
    }
  });

  it('turns every engine line into UCI so Show and Best can play it', async () => {
    const b = await src.getBundle('game-1');
    for (const pos of b.positions) {
      for (const line of pos.lines) {
        expect(line.pv.length).toBe(line.pv_san.length);
        expect(line.pv[0]).toBe(line.uci);
      }
    }
  });

  it('offers retry only for error classes with a different best move', async () => {
    const b = await src.getBundle('game-1');
    for (const [i, note] of b.coach.entries()) {
      const p = b.analysis.plies[i]!;
      if (note.retry_available) {
        expect(['inaccuracy', 'mistake', 'miss', 'blunder']).toContain(p.class);
        expect(p.best_uci).not.toBe(p.uci);
      }
    }
  });

  it('round-trips settings through storage-less environments', async () => {
    const s = await src.getSettings();
    await src.setSettings({ ...s, class_labels: { brilliant: 'Sigma', blunder: 'Clown' } });
    expect((await src.getSettings()).theme).toBe('dark');
  });
});
