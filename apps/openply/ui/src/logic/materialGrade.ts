import { Chess } from 'chess.js';
import { materialBalance } from '../data/chessutil';
import type { MoveClass } from '../data/types';

// Mirrors openply-analysis: material.rs (shed, quiet_reply_and_answer) and material_class in
// grade.rs, with the thresholds of grade.rs.
const WINDOW = 7;
const EDGE = 1e-9;

/** The position after each move of `line` from `fen`, up to the first illegal one. */
function replay(fen: string, line: readonly string[]): { quiet: boolean; balance: number }[] {
  const chess = new Chess(fen);
  const side = chess.turn() === 'w' ? 1 : -1;
  const steps: { quiet: boolean; balance: number }[] = [];
  for (const uci of line.slice(0, WINDOW)) {
    try {
      const move = chess.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci[4] });
      steps.push({
        quiet: !move.captured && !move.promotion && !chess.isCheck(),
        balance: side * materialBalance(chess.fen()),
      });
    } catch {
      break;
    }
  }
  return steps;
}

/** Pawns the mover is down once the exchanges in `line` settle; null without a reply to read. */
export function shed(fen: string, line: readonly string[]): number | null {
  const start = materialBalance(fen) * (fen.split(' ')[1] === 'b' ? -1 : 1);
  const after = replay(fen, line).slice(1).map((step) => step.balance - start);
  if (after.length === 0) return null;
  // A deficit counts only if it survives the mover's own answer.
  const settled = after.length === 1 ? after : after.slice(1).map((value, i) => Math.max(value, after[i]!));
  return Math.max(0, -Math.min(...settled));
}

export interface MaterialFacts {
  fen: string;
  uci: string;
  bestPv: readonly string[];
  replyPv: readonly string[];
  /** The grade from the loss alone. */
  band: MoveClass;
  loss: number;
  pointsBefore: number;
  cpLost: number;
  rating: number | null;
}

/** The grade when the material says something else than the loss, otherwise null. */
export function materialClass(facts: MaterialFacts): MoveClass | null {
  const { fen, band, loss, pointsBefore, rating } = facts;
  if (band === 'best' || band === 'mistake') return null;
  const line = [facts.uci, ...facts.replyPv];
  const lost = shed(fen, line);
  if (lost == null) return null;
  if (band === 'blunder') {
    // A lone pawn that falls later in a quiet line is weak evidence.
    const pair = replay(fen, line).slice(1, 3);
    const quiet = pair.length === 2 && pair.every((step) => step.quiet);
    return lost === 0 || (lost === 1 && quiet) ? 'mistake' : null;
  }
  if (lost < 2 || (rating != null && rating < 1000)) return null;
  // In a lost position the best line can cost as much; then the move is not to blame.
  if (pointsBefore < 0.05 && (shed(fen, facts.bestPv) ?? 0) >= lost && loss <= 0.1 + EDGE) return null;
  const thrownIn = pointsBefore < 0.05 && facts.cpLost >= 60;
  return thrownIn || (pointsBefore < 0.35 && loss > 0.05 + EDGE) ? 'mistake' : null;
}
