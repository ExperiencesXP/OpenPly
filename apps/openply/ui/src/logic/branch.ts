import { Chess } from 'chess.js';
import { legalMoveCount, moveUci } from '../data/chessutil';
import { buildCoachNotes } from '../data/coachGen';
import { t as tr } from '../i18n';
import { documentLanguage } from '../i18n/locale';
import type {
  CoachNote,
  Game,
  GameAnalysis,
  MoveClass,
  PlyAnalysis,
  PlyPosition,
  PositionEvaluation,
  ReviewBundle,
  Score,
} from '../data/types';
import { lichessMoveAccuracy } from './accuracy';
import { scoreToEp } from './evalmath';

export interface BranchFeedback {
  uci: string;
  san: string;
  fenBefore: string;
  status: 'ready' | 'analysing' | 'unavailable';
  analysis: PlyAnalysis | null;
  note: CoachNote | null;
  message: string | null;
  /** The grade and note are final, not the quick local estimate. */
  graded?: boolean;
}

function negate(score: Score): Score {
  return { kind: score.kind, value: 0 - score.value };
}

/**
 * Side-to-move score for a finished position with no engine lines (checkmate, stalemate, or
 * insufficient mating material), matching `terminal_score` in `crates/openply-analysis`.
 */
export function terminalScore(fen: string): Score | null {
  try {
    const chess = new Chess(fen);
    if (chess.isCheckmate()) return { kind: 'mate', value: -1 };
    if (chess.isStalemate() || chess.isInsufficientMaterial()) return { kind: 'cp', value: 0 };
  } catch {
    // Invalid FEN.
  }
  return null;
}

function fromPlyLines(fen: string, depth: number, lines: PlyPosition['lines']): PositionEvaluation {
  return {
    fen,
    depth,
    lines: lines.map((line) => ({ uci: line.uci, score: line.score, pv: line.pv, depth, nodes: null })),
  };
}

/** Existing analysis of a mainline FEN, including the terminal position when it has no lines. */
export function positionEvaluationAt(bundle: ReviewBundle, fen: string): PositionEvaluation | null {
  for (const [i, pos] of bundle.positions.entries()) {
    if (pos.fen_before === fen) return fromPlyLines(fen, pos.depth, pos.lines);
    if (pos.fen_after === fen && i === bundle.positions.length - 1) {
      return { fen, depth: 0, lines: [] };
    }
  }
  return null;
}

/** Evaluation of the position after a cached root line, from the new side to move's point of view. */
export function positionEvaluationAfterLine(
  fen: string,
  line: PositionEvaluation['lines'][number],
  _depth: number,
): PositionEvaluation {
  const pv = line.pv.slice(1);
  return {
    fen,
    // A continuation is a preview, not a search rooted at this FEN.
    depth: 0,
    lines: [{ uci: pv[0] ?? '', score: negate(line.score), pv, depth: 0, nodes: null }],
  };
}

function sanLine(fen: string, pv: string[]): string[] {
  let chess: Chess;
  try {
    chess = new Chess(fen);
  } catch {
    return [];
  }
  const sans: string[] = [];
  for (const uci of pv) {
    const move = moveUci(chess, uci);
    if (!move) break;
    sans.push(move.san);
  }
  return sans;
}

function plyPosition(fenBefore: string, after: PositionEvaluation, before: PositionEvaluation): PlyPosition {
  return {
    ply: 0,
    fen_before: fenBefore,
    fen_after: after.fen,
    depth: after.depth,
    legal_moves: legalMoveCount(fenBefore),
    sacrifice: false,
    lines: before.lines.map((line) => ({
      uci: line.uci,
      score: line.score,
      pv: line.pv,
      pv_san: sanLine(fenBefore, line.pv),
    })),
  };
}

function classForLoss(loss: number, legalMoves: number): MoveClass {
  if (legalMoves === 1) return 'forced';
  if (loss === 0) return 'best';
  if (loss <= 0.02) return 'excellent';
  if (loss <= 0.05) return 'good';
  if (loss <= 0.1) return 'inaccuracy';
  if (loss <= 0.2) return 'mistake';
  return 'blunder';
}

export interface BranchFeedbackInput {
  game: Game;
  ply: number;
  uci: string;
  san: string;
  fenBefore: string;
  before: PositionEvaluation | null;
  after: PositionEvaluation;
}

/** Grade a branch move only from actual cached/backend evaluations on both sides of the move. */
export function makeBranchFeedback(input: BranchFeedbackInput): BranchFeedback {
  const best = input.before?.lines[0];
  let boardAfter: Chess | null = null;
  try {
    boardAfter = new Chess(input.after.fen);
  } catch {
    boardAfter = null;
  }
  const isCheckmate = boardAfter?.isCheckmate() ?? false;
  const isStalemate = boardAfter?.isStalemate() ?? false;
  const isDeadDraw = boardAfter?.isInsufficientMaterial() ?? false;
  // Checkmate and stalemate are scored from the board (matches Rust `position_score`); dead draws
  // fall back to 0.0 when the engine returns no lines.
  const afterScore: Score | null = isCheckmate
    ? { kind: 'mate', value: -1 }
    : isStalemate
      ? { kind: 'cp', value: 0 }
      : input.after.lines[0]?.score ?? (isDeadDraw ? { kind: 'cp', value: 0 } : null);
  if (!best || !afterScore) {
    return {
      uci: input.uci,
      san: input.san,
      fenBefore: input.fenBefore,
      status: 'ready',
      analysis: null,
      note: null,
      message: tr('reviewAction.branchNeedsBothSides'),
    };
  }

  const scoreAfter = negate(afterScore);
  const epBefore = scoreToEp(best.score);
  const epAfter = scoreToEp(scoreAfter);
  const loss = isCheckmate ? 0 : Math.max(0, epBefore - epAfter);
  const position = plyPosition(input.fenBefore, input.after, input.before!);
  const analysis: PlyAnalysis = {
    ply: input.ply,
    color: input.fenBefore.split(' ')[1] === 'b' ? 'b' : 'w',
    san: input.san,
    uci: input.uci,
    phase: input.ply <= Math.max(8, input.game.opening?.book_plies ?? 0) ? 'opening' : 'middlegame',
    score_before: best.score,
    score_after: scoreAfter,
    ep_before: epBefore,
    ep_after: epAfter,
    ep_loss: loss,
    class: isCheckmate ? (position.legal_moves === 1 ? 'forced' : 'best') : classForLoss(loss, position.legal_moves),
    overridden_band: null,
    turning_point: false,
    best_uci: best.uci || null,
    best_pv: best.pv,
    ep_if_best: epBefore,
    think_ms: null,
    pressure: null,
    motifs: [],
    blunder_cause: null,
    move_accuracy: lichessMoveAccuracy(epBefore * 100, epAfter * 100),
  };
  const generated = buildCoachNotes(input.game, { plies: [analysis] } as GameAnalysis, [position])[0] ?? null;
  // These sentences are English. In another language only the grade and the arrows stand, until the
  // desktop's own note arrives.
  const note = generated && documentLanguage() !== 'en'
    ? { ...generated, why: [], better: [], missed: [], time: [], deeper: [], aside: [], buttons: [], replies: [] }
    : generated;
  return { uci: input.uci, san: input.san, fenBefore: input.fenBefore, status: 'ready', analysis, note, message: null };
}
