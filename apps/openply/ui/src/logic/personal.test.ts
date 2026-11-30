import { describe, expect, it } from 'vitest';
import type { InsightsReport } from '../data/insightsTypes';
import type { Game, GameAnalysis, GamePrinciples, PlyAnalysis } from '../data/types';
import { conversionMoments, habitLine, levelComparison } from './personal';

function report(overrides: Partial<InsightsReport['trends']> = {}, extra: Partial<InsightsReport> = {}): InsightsReport {
  return {
    games_analysed: 40,
    summary: { mean_accuracy: 74.7 },
    principles: [],
    trends: {
      causes: [
        { cause: 'hung_piece', label: 'Hung a piece', count: 34, share: 0.42 },
        { cause: 'mate', label: 'Allowed a forced mate', count: 2, share: 0.02 },
        { cause: 'other', label: 'Other', count: 45, share: 0.56 },
      ],
      pressure: [
        { pressure: 'comfortable', label: 'Comfortable', moves: 2400, errors: 170, error_rate: 0.07 },
        { pressure: 'scramble', label: 'Scramble', moves: 440, errors: 120, error_rate: 0.27 },
      ],
      phases: [
        { phase: 'opening', accuracy: 86.4, games: 40 },
        { phase: 'endgame', accuracy: 69.9, games: 3 },
      ],
      ...overrides,
    },
    ...extra,
  } as unknown as InsightsReport;
}

const ply = (over: Partial<PlyAnalysis>): PlyAnalysis =>
  ({ ply: 8, color: 'b', class: 'blunder', blunder_cause: null, pressure: null, ...over }) as PlyAnalysis;

describe('habitLine', () => {
  it('names a recurring blunder cause on the owner’s own error', () => {
    const line = habitLine(report(), ply({ blunder_cause: 'hung_piece' }), 'b', null);
    expect(line).toEqual({ kind: 'cause', text: '“Hung a piece” is behind 42% of your serious errors (34 of 81 in 40 games).' });
  });

  it('says nothing for the opponent’s moves, good moves, or games without one owner side', () => {
    expect(habitLine(report(), ply({ color: 'w', blunder_cause: 'hung_piece' }), 'b', null)).toBeNull();
    expect(habitLine(report(), ply({ class: 'best', blunder_cause: 'hung_piece' }), 'b', null)).toBeNull();
    expect(habitLine(report(), ply({ blunder_cause: 'hung_piece' }), null, null)).toBeNull();
  });

  it('skips the catch-all and rare causes', () => {
    expect(habitLine(report(), ply({ blunder_cause: 'other' }), 'b', null)).toBeNull();
    expect(habitLine(report(), ply({ blunder_cause: 'mate' }), 'b', null)).toBeNull();
  });

  it('falls back to the principle the move broke, with its trend', () => {
    const principles = {
      rules_version: 'x',
      white: [],
      black: [{ id: 'castle', violations: [{ principle: 'castle', ply: 8 }] }],
    } as unknown as GamePrinciples;
    const r = report({}, {
      principles: [{ id: 'castle', label: 'Castle early', violations: 9, games: 20, games_with_violations: 6, trend: 'worsening' }],
    } as unknown as Partial<InsightsReport>);
    expect(habitLine(r, ply({}), 'b', principles)).toEqual({
      kind: 'principle',
      text: 'You broke “Castle early” in 6 of 20 games, more often lately.',
    });
  });

  it('falls back to the clock band when errors cluster there', () => {
    expect(habitLine(report(), ply({ pressure: 'scramble' }), 'b', null)).toEqual({
      kind: 'pressure',
      text: 'With a scramble clock you err on 27% of moves, against 7% with time in hand.',
    });
  });
});

describe('levelComparison', () => {
  it('compares this game with the owner’s average, phases with enough games only', () => {
    const level = levelComparison(report(), 'rapid', 56.1, { opening: 72.1, endgame: 50 })!;
    expect(level.speed).toBe('rapid');
    expect(level.delta).toBeCloseTo(-18.6, 1);
    expect(level.phases.opening!.delta).toBeCloseTo(-14.3, 1);
    expect(level.phases.endgame).toBeUndefined();
  });

  it('needs enough analysed games and an accuracy', () => {
    expect(levelComparison(report({}, { games_analysed: 4 }), 'rapid', 56, {})).toBeNull();
    expect(levelComparison(report(), 'rapid', null, {})).toBeNull();
  });
});

describe('conversionMoments', () => {
  const p = (n: number, color: 'w' | 'b', before: number, after: number): PlyAnalysis =>
    ({
      ply: n,
      color,
      san: `m${n}`,
      ep_before: before,
      ep_after: after,
      score_before: { kind: 'cp', value: 300 },
      score_after: { kind: 'cp', value: -100 },
    }) as PlyAnalysis;

  it('lists each move that let a winning position go, with whether the thrower still won', () => {
    const game = { result: '1-0' } as Game;
    const analysis = { plies: [p(1, 'w', 0.5, 0.5), p(2, 'b', 0.8, 0.3), p(3, 'w', 0.9, 0.45), p(4, 'b', 0.6, 0.2)] } as GameAnalysis;
    const moments = conversionMoments(game, analysis);
    expect(moments.map((m) => [m.ply, m.thrower, m.recovered])).toEqual([
      [2, 'b', false],
      [3, 'w', true],
    ]);
    expect(moments[0]).toMatchObject({ before: '\u22123.0', after: '+1.0' });
  });
});
