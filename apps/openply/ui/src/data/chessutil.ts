import { Chess, type Move, type PieceSymbol, type Square } from 'chess.js';

export const PIECE_NAMES: Record<PieceSymbol, string> = {
  p: 'pawn',
  n: 'knight',
  b: 'bishop',
  r: 'rook',
  q: 'queen',
  k: 'king',
};

export const PIECE_VALUES: Record<PieceSymbol, number> = {
  p: 1,
  n: 3,
  b: 3,
  r: 5,
  q: 9,
  k: 0,
};

/** Play a UCI move on a copy of the position. Returns null when it is illegal. */
export function playUci(fen: string, uci: string): { chess: Chess; move: Move } | null {
  try {
    const chess = new Chess(fen);
    const move = chess.move({
      from: uci.slice(0, 2),
      to: uci.slice(2, 4),
      promotion: uci.length > 4 ? uci.slice(4, 5) : undefined,
    });
    return { chess, move };
  } catch {
    return null;
  }
}

/** Legal destination squares per origin square, in chessground's `Dests` shape. */
export function legalDests(chess: Chess): Map<Square, Square[]> {
  const dests = new Map<Square, Square[]>();
  for (const m of chess.moves({ verbose: true })) {
    const list = dests.get(m.from);
    if (list) list.push(m.to);
    else dests.set(m.from, [m.to]);
  }
  return dests;
}

/** Material balance in pawns from white's point of view, from a FEN. */
export function materialBalance(fen: string): number {
  const board = fen.split(' ')[0] ?? '';
  let bal = 0;
  for (const ch of board) {
    const lower = ch.toLowerCase() as PieceSymbol;
    if (!(lower in PIECE_VALUES)) continue;
    const v = PIECE_VALUES[lower];
    bal += ch === lower ? -v : v;
  }
  return bal;
}

/** Non-pawn, non-king material of both sides together, from a FEN. */
export function pieceMaterial(fen: string): number {
  const board = fen.split(' ')[0] ?? '';
  let total = 0;
  for (const ch of board) {
    const lower = ch.toLowerCase() as PieceSymbol;
    if (lower === 'p' || lower === 'k') continue;
    if (lower in PIECE_VALUES) total += PIECE_VALUES[lower];
  }
  return total;
}

/** Targets a piece on `square` attacks that are worth at least as much as it (or the king). */
export function forkTargets(chess: Chess, square: Square): Square[] {
  const piece = chess.get(square);
  if (!piece) return [];
  const enemy = piece.color === 'w' ? 'b' : 'w';
  const targets: Square[] = [];
  for (const row of chess.board()) {
    for (const cell of row) {
      if (!cell || cell.color !== enemy) continue;
      const attackers = chess.attackers(cell.square, piece.color);
      if (!attackers.includes(square)) continue;
      const worth = cell.type === 'k' ? 100 : PIECE_VALUES[cell.type];
      if (worth >= PIECE_VALUES[piece.type] && cell.type !== 'p') targets.push(cell.square);
    }
  }
  return targets;
}
