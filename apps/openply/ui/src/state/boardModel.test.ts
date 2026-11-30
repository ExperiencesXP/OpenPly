import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { boardModel, squarePercent } from './boardModel';
import { initialState } from './store';

describe('boardModel', async () => {
  const bundle = await new FixtureSource().getBundle('game-1');
  const base = { ...initialState(1440, 900), bundle, screen: 'review' as const };

  it('shows the class badge on the destination square of the played move', () => {
    const m = boardModel({ ...base, ply: 8 });
    expect(m.badge).toEqual({ square: 'g4', cls: 'blunder' });
    expect(m.lastMove).toEqual(['c8', 'g4']);
  });

  it('omits the badge when the setting is off and on the summary', () => {
    const off = boardModel({ ...base, ply: 8, settings: { ...base.settings, show_class_on_board: false } });
    expect(off.badge).toBeNull();
    expect(boardModel({ ...initialState(1440, 900), bundle, ply: 0 }).badge).toBeNull();
  });

  it('draws the best move as a green arrow when it differs from the move played', () => {
    const m = boardModel({ ...base, ply: 8 });
    const best = m.shapes.find((sh) => sh.brush === 'green');
    expect(best?.orig).toBe('g8');
    expect(best?.dest).toBe('f6');
  });

  it('keeps the played move badge even when best_class is brilliant', () => {
    const missed = structuredClone(bundle);
    missed.analysis.plies[7]!.best_class = 'brilliant';
    const m = boardModel({ ...base, bundle: missed, ply: 8 });
    expect(m.shapes.find((sh) => sh.brush === 'green')).toBeDefined();
    expect(m.badge).toEqual({ square: 'g4', cls: 'blunder' });
  });

  it('shares the best-move arrow for good moves but omits it for excellent and best moves', () => {
    const good = structuredClone(bundle);
    good.analysis.plies[7]!.class = 'good';
    good.coach[7]!.arrows = [];
    expect(boardModel({ ...base, bundle: good, ply: 8 }).shapes.find((sh) => sh.brush === 'green')).toBeDefined();

    for (const cls of ['excellent', 'best'] as const) {
      const strong = structuredClone(bundle);
      strong.analysis.plies[7]!.class = cls;
      strong.coach[7]!.arrows = [];
      expect(boardModel({ ...base, bundle: strong, ply: 8 }).shapes.find((sh) => sh.brush === 'green')).toBeUndefined();
    }
  });

  it('draws no arrows when arrows are off', () => {
    const m = boardModel({ ...base, ply: 8, settings: { ...base.settings, arrows: 'off' } });
    expect(m.shapes).toHaveLength(0);
  });

  it('retry mode makes only the mover movable from the position before the move', () => {
    const m = boardModel({
      ...base,
      ply: 8,
      retry: { ply: 8, status: 'try', attempts: 0, hintShown: false, lastWrong: null, solvedWith: null },
    });
    expect(m.mode).toBe('retry');
    expect(m.movableColor).toBe('b');
    expect(m.dests.get('g8')).toContain('f6');
    expect(m.badge).toBeNull();
  });

  it('lets the normal review board try a legal move without entering Explorer first', () => {
    const m = boardModel({ ...base, ply: 0 });
    expect(m.mode).toBe('explore');
    expect(m.movableColor).toBe('w');
    expect(m.dests.get('g1')).toEqual(expect.arrayContaining(['f3', 'h3']));
  });

  it('explore starts as a free board with legal moves for the side to move', () => {
    const fen = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
    const m = boardModel({ ...base, explore: { fen, lastMove: null, history: [], from: 1, evaluation: null, feedback: null } });
    expect(m.mode).toBe('explore');
    expect(m.movableColor).toBe('b');
    expect(m.dests.get('e7')).toEqual(expect.arrayContaining(['e6', 'e5']));
  });
});

describe('squarePercent', () => {
  it('places squares by orientation', () => {
    expect(squarePercent('a8', 'w')).toEqual({ x: 0, y: 0 });
    expect(squarePercent('h1', 'w')).toEqual({ x: 87.5, y: 87.5 });
    expect(squarePercent('a8', 'b')).toEqual({ x: 87.5, y: 87.5 });
    expect(squarePercent('h1', 'b')).toEqual({ x: 0, y: 0 });
  });
});
