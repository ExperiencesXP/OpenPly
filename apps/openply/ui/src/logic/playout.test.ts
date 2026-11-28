import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { playUci } from '../data/chessutil';
import { buildPlayoutComparison } from './playout';

describe('playout continuation comparison', () => {
  it('identifies the exact first divergence against the original game', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const fromPly = 4;
    const startFen = bundle.positions[fromPly - 1]!.fen_after;
    const origMove1 = bundle.game.moves[fromPly]!;
    const origMove2 = bundle.game.moves[fromPly + 1]!;
    const p1 = playUci(startFen, origMove1.uci)!;

    // Play the same move first, then diverge on the second half-move.
    const altMove = p1.chess.moves({ verbose: true }).find((m) => `${m.from}${m.to}${m.promotion ?? ''}` !== origMove2.uci)!;
    const altUci = `${altMove.from}${altMove.to}${altMove.promotion ?? ''}`;
    const p2 = playUci(p1.chess.fen(), altUci)!;

    const comparison = buildPlayoutComparison(
      bundle,
      fromPly,
      startFen,
      'w',
      [
        { ply: 1, san: origMove1.san, uci: origMove1.uci, fen_after: p1.chess.fen(), clock_ms: null, think_ms: null },
        { ply: 2, san: p2.move.san, uci: altUci, fen_after: p2.chess.fen(), clock_ms: null, think_ms: null },
      ],
      '*',
      null,
    );

    expect(comparison.firstDivergence).toBe(1);
    expect(comparison.rows[0]!.diverged).toBe(false);
    expect(comparison.rows[1]!.diverged).toBe(true);
    expect(comparison.rows[1]!.original?.san).toBe(origMove2.san);
    expect(comparison.rows[1]!.practice?.san).toBe(p2.move.san);
  });
});
