import type { MoveClass, Score } from '../data/types';

// Mirror openply-analysis/tuning.rs EpCurve::default, not the display win percentage.
export function classPoints(score: Score, rating: number | null): number {
  const cp = score.kind === 'cp' ? score.value : score.value > 0 ? 7000 : -7000;
  const factor = Math.exp(0.035 * Math.max(0, 2300 - (rating ?? 2300)) / 100);
  const logistic = (scale: number) => 1 / (1 + Math.exp(-cp / (scale * factor)));
  return 0.85 * logistic(125) + 0.15 * logistic(3300);
}

// Only identical scores from the same search can tie the engine's first choice.
export function sameScore(a: Score, b: Score): boolean {
  return a.kind === b.kind && a.value === b.value;
}

export function lossBand(loss: number): MoveClass {
  const adjusted = loss - 1e-9;
  return adjusted <= 0.02 ? 'excellent' : adjusted <= 0.05 ? 'good'
    : adjusted <= 0.10 ? 'inaccuracy' : adjusted <= 0.20 ? 'mistake' : 'blunder';
}
