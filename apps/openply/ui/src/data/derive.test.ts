import { describe, expect, it } from 'vitest';
import { aggregateAccuracy, volatilityWeights } from '../logic/accuracy';
import { scoreToWinPct, toWhitePov } from '../logic/evalmath';
import { accuracyReports } from './derive';
import type { Phase, PlyAnalysis } from './types';

/** `n` plies of which the last `endgame` belong to the endgame, with evaluations that swing. */
function plies(n: number, endgame: number): PlyAnalysis[] {
  const cp = (i: number) => (i > n - endgame ? (i % 2 ? 250 : -150) : i * 3);
  return Array.from({ length: n }, (_, i) => {
    const color = i % 2 ? 'b' : 'w';
    const sign = color === 'w' ? 1 : -1;
    return {
      ply: i + 1, color, class: 'good', phase: (i >= n - endgame ? 'endgame' : 'opening') as Phase,
      score_before: { kind: 'cp', value: sign * cp(i) }, score_after: { kind: 'cp', value: sign * cp(i + 1) },
      move_accuracy: 40 + ((i * 7) % 60),
    } as unknown as PlyAnalysis;
  });
}

describe('accuracyReports', () => {
  it('weighs the moves of a phase inside that phase, like the Rust grader', () => {
    const all = plies(60, 12);
    const alone = all.slice(48);
    const wins = [alone[0]!.score_before, ...alone.map((p) => p.score_after)]
      .map((score, i) => scoreToWinPct(toWhitePov(score, alone[Math.max(0, i - 1)]!.color)));
    const weights = volatilityWeights(wins);
    const expected = aggregateAccuracy(alone
      .map((p, i) => ({ color: p.color, acc: p.move_accuracy, excluded: false, weight: weights[i]! }))
      .filter((m) => m.color === 'w'));
    const report = accuracyReports(all).lichess.white;
    expect(report.endgame).toBeCloseTo(expected!, 9);
    expect(report.middlegame).toBeNull();
    // A phase on its own scores as it does inside the game.
    expect(accuracyReports(alone).lichess.white.overall).toBeCloseTo(report.endgame!, 9);
  });
});
