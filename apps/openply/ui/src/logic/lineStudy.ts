import { PIECE_NAMES, PIECE_VALUES, playUci } from '../data/chessutil';
import type { Color, PlyAnalysis, PlyPosition } from '../data/types';

export interface LineStep {
  fen: string;
  uci: string;
  label: string;
  detail: string;
  /** Net change in material since the starting diagram, in pawn units for the first mover. */
  balance: number;
}

export interface StudyLine {
  name: string;
  steps: LineStep[];
}

export function sideName(color: Color): string {
  return color === 'w' ? 'White' : 'Black';
}

/** Rebuild notation and facts locally. Never play past a broken prefix or a terminal position. */
export function traceLine(fen: string, moves: readonly string[]): LineStep[] {
  const steps: LineStep[] = [];
  const first = fen.split(' ')[1];
  let balance = 0;
  for (const uci of moves.slice(0, 24)) {
    if (!/^[a-h][1-8][a-h][1-8][qrbn]?$/.test(uci)) break;
    const played = playUci(fen, uci);
    if (!played) break;
    const { move, chess } = played;
    const side = sideName(move.color);
    const number = fen.split(' ')[5];
    const label = `${number}${move.color === 'w' ? '.' : '…'} ${move.san}`;
    const gain = (move.captured ? PIECE_VALUES[move.captured] : 0)
      + (move.promotion ? PIECE_VALUES[move.promotion] - PIECE_VALUES.p : 0);
    balance += move.color === first ? gain : -gain;

    let action = `moves the ${PIECE_NAMES[move.piece]} from ${move.from} to ${move.to}`;
    if (move.isKingsideCastle()) action = 'castles kingside';
    if (move.isQueensideCastle()) action = 'castles queenside';
    if (move.captured) {
      action = `takes a ${PIECE_NAMES[move.captured]} with the ${PIECE_NAMES[move.piece]} on ${move.to}`;
      if (move.isEnPassant()) action = `captures en passant on ${move.to}`;
    }
    if (move.promotion) action += ` and promotes to a ${PIECE_NAMES[move.promotion]}`;
    const mate = chess.isCheckmate();
    const stalemate = chess.isStalemate();
    const result = mate ? ' Checkmate.' : stalemate ? ' Stalemate.' : chess.isCheck() ? ' Check.' : '';
    fen = chess.fen();
    steps.push({ fen, uci, label, detail: `${side} ${action}.${result}`, balance });
    if (mate || stalemate || chess.isInsufficientMaterial()) break;
  }
  return steps;
}

/** Never splice a different candidate's continuation onto a move when passes disagree. */
export function candidateMoves(uci: string, pv: readonly string[]): readonly string[] {
  return pv[0] === uci ? pv : [uci];
}

export function reviewLines(p: PlyAnalysis, pos: PlyPosition, next?: PlyPosition, attempt?: string | null): StudyLine[] {
  const lines: StudyLine[] = [];
  if (pos.ply !== p.ply) return [];
  const reply = next?.ply === p.ply + 1 && next.fen_before === pos.fen_after ? next.lines[0] : undefined;
  const stored = pos.lines.find(line => line.uci === p.uci);
  const continuation = reply ? [p.uci, ...candidateMoves(reply.uci, reply.pv)]
    : candidateMoves(p.uci, stored?.pv ?? []);
  const played = traceLine(pos.fen_before, continuation);
  if (!played.length) return [];
  lines.push({ name: 'Played', steps: played });
  if (p.best_uci && p.best_uci !== p.uci) {
    const pv = p.best_pv[0] === p.best_uci ? p.best_pv
      : pos.lines.find(line => line.uci === p.best_uci)?.pv ?? [];
    const steps = traceLine(pos.fen_before, candidateMoves(p.best_uci, pv));
    if (steps.length) lines.push({ name: 'Best', steps });
  }
  if (attempt && attempt !== p.uci && attempt !== p.best_uci) {
    const pv = pos.lines.find(line => line.uci === attempt)?.pv ?? [];
    const steps = traceLine(pos.fen_before, candidateMoves(attempt, pv));
    if (steps.length) lines.push({ name: 'Your try', steps });
  }
  return lines;
}
