import { PIECE_VALUES, playUci } from '../data/chessutil';
import type { Color, PlyAnalysis, PlyPosition } from '../data/types';
import { t as tr } from '../i18n';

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
  return color === 'w' ? tr('summary.white') : tr('summary.black');
}

/** The piece as the object of a sentence: with the article and case each language needs. */
function pieceForm(form: 'a' | 'the' | 'with', piece: 'p' | 'n' | 'b' | 'r' | 'q' | 'k'): string {
  const role = ({ p: 'pawn', n: 'knight', b: 'bishop', r: 'rook', q: 'queen', k: 'king' } as const)[piece];
  return tr(`pieceForm.${form}.${role}`);
}

function promotionName(piece: 'p' | 'n' | 'b' | 'r' | 'q' | 'k'): string {
  switch (piece) {
    case 'n': return tr('boardPromo.knight');
    case 'b': return tr('boardPromo.bishop');
    case 'r': return tr('boardPromo.rook');
    default: return tr('boardPromo.queen');
  }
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

    let detail = move.promotion
      ? tr('lineStudy.movesPiecePromotes', { side, piece: pieceForm('the', move.piece), from: move.from, to: move.to, promotion: promotionName(move.promotion) })
      : tr('lineStudy.movesPiece', { side, piece: pieceForm('the', move.piece), from: move.from, to: move.to });
    if (move.isKingsideCastle()) detail = tr('lineStudy.castlesKingside', { side });
    if (move.isQueensideCastle()) detail = tr('lineStudy.castlesQueenside', { side });
    if (move.captured) {
      if (move.isEnPassant()) {
        detail = tr('lineStudy.capturesEnPassant', { side, to: move.to });
      } else if (move.promotion) {
        detail = tr('lineStudy.takesPiecePromotes', { side, captured: pieceForm('a', move.captured), piece: pieceForm('with', move.piece), to: move.to, promotion: promotionName(move.promotion) });
      } else {
        detail = tr('lineStudy.takesPiece', { side, captured: pieceForm('a', move.captured), piece: pieceForm('with', move.piece), to: move.to });
      }
    }
    const mate = chess.isCheckmate();
    const stalemate = chess.isStalemate();
    if (mate) detail = tr('lineStudy.checkmate', { detail });
    else if (stalemate) detail = tr('lineStudy.stalemate', { detail });
    else if (chess.isCheck()) detail = tr('lineStudy.check', { detail });
    fen = chess.fen();
    steps.push({ fen, uci, label, detail, balance });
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
  lines.push({ name: tr('lineStudy.played'), steps: played });
  if (p.best_uci && p.best_uci !== p.uci) {
    const pv = p.best_pv[0] === p.best_uci ? p.best_pv
      : pos.lines.find(line => line.uci === p.best_uci)?.pv ?? [];
    const steps = traceLine(pos.fen_before, candidateMoves(p.best_uci, pv));
    if (steps.length) lines.push({ name: tr('lineStudy.best'), steps });
  }
  if (attempt && attempt !== p.uci && attempt !== p.best_uci) {
    const pv = pos.lines.find(line => line.uci === attempt)?.pv ?? [];
    const steps = traceLine(pos.fen_before, candidateMoves(attempt, pv));
    if (steps.length) lines.push({ name: tr('lineStudy.yourTry'), steps });
  }
  return lines;
}
