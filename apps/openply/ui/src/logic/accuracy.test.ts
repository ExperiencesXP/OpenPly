import { describe, expect, it } from 'vitest';
import type { AccuracyMethod, AccuracyReport, MoveClass } from '../data/types';
import {
  accuracyReportFor,
  aggregateAccuracy,
  chesscomAccuracy,
  chesscomMovePenalty,
  lichessMoveAccuracy,
  volatilityWeights,
} from './accuracy';

describe('lichessMoveAccuracy', () => {
  it('is 100 when the win percent does not drop', () => {
    expect(lichessMoveAccuracy(50, 55)).toBe(100);
    expect(lichessMoveAccuracy(50, 50)).toBe(100);
  });
  it('matches the published formula for a 20 point drop', () => {
    expect(lichessMoveAccuracy(70, 50)).toBeCloseTo(
      103.1668 * Math.exp(-0.04354 * 20) - 3.1669 + 1,
      6,
    );
  });
  it('falls with larger drops', () => {
    expect(lichessMoveAccuracy(80, 20)).toBeLessThan(lichessMoveAccuracy(80, 60));
  });
});

describe('chess.com-style accuracy', () => {
  const move = (cls: MoveClass, before: number, after: number) => ({
    class: cls,
    score_before: { kind: 'cp' as const, value: before },
    score_after: { kind: 'cp' as const, value: after },
  });
  it('charges the same points as the Rust grader', () => {
    // The two values openply-analysis/accuracy.rs checks too.
    expect(chesscomMovePenalty(move('mistake', 0, -100))).toBeCloseTo(64.1637, 3);
    expect(chesscomMovePenalty(move('good', 0, -25))).toBeCloseTo(13.7506, 3);
    expect(chesscomMovePenalty({ ...move('blunder', 0, 0), score_after: { kind: 'mate', value: -2 } }))
      .toBeCloseTo(200 * (1 - Math.exp(-2.5)), 6);
  });
  it('does not charge book moves and engine choices', () => {
    for (const cls of ['book', 'best', 'great', 'brilliant'] as const) {
      expect(chesscomMovePenalty(move(cls, 50, -200))).toBe(0);
    }
  });
  it('averages over the moves that were not forced and stops at 0', () => {
    expect(chesscomAccuracy([move('forced', 0, 0)])).toBeNull();
    expect(chesscomAccuracy([move('best', 0, 0), move('mistake', 0, -100), move('forced', 0, 0)]))
      .toBeCloseTo(100 - 64.1637 / 2, 3);
    expect(chesscomAccuracy([move('blunder', 900, -900)])).toBe(0);
  });
});

describe('aggregateAccuracy', () => {
  it('excludes forced moves and returns null for nothing', () => {
    expect(aggregateAccuracy([])).toBeNull();
    expect(aggregateAccuracy([{ color: 'w', acc: 10, excluded: true, weight: 1 }])).toBeNull();
  });
  it('is 100 for all-perfect play', () => {
    const m = Array.from({ length: 6 }, () => ({
      color: 'w' as const,
      acc: 100,
      excluded: false,
      weight: 2,
    }));
    expect(aggregateAccuracy(m)).toBeCloseTo(100, 6);
  });
  it('lies between the harmonic and weighted means', () => {
    const v = aggregateAccuracy([
      { color: 'w', acc: 100, excluded: false, weight: 1 },
      { color: 'w', acc: 20, excluded: false, weight: 1 },
    ])!;
    expect(v).toBeGreaterThan(30);
    expect(v).toBeLessThan(60);
  });
});

describe('the harmonic mean', () => {
  it('counts a move as at least 1, like Lichess and the Rust grader', () => {
    const v = aggregateAccuracy([100, 100, 100, 0].map((acc) => ({ color: 'w' as const, acc, excluded: false, weight: 1 })));
    expect(v).toBeCloseTo((75 + 4 / (3 / 100 + 1)) / 2, 9);
  });
});

describe('volatilityWeights', () => {
  it('gives one weight per move, clamped to 0.5..12', () => {
    const w = volatilityWeights([50, 52, 51, 20, 80, 50, 49, 50, 50, 51, 50]);
    expect(w).toHaveLength(10);
    for (const x of w) {
      expect(x).toBeGreaterThanOrEqual(0.5);
      expect(x).toBeLessThanOrEqual(12);
    }
  });
});

describe('accuracyReportFor', () => {
  const side = (overall: number) => ({ overall, opening: null, middlegame: null, endgame: null });
  const report = (method: AccuracyMethod, overall: number): AccuracyReport =>
    ({ method, white: side(overall), black: side(overall) });

  it('picks the lichess report when it is the headline', () => {
    const a = { accuracy: report('lichess', 80), alt_accuracy: report('chess_com_style', 70) };
    expect(accuracyReportFor(a, 'lichess').white.overall).toBe(80);
    expect(accuracyReportFor(a, 'chess_com_style').white.overall).toBe(70);
  });

  it('picks by method when the game was graded with chess.com-style as the headline', () => {
    const a = { accuracy: report('chess_com_style', 70), alt_accuracy: report('lichess', 80) };
    expect(accuracyReportFor(a, 'lichess').white.overall).toBe(80);
    expect(accuracyReportFor(a, 'chess_com_style').white.overall).toBe(70);
  });
});
