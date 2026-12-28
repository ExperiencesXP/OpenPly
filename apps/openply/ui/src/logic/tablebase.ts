import { Chess } from 'chess.js';
import type {
  ReviewTablebaseMove,
  ReviewTablebaseReport,
  TablebaseMove,
  TablebaseResponse,
} from '../data/appTypes';
import { playUci } from '../data/chessutil';
import { t } from '../i18n';

export interface TablebaseEligibility {
  eligible: boolean;
  pieceCount: number;
  halfmoveClock: number;
  pliesToFifty: number;
  reason: string | null;
}

export function checkTablebaseEligibility(fen: string): TablebaseEligibility {
  const chess = new Chess(fen);
  const pieceCount = chess
    .board()
    .flat()
    .filter((piece) => piece !== null).length;
  const parts = fen.trim().split(/\s+/);
  const castling = parts[2] ?? '-';
  const halfmoveClock = Math.max(0, Number.parseInt(parts[4] ?? '0', 10) || 0);
  const pliesToFifty = Math.max(0, 100 - halfmoveClock);

  if (pieceCount > 7) {
    return {
      eligible: false,
      pieceCount,
      halfmoveClock,
      pliesToFifty,
      reason: `Syzygy tablebases cover up to 7 pieces (${pieceCount} pieces on the board).`,
    };
  }
  if (castling !== '-') {
    return {
      eligible: false,
      pieceCount,
      halfmoveClock,
      pliesToFifty,
      reason: 'Syzygy tablebases do not cover positions with remaining castling rights.',
    };
  }
  return {
    eligible: true,
    pieceCount,
    halfmoveClock,
    pliesToFifty,
    reason: null,
  };
}

function isZeroingMove(fen: string, mv: TablebaseMove): boolean {
  if (mv.zeroing) return true;
  const played = playUci(fen, mv.uci);
  if (!played) return false;
  return played.move.piece === 'p' || played.move.captured !== undefined;
}

function classifyMove(fen: string, halfmoveClock: number, mv: TablebaseMove): ReviewTablebaseMove {
  const zeroing = isZeroingMove(fen, mv);
  const nextHmc = zeroing ? 0 : halfmoveClock + 1;
  const pliesToFifty = 100 - nextHmc;

  let outcome: 'win' | 'draw' | 'loss' = 'draw';
  let fiftyMoveDraw = false;

  if (mv.checkmate) {
    outcome = 'win';
  } else if (mv.stalemate || mv.insufficient_material) {
    outcome = 'draw';
  } else if (nextHmc >= 100) {
    outcome = 'draw';
    fiftyMoveDraw = true;
  } else if (mv.category === 'loss') {
    if (mv.dtz != null && nextHmc + Math.abs(mv.dtz) > 100) {
      outcome = 'draw';
      fiftyMoveDraw = true;
    } else {
      outcome = 'win';
    }
  } else if (mv.category === 'blessed-loss' || mv.category === 'cursed-win') {
    outcome = 'draw';
    fiftyMoveDraw = true;
  } else if (mv.category === 'draw') {
    outcome = 'draw';
  } else if (mv.category === 'win') {
    if (mv.dtz != null && nextHmc + Math.abs(mv.dtz) > 100) {
      outcome = 'draw';
      fiftyMoveDraw = true;
    } else {
      outcome = 'loss';
    }
  }

  return {
    uci: mv.uci,
    san: mv.san,
    outcome,
    raw_category: mv.category,
    fifty_move_draw: fiftyMoveDraw,
    zeroing,
    dtm: mv.dtm,
    dtz: mv.dtz,
    checkmate: mv.checkmate,
    stalemate: mv.stalemate ?? false,
    insufficient_material: mv.insufficient_material ?? false,
    plies_to_fifty: pliesToFifty,
  };
}

function sortMoves(moves: ReviewTablebaseMove[]): ReviewTablebaseMove[] {
  const groupRank = (o: ReviewTablebaseMove['outcome']) => (o === 'win' ? 0 : o === 'draw' ? 1 : 2);
  const mag = (m: ReviewTablebaseMove) => Math.abs(m.dtm ?? m.dtz ?? 10_000);
  return [...moves].sort((a, b) => {
    const ga = groupRank(a.outcome);
    const gb = groupRank(b.outcome);
    if (ga !== gb) return ga - gb;
    if (a.outcome === 'win') {
      if (a.checkmate !== b.checkmate) return a.checkmate ? -1 : 1;
      return mag(a) - mag(b) || a.san.localeCompare(b.san);
    }
    if (a.outcome === 'draw') {
      if (a.fifty_move_draw !== b.fifty_move_draw) return a.fifty_move_draw ? 1 : -1;
      return mag(a) - mag(b) || a.san.localeCompare(b.san);
    }
    return mag(b) - mag(a) || a.san.localeCompare(b.san);
  });
}

/**
 * Classify raw Lichess Syzygy tablebase output with explicit 50-move rule accounting.
 * Matches `review_tools::classify_tablebase_report` in the Rust backend.
 */
export function classifyTablebaseResponse(
  fen: string,
  raw: TablebaseResponse,
  networkEnabled: boolean,
): ReviewTablebaseReport {
  const el = checkTablebaseEligibility(fen);
  const moves = sortMoves(raw.moves.map((mv) => classifyMove(fen, el.halfmoveClock, mv)));

  let outcome = raw.category;
  let fiftyMoveDraw = false;
  if (raw.checkmate) {
    outcome = 'loss';
  } else if (raw.stalemate || raw.insufficient_material) {
    outcome = 'draw';
  } else if (el.halfmoveClock >= 100) {
    outcome = 'draw';
    fiftyMoveDraw = true;
  } else if (moves.some((m) => m.outcome === 'win')) {
    outcome = 'win';
    fiftyMoveDraw = false;
  } else if (raw.category === 'win') {
    if (raw.dtz != null && el.halfmoveClock + Math.abs(raw.dtz) > 100) {
      outcome = 'draw';
      fiftyMoveDraw = true;
    }
  } else if (raw.category === 'cursed-win' || raw.category === 'blessed-loss') {
    outcome = 'draw';
    fiftyMoveDraw = true;
  } else if (raw.category === 'loss') {
    if (raw.dtz != null && el.halfmoveClock + Math.abs(raw.dtz) > 100 && moves.every((m) => m.outcome !== 'loss')) {
      outcome = 'draw';
      fiftyMoveDraw = true;
    }
  }

  return {
    fen,
    eligible: el.eligible,
    piece_count: el.pieceCount,
    halfmove_clock: el.halfmoveClock,
    plies_to_fifty: el.pliesToFifty,
    reason: el.reason,
    outcome,
    raw_category: raw.category,
    fifty_move_draw: fiftyMoveDraw,
    dtm: raw.dtm,
    dtz: raw.dtz,
    moves,
    network_enabled: networkEnabled,
    requires_opt_in: false,
  };
}

/** An outcome of a tablebase report in the reader's language. */
export function tablebaseOutcome(outcome: string): string {
  if (outcome === 'win') return t('boardView.analysis.win');
  if (outcome === 'loss') return t('boardView.analysis.loss');
  return outcome === 'draw' ? t('boardView.analysis.draw') : outcome;
}
