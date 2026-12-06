import { describe, expect, it } from 'vitest';
import type { AccuracyMethod, AccuracyReport } from '../data/types';
import {
  accuracyReportFor,
  aggregateAccuracy,
  expectedPointsMoveAccuracy,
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

describe('expectedPointsMoveAccuracy', () => {
  it('is 100 for no loss and decays', () => {
    expect(expectedPointsMoveAccuracy(0)).toBe(100);
    expect(expectedPointsMoveAccuracy(0.2)).toBeLessThan(expectedPointsMoveAccuracy(0.05));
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
