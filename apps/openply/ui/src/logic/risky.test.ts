import { describe, expect, it } from 'vitest';
import type { MoveClass, PlyAnalysis, PlyPosition } from '../data/types';
import type { ArchiveExplorer } from '../data/appTypes';
import { replySamples, riskyMove, riskyMoves, trickyMove } from './risky';

const ply = (n: number, cls: MoveClass, uci = 'e2e4'): PlyAnalysis => ({ ply: n, class: cls, uci, ep_before: 0.5 }) as PlyAnalysis;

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

describe('Tricky (!?)', () => {
  it.each(['good', 'inaccuracy', 'mistake'] as const)('adds a layer to %s without changing the grade', (cls) => {
    const p = ply(1, cls);
    const reply = replies(2, [['d7d5', -80], ['e7e6', 150], ['g8f6', -120]]);
    expect(trickyMove(p, reply, null)).toMatchObject({ refutationUci: 'e7e6', found: null });
    expect(p.class).toBe(cls);
    // A close third line invalidates the apparent trap even if line two loses badly.
    expect(trickyMove(p, replies(2, [['e7e6', 150], ['d7d5', -80], ['g8f6', 130]]), null)).toBeNull();
  });

  it('requires two distinct moves and at least 0.10 EP between them', () => {
    const p = ply(1, 'good');
    expect(trickyMove(p, replies(2, [['e7e6', 150], ['e7e6', -80]]), null)).toBeNull();
    const at = (cp: number) => trickyMove(p, replies(2, [['e7e6', cp], ['d7d5', 0]]), null);
    expect(at(110)).toBeNull();
    expect(at(111)?.trapGap).toBeGreaterThan(0.10);
    expect(at(Math.log(1.5) / 0.00368208)?.trapGap).toBeCloseTo(0.10);
  });

  it('excludes already decided games and hopeless tries', () => {
    const p = ply(1, 'mistake');
    for (const ep_before of [0, 0.05, 0.95, 1]) {
      expect(trickyMove({ ...p, ep_before }, replies(2, [['e7e6', 150], ['d7d5', -80]]), null)).toBeNull();
    }
    expect(trickyMove(p, replies(2, [['e7e6', 950], ['d7d5', -80]]), null)).toBeNull();
  });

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

describe('human evidence', () => {
  it('uses only other archive replies and avoids guessing about truncated Lichess results', () => {
    const data = {
      moves: [
        { uci: 'e7e6', games: 1, game_ids: ['a'] },
        { uci: 'd7d5', games: 3, game_ids: ['b', 'c', 'current'] },
      ],
      cached_lichess: {
        database: 'lichess', cached: true, white: 6, black: 2, draws: 2,
        moves: [{ uci: 'e7e6', white: 2, black: 1, draws: 1 }],
      },
    } as ArchiveExplorer;
    expect(replySamples(data, 'current', 'e7e6')).toEqual([
      { source: 'Archive', missed: 2, total: 3 },
      { source: 'Lichess', missed: 6, total: 10 },
    ]);
    expect(replySamples({ ...data, moves: [] }, 'current', 'g8f6')).toEqual([]);
  });
});
