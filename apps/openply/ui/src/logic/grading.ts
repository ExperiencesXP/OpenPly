import type { Score } from '../data/types';

// Mirror openply-analysis/tuning.rs EpCurve::default, not the display win percentage.
export function classPoints(score: Score, rating: number | null): number {
  const cp = score.kind === 'cp' ? score.value : score.value > 0 ? 7000 : -7000;
  const factor = Math.exp(0.07 * Math.max(0, 2300 - (rating ?? 2300)) / 100);
  const logistic = (scale: number) => 1 / (1 + Math.exp(-cp / (scale * factor)));
  return 0.85 * logistic(110) + 0.15 * logistic(3300);
}
