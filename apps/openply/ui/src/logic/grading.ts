import type { MoveClass, Score } from '../data/types';

// Mirror openply-analysis/tuning.rs EpCurve::default, not the display win percentage.
export function classPoints(score: Score, rating: number | null): number {
  const cp = score.kind === 'cp' ? score.value : score.value > 0 ? 7000 : -7000;
  const factor = Math.exp(0.05 * Math.max(0, 2300 - (rating ?? 2300)) / 100);
  const logistic = (scale: number, at = 0) => 1 / (1 + Math.exp(-(cp - at * factor) / (scale * factor)));
  const smooth = 0.85 * logistic(125) + 0.15 * logistic(3300);
  return 0.88 * smooth + 0.06 * (logistic(25, 115) + logistic(25, -115));
}

/**
 * Whether a move is as good as the engine's first choice (ties_for_best). `stored` means both
 * scores come from the same search; otherwise `after` comes from the search after the move.
 */
export function tiesForBest(best: Score, after: Score, stored: boolean): boolean {
  if (best.kind === 'cp' && after.kind === 'cp') return best.value - after.value <= (stored ? 10 : 0);
  return stored && best.kind === after.kind && best.value === after.value;
}

/** The band of a loss, given the expected points before the move: Excellent is wider in a decided game. */
export function lossBand(loss: number, pointsBefore = 0.5): MoveClass {
  const adjusted = loss - 1e-9;
  return adjusted <= (pointsBefore >= 0.85 || pointsBefore <= 0.15 ? 0.04 : 0.02) ? 'excellent' : adjusted <= 0.05 ? 'good'
    : adjusted <= 0.10 ? 'inaccuracy' : adjusted <= 0.20 ? 'mistake' : 'blunder';
}
