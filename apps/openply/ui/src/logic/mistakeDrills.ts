import { Chess } from 'chess.js';
import { DEFAULT_CLASS_LABELS, MOVE_CLASSES, retryEligible, type MoveClass, type ReviewBundle, type Score } from '../data/types';
import type { Puzzle } from '../data/puzzleTypes';
import { classPoints, lossBand, tiesForBest } from './grading';
import { puzzleStep, type PuzzleSolveState } from './puzzles';

export const targets = {
  improve: 'Better than the original',
  good: 'Good or better',
  excellent: 'Excellent or better',
};
export type Target = keyof typeof targets;
const preference = 'openply.puzzles.mistakes.target';

export function readTarget(): Target {
  try {
    const saved = localStorage.getItem(preference);
    if (saved === 'good' || saved === 'excellent') return saved;
  } catch { /* Storage can be disabled. */ }
  return 'improve';
}

export function saveTarget(target: Target): void {
  try { localStorage.setItem(preference, target); } catch { /* Keep the session choice. */ }
}

export function accepts(original: MoveClass, candidate: MoveClass, target: Target): boolean {
  if (!retryEligible(original) || candidate === 'forced' || candidate === 'book') return false;
  const rank = MOVE_CLASSES.indexOf(candidate);
  return rank >= 0 && rank < MOVE_CLASSES.indexOf(original)
    && (target === 'improve' || rank <= MOVE_CLASSES.indexOf(target));
}

export { lossBand } from './grading';

// Mirrors the forced-mate table of openply-analysis/grade.rs (mate_created_class, mate_lost_class,
// mate_delayed_class, mate_shortened_class). Why Not shows only the plain band, while Review can
// also apply rules that need the game or the line: Book, a returned gift, material lost.
export function grade(before: Score, after: Score, loss: number, pointsBefore: number, pointsAfter: number): MoveClass {
  if (after.kind === 'mate' && after.value < 0) {
    if (before.kind === 'mate' && before.value < 0) {
      const sooner = after.value - before.value;
      return (after.value === -1 && sooner >= 2) || (after.value === -2 && sooner >= 3) ? 'inaccuracy' : 'excellent';
    }
    if (before.kind !== 'cp' || before.value >= -150) return 'blunder';
    return after.value >= -3 ? 'mistake' : before.value < -900 ? 'good' : 'inaccuracy';
  }
  if (before.kind === 'mate' && before.value > 0) {
    const mate = before.value;
    if (after.kind === 'cp') return mate <= 3 || pointsAfter < 0.76 - 1e-9 ? 'miss' : 'good';
    const slower = after.value - mate;
    if (slower > 0) {
      if (mate === 1 || (mate === 2 && slower >= 2)) return 'miss';
      return mate === 2 || (mate === 3 && slower >= 2) ? 'good' : 'excellent';
    }
  }
  return lossBand(loss, pointsBefore);
}

export interface DrillSource {
  getBundle(id: string): Promise<Pick<ReviewBundle, 'analysis' | 'positions'>>;
  analysePosition?(fen: string, depth: number): Promise<{ lines: { score: Score }[] }>;
}

export function asDrill(puzzle: Puzzle): Puzzle {
  // A review decision ends after one move, even if the puzzle also has a forcing line.
  return { ...puzzle, moves: puzzle.moves.slice(0, 1), accepted_moves: [] };
}

export async function playDrill(state: PuzzleSolveState, uci: string, target: Target, source: DrillSource): Promise<PuzzleSolveState> {
  const origin = state.puzzle.origin;
  if (!origin || state.status !== 'active') throw new Error('Missing game position.');
  const board = new Chess(state.startFen);
  const move = board.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci.slice(4) || undefined });
  const { analysis, positions } = await source.getBundle(origin.game_id);
  const ply = analysis.plies.find(p => p.ply === origin.ply);
  const position = positions.find(p => p.ply === origin.ply);
  if (!ply || !retryEligible(ply.class) || (position && new Chess(position.fen_before).fen() !== new Chess(state.startFen).fen())) {
    throw new Error('This position has changed. Open the game to review it.');
  }
  const original = uci === ply.uci;
  const best = uci === ply.best_uci || board.isCheckmate();
  let candidate: MoveClass;
  let improvesLoss = true;
  if (original) candidate = ply.class;
  else if (best) candidate = uci === ply.best_uci ? ply.best_class ?? 'best' : 'best';
  else {
    const lines = position?.lines ?? [];
    const stored = lines.find(line => line.uci === uci);
    const before = lines[0]?.score ?? ply.score_before;
    const rating = ply.color === 'w' ? analysis.grading.white_rating : analysis.grading.black_rating;
    let after: Score;
    if (stored) after = stored.score;
    else if (board.isDraw()) after = { kind: 'cp', value: 0 };
    else {
      const reply = (await source.analysePosition?.(board.fen(), 16))?.lines[0]?.score;
      if (!reply) throw new Error('No evaluation for this move. Start the local engine or try another move.');
      after = { ...reply, value: -reply.value };
    }
    // Review grades the same-search loss, and an unlisted move at no better than the worst
    // retained line (classification_loss).
    const bestPoints = classPoints(before, rating);
    const bandLoss = Math.max(0, bestPoints - classPoints(after, rating));
    const floor = stored ? undefined : lines.at(-1)?.score;
    const loss = floor ? Math.max(bandLoss, bestPoints - classPoints(floor, rating)) : bandLoss;
    // Miss and mate overrides can cross loss bands. A higher label alone must
    // never reward giving up more expected points than the original move.
    improvesLoss = loss < ply.ep_loss || loss <= 1e-9;
    candidate = tiesForBest(before, after, Boolean(stored)) ? 'best' : grade(before, after, loss, bestPoints, classPoints(after, rating));
  }
  const solved = !original && improvesLoss && accepts(ply.class, candidate, target);
  const comparison = `${ply.san} (${DEFAULT_CLASS_LABELS[ply.class]}) to ${move.san} (${DEFAULT_CLASS_LABELS[candidate]})`;
  const feedback = solved ? 'Solved!' : improvesLoss ? 'Try again.' : 'Find a move that loses fewer expected points.';
  return {
    ...state, attempts: state.attempts + 1, index: solved ? 1 : 0,
    fen: solved ? board.fen() : state.startFen,
    lastMove: { from: move.from, to: move.to }, played: [puzzleStep(move, candidate)],
    status: solved ? 'solved' : 'failed', feedback: solved ? 'correct' : 'wrong', hint: null,
    message: original ? `You replayed ${ply.san} (${DEFAULT_CLASS_LABELS[ply.class]}). Try another move.`
      : `${comparison}. ${feedback}`,
  };
}
