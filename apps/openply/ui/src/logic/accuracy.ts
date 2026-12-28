import type { AccuracyMethod, AccuracyReport, Color, PlyAnalysis, Score } from '../data/types';
import { chesscomCentipawns } from './grading';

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

function chesscomWinChance(score: Score): number {
  if (score.kind === 'mate') return score.value > 0 ? 1 : 0;
  return 1 / (1 + Math.exp(-0.003 * chesscomCentipawns(score.value)));
}

/**
 * chess.com-style accuracy points a move costs, 0..200. Mirrors `chesscom_move_penalty` in
 * openply-analysis/accuracy.rs: fitted to public accuracies, since chess.com does not publish its
 * formula (docs/accuracy-chesscom.md).
 */
export function chesscomMovePenalty(p: Pick<PlyAnalysis, 'class' | 'score_before' | 'score_after'>): number {
  if (p.class === 'book' || p.class === 'best' || p.class === 'great' || p.class === 'brilliant') return 0;
  const lost = Math.max(0, chesscomWinChance(p.score_before) - chesscomWinChance(p.score_after));
  return 200 * (1 - Math.exp(-5 * lost));
}

/** 100 minus the mean penalty of the moves that were not forced, never below 0. */
export function chesscomAccuracy(plies: Pick<PlyAnalysis, 'class' | 'score_before' | 'score_after'>[]): number | null {
  const counted = plies.filter((p) => p.class !== 'forced');
  if (counted.length === 0) return null;
  return Math.max(0, 100 - counted.reduce((sum, p) => sum + chesscomMovePenalty(p), 0) / counted.length);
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

/**
 * (volatility-weighted mean + harmonic mean) / 2, over the given moves. The harmonic mean counts a
 * move as at least 1, as Lichess and `harmonic_mean` in openply-analysis/accuracy.rs do.
 */
export function aggregateAccuracy(moves: MoveAcc[]): number | null {
  const m = moves.filter((x) => !x.excluded);
  if (m.length === 0) return null;
  const wsum = m.reduce((a, x) => a + x.weight, 0);
  const weighted = wsum > 0 ? m.reduce((a, x) => a + x.acc * x.weight, 0) / wsum : 0;
  const harmonic = m.length / m.reduce((a, x) => a + 1 / Math.max(x.acc, 1), 0);
  return (weighted + harmonic) / 2;
}
