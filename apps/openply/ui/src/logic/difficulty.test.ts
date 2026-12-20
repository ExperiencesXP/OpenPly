import { describe, expect, it } from 'vitest';
import type { PlyAnalysis, PlyPosition, Score } from '../data/types';
import { moveDifficulty, moveTraits } from './difficulty';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const cp = (value: number): Score => ({ kind: 'cp', value });

function ply(cls: PlyAnalysis['class'] = 'mistake'): PlyAnalysis {
  return { ply: 1, color: 'w', san: 'e4', uci: 'e2e4', class: cls } as PlyAnalysis;
}

function pos(fen: string, lines: [string, number][], extra: Partial<PlyPosition> = {}): PlyPosition {
  return {
    ply: 1,
    fen_before: fen,
    fen_after: fen,
    lines: lines.map(([uci, v]) => ({ uci, score: cp(v), pv: [uci], pv_san: [] })),
    depth: 20,
    legal_moves: 20,
    sacrifice: false,
    ...extra,
  };
}

describe('moveTraits', () => {
  it('finds quiet moves and retreats, and leaves captures and checks alone', () => {
    // White bishop on c4 can retreat to b3 (quiet) or take on f7 with check.
    const fen = 'rnbqkbnr/pppp1ppp/8/4p3/2B1P3/8/PPPP1PPP/RNBQK1NR w KQkq - 0 3';
    expect(moveTraits(fen, 'c4b3', false)).toEqual(['quiet', 'retreat']);
    expect(moveTraits(fen, 'c4f7', false)).toEqual([]);
    expect(moveTraits(START, 'g1f3', false)).toEqual(['quiet']);
  });

  it('names a sacrifice only when material is given up', () => {
    const fen = 'rnbqkbnr/pppp1ppp/8/4p3/2B1P3/8/PPPP1PPP/RNBQK1NR w KQkq - 0 3';
    expect(moveTraits(fen, 'c4f7', true)).toEqual(['sacrifice']);
  });

  it('is empty for an illegal move or a broken FEN', () => {
    expect(moveTraits(START, 'e2e5', false)).toEqual([]);
    expect(moveTraits('not a fen', 'e2e4', false)).toEqual([]);
  });
});

describe('moveDifficulty', () => {
  it('attributes an offer only to the engine line being described', () => {
    // Rxe5 Bxe5 Nxe5 gives a rook for a bishop and a pawn.
    const fen = '6k1/8/3b4/4p3/8/5N2/8/4R1K1 w - - 0 1';
    const position = pos(fen, [['e1e5', 30], ['f3g5', 20]]);
    const played = { ...ply('brilliant'), uci: 'e1e5', sacrificed_material: 1 };
    expect(moveDifficulty(played, position)!.traits).toContain('sacrifice');
    const other = pos(fen, [['f3g5', 30], ['e1e5', 20]], { sacrifice: true });
    expect(moveDifficulty(played, other)!.traits).not.toContain('sacrifice');
    const missed = { ...ply(), uci: 'f3g5', best_uci: 'e1e5', best_class: 'brilliant' as const };
    expect(moveDifficulty(missed, position)!.traits).toContain('sacrifice');
  });

  it('calls a single good quiet move hard to find', () => {
    const d = moveDifficulty(ply(), pos(START, [['g1f3', 30], ['e2e4', -150], ['d2d4', -200]]))!;
    expect(d.onlyMove).toBe(true);
    expect(d.tone).toBe('hard');
    expect(d.label).toBe('Hard to find');
    expect(d.detail).toBe('the only good move, a quiet move');
  });

  it('marks the count as a lower bound when every stored line is good', () => {
    const d = moveDifficulty(ply(), pos(START, [['e2e4', 30], ['d2d4', 25], ['g1f3', 20]]))!;
    expect(d).toMatchObject({ goodMoves: 3, atLeast: true, tone: 'easy', label: 'Room to choose' });
    expect(d.detail).toBe('3+ good moves');
  });

  it('is precise with two good moves', () => {
    const d = moveDifficulty(ply(), pos(START, [['e2e4', 30], ['d2d4', 25], ['a2a3', -300]]))!;
    expect(d.tone).toBe('medium');
    expect(d.detail.startsWith('2 good moves')).toBe(true);
  });

  it('says nothing for book and forced moves or a single stored line', () => {
    expect(moveDifficulty(ply('book'), pos(START, [['e2e4', 30], ['d2d4', 25]]))).toBeNull();
    expect(moveDifficulty(ply('forced'), pos(START, [['e2e4', 30], ['d2d4', 25]]))).toBeNull();
    expect(moveDifficulty(ply(), pos(START, [['e2e4', 30]]))).toBeNull();
    expect(moveDifficulty(ply(), null)).toBeNull();
  });
});
