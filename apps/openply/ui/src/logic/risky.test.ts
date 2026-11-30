import { describe, expect, it } from 'vitest';
import type { MoveClass, PlyAnalysis, PlyPosition } from '../data/types';
import { riskyMove, riskyMoves } from './risky';

const ply = (n: number, cls: MoveClass, uci = 'e2e4'): PlyAnalysis => ({ ply: n, class: cls, uci }) as PlyAnalysis;

function replies(n: number, cps: [string, number][]): PlyPosition {
  return {
    ply: n,
    fen_before: '',
    fen_after: '',
    lines: cps.map(([uci, v]) => ({ uci, score: { kind: 'cp', value: v }, pv: [uci], pv_san: [uci.toUpperCase()] })),
    depth: 20,
    legal_moves: 30,
    sacrifice: false,
  };
}

describe('riskyMove', () => {
  it('marks a dubious move that left the opponent one good reply, and whether it was found', () => {
    const reply = replies(2, [['e7e6', 150], ['d7d5', -80], ['g8f6', -120]]);
    const missed = riskyMove(ply(1, 'inaccuracy'), reply, ply(2, 'mistake', 'd7d5'))!;
    expect(missed).toMatchObject({ ply: 1, refutationUci: 'e7e6', refutationSan: 'E7E6', found: false });
    expect(missed.trapGap).toBeGreaterThan(0.1);
    expect(riskyMove(ply(1, 'mistake'), reply, ply(2, 'best', 'e7e6'))!.found).toBe(true);
  });

  it('needs a dubious move, a single good reply and a real gap', () => {
    const trap = replies(2, [['e7e6', 150], ['d7d5', -80]]);
    expect(riskyMove(ply(1, 'best'), trap, null)).toBeNull();
    expect(riskyMove(ply(1, 'blunder'), trap, null)).toBeNull();
    expect(riskyMove(ply(1, 'inaccuracy'), replies(2, [['e7e6', 150], ['d7d5', 140]]), null)).toBeNull();
    expect(riskyMove(ply(1, 'inaccuracy'), replies(2, [['e7e6', 150]]), null)).toBeNull();
    expect(riskyMove(ply(1, 'inaccuracy'), null, null)).toBeNull();
  });

  it('collects the game’s risky moves by ply', () => {
    const plies = [ply(1, 'inaccuracy'), ply(2, 'best', 'e7e6'), ply(3, 'good')];
    const positions = [replies(1, [['e2e4', 30], ['d2d4', 25]]), replies(2, [['e7e6', 150], ['d7d5', -80]]), replies(3, [['g1f3', 0], ['b1c3', -5]])];
    const found = riskyMoves(plies, positions);
    expect([...found.keys()]).toEqual([1]);
    expect(found.get(1)!.found).toBe(true);
  });
});
