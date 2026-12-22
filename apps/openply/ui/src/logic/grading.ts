import type { MoveClass, Score } from '../data/types';

type Table = readonly (readonly [number, number])[];

// Mirrors openply-analysis/chesscom.rs and EpCurve::default, not the display win percentage.
// Stockfish centipawns and Chess.com's for the same positions.
const UNITS: Table = [
  [0, 0], [25, 19], [50, 43], [75, 72], [100, 104], [125, 140], [150, 183],
  [175, 229], [200, 294], [225, 360], [250, 438], [275, 520], [300, 583], [350, 712],
  [400, 786], [450, 846], [500, 892], [600, 966], [700, 1010], [800, 1050], [1000, 1123],
  [3000, 3000], [100000, 100000],
];
// Chess.com's centipawns and the expected points above one half.
const CURVE: Table = [
  [0, 0], [15, 0.027], [30, 0.053], [45, 0.079], [60, 0.104], [75, 0.128], [90, 0.161],
  [105, 0.198], [120, 0.23], [135, 0.262], [150, 0.29], [170, 0.323], [190, 0.353], [215, 0.379],
  [240, 0.397], [270, 0.414], [300, 0.432], [340, 0.448], [380, 0.463], [430, 0.474], [500, 0.486],
  [600, 0.497], [700, 0.498], [1100, 0.499], [3000, 0.4995], [7000, 0.5],
];

function interpolate(table: Table, at: number): number {
  const size = Math.abs(at);
  const i = table.findIndex(([x]) => size <= x);
  if (i <= 0) return i === 0 ? table[0]![1] : Math.sign(at) * table.at(-1)![1];
  const [x0, y0] = table[i - 1]!;
  const [x1, y1] = table[i]!;
  return Math.sign(at) * (y0 + (size - x0) * (y1 - y0) / (x1 - x0));
}

/** A Stockfish evaluation in Chess.com's centipawns. */
export function chesscomCentipawns(cp: number): number {
  return interpolate(UNITS, cp);
}

export function classPoints(score: Score, rating: number | null): number {
  if (score.kind === 'mate') return score.value > 0 ? 1 : 0;
  const factor = Math.exp(0.05 * Math.max(0, 2300 - (rating ?? 2300)) / 100);
  return 0.5 + interpolate(CURVE, chesscomCentipawns(score.value / factor));
}

/**
 * Whether a move is as good as the engine's first choice (ties_for_best). `stored` means both
 * scores come from the same search; otherwise `after` comes from the search after the move.
 */
export function tiesForBest(best: Score, after: Score, stored: boolean): boolean {
  if (best.kind === 'cp' && after.kind === 'cp') return best.value - after.value <= (stored ? 10 : 0);
  return stored && best.kind === after.kind && best.value === after.value;
}

/** The band of a loss in expected points. */
export function lossBand(loss: number): MoveClass {
  const adjusted = loss - 1e-9;
  return adjusted <= 0.02 ? 'excellent' : adjusted <= 0.05 ? 'good'
    : adjusted <= 0.10 ? 'inaccuracy' : adjusted <= 0.20 ? 'mistake' : 'blunder';
}
