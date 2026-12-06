import type { AccuracyMethod, AccuracyReport, Color } from '../data/types';

/**
 * The report computed with `method`. The backend stores the method that was selected at grading
 * time as `accuracy` and the other as `alt_accuracy`, so which slot holds which depends on the
 * game; each report carries its own `method`. Falls back to the slot order the default
 * (`lichess`) setting produces when neither report is tagged with `method`.
 */
export function accuracyReportFor(
  analysis: { accuracy: AccuracyReport; alt_accuracy: AccuracyReport },
  method: AccuracyMethod,
): AccuracyReport {
  if (analysis.accuracy.method === method) return analysis.accuracy;
  if (analysis.alt_accuracy.method === method) return analysis.alt_accuracy;
  return method === 'lichess' ? analysis.accuracy : analysis.alt_accuracy;
}

/**
 * Lichess per-move accuracy (published formula incl. the +1 uncertainty term), win percents are
 * from the mover's point of view.
 */
export function lichessMoveAccuracy(winBefore: number, winAfter: number): number {
  if (winAfter >= winBefore) return 100;
  const raw = 103.1668 * Math.exp(-0.04354 * (winBefore - winAfter)) - 3.1669 + 1;
  return Math.max(0, Math.min(100, raw));
}

/**
 * chess.com-style approximation built on expected points. chess.com does not publish CAPS2's
 * maths, so this is a documented approximation: exponential decay in EP lost (book counts as 100).
 */
export function expectedPointsMoveAccuracy(epLoss: number): number {
  return Math.max(0, Math.min(100, 100 * Math.exp(-4 * Math.max(0, epLoss))));
}

function stdDev(xs: number[]): number {
  const m = xs.reduce((a, b) => a + b, 0) / xs.length;
  return Math.sqrt(xs.reduce((a, b) => a + (b - m) * (b - m), 0) / xs.length);
}

/** Per-move volatility weights, lila's `AccuracyPercent.gameAccuracy` window scheme. */
export function volatilityWeights(whiteWinPcts: number[]): number[] {
  const n = whiteWinPcts.length - 1; // number of moves
  if (n <= 0) return [];
  const windowSize = Math.max(2, Math.min(8, Math.floor(n / 10)));
  const windows: number[][] = [];
  const first = whiteWinPcts.slice(0, windowSize);
  for (let i = 0; i < Math.min(windowSize, whiteWinPcts.length) - 2; i++) windows.push(first);
  for (let i = 0; i + windowSize <= whiteWinPcts.length; i++) {
    windows.push(whiteWinPcts.slice(i, i + windowSize));
  }
  return windows.map((w) => Math.max(0.5, Math.min(12, stdDev(w))));
}

export interface MoveAcc {
  color: Color;
  acc: number;
  /** Excluded moves (forced) carry weight 0 and do not enter the harmonic mean. */
  excluded: boolean;
  weight: number;
}

/** (volatility-weighted mean + harmonic mean) / 2, over the given moves. */
export function aggregateAccuracy(moves: MoveAcc[]): number | null {
  const m = moves.filter((x) => !x.excluded);
  if (m.length === 0) return null;
  const wsum = m.reduce((a, x) => a + x.weight, 0);
  const weighted = wsum > 0 ? m.reduce((a, x) => a + x.acc * x.weight, 0) / wsum : 0;
  const harmonic = m.length / m.reduce((a, x) => a + 1 / Math.max(x.acc, 1e-6), 0);
  return (weighted + harmonic) / 2;
}
