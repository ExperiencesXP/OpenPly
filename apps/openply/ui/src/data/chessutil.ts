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

/** Play a UCI move directly on an existing `Chess` instance. Returns null when illegal. */
export function moveUci(chess: Chess, uci: string): Move | null {
  try {
    return chess.move({
      from: uci.slice(0, 2),
      to: uci.slice(2, 4),
      promotion: uci.length > 4 ? uci.slice(4, 5) : undefined,
    });
  } catch {
    return null;
  }
}

/** Play a UCI move on a copy of the position. Returns null when it is illegal. */
export function playUci(fen: string, uci: string): { chess: Chess; move: Move } | null {
  try {
    const chess = new Chess(fen);
    const move = moveUci(chess, uci);
    return move ? { chess, move } : null;
  } catch {
    return null;
  }
}

// chess.js computes SAN and before/after FENs for every verbose move. Keep just the
// squares for recent positions so stepping back or refreshing a board is cheap.
const MAX_POSITIONS = 256;
const legalSquares = new Map<string, [Square, Square][]>();
const legalCounts = new Map<string, number>();

/** Number of legal moves in `fen` (0 on invalid FEN), cached for recent positions. */
export function legalMoveCount(fen: string): number {
  const hit = legalCounts.get(fen);
  if (hit !== undefined) return hit;
  try {
    const count = new Chess(fen).moves().length;
    if (legalCounts.size >= MAX_POSITIONS) legalCounts.delete(legalCounts.keys().next().value!);
    legalCounts.set(fen, count);
    return count;
  } catch {
    return 0;
  }
}

/** Legal destination squares per origin square, in chessground's `Dests` shape. */
export function legalDests(chess: Chess): Map<Square, Square[]> {
  const fen = chess.fen({ forceEnpassantSquare: true });
  let squares = legalSquares.get(fen);
  if (!squares) {
    squares = chess.moves({ verbose: true }).map(m => [m.from, m.to]);
    if (legalSquares.size >= MAX_POSITIONS) legalSquares.delete(legalSquares.keys().next().value!);
    legalSquares.set(fen, squares);
  }
  // Chessground can edit its destination map, including the king's castling targets.
  const dests = new Map<Square, Square[]>();
  for (const [from, to] of squares) {
    const list = dests.get(from);
    if (list) list.push(to);
    else dests.set(from, [to]);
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

/** Confirm a new fork against each legal reply before offering it in the coach. */
export function forkTargets(chess: Chess, move: Move): Square[] {
  const { to, from, color, piece } = move;
  if (piece === 'k') return [];
  const enemy = chess.turn();
  const attacker = chess.get(to)!;
  const targets = chess.board().flat().filter(cell => cell !== null).filter(cell =>
    cell.color === enemy && cell.type !== 'p' && chess.attackers(cell.square, color).includes(to)
    && (cell.type === 'k' || PIECE_VALUES[cell.type] > PIECE_VALUES[attacker.type]
      || !chess.isAttacked(cell.square, enemy)),
  );
  if (targets.length < 2) return [];
  // The null move is only legal outside check. In check, verify the follow-up
  // on the actual evasion positions below.
  let legalTargets = targets;
  if (!chess.inCheck()) {
    const threat = new Chess(chess.fen());
    threat.setTurn(color);
    const captures = threat.moves({ square: to, verbose: true });
    legalTargets = targets.filter(target => captures.some(capture => capture.to === target.square));
  }
  const worth = (type: PieceSymbol) => type === 'k' ? 100 : PIECE_VALUES[type];
  legalTargets.sort((a, b) => worth(b.type) - worth(a.type));
  const named = legalTargets.slice(0, 2);
  if (named.length < 2) return [];
  const before = new Chess(move.before);
  if (!move.promotion && named.every(target => before.attackers(target.square, color).includes(from))) return [];
  const replies = chess.moves({ verbose: true });
  const survives = replies.length > 0 && replies.every(reply => {
    const next = new Chess(reply.after);
    if (next.get(to)?.color !== color) return false;
    return next.moves({ square: to, verbose: true }).some(capture => {
      if (!capture.captured || !named.some(t => t.square === capture.to && t.type === capture.captured)) return false;
      const afterCapture = new Chess(capture.after);
      const cost = afterCapture.isAttacked(capture.to, enemy) ? PIECE_VALUES[attacker.type] : 0;
      return PIECE_VALUES[capture.captured] - cost > (reply.captured ? PIECE_VALUES[reply.captured] : 0);
    });
  });
  return survives ? named.map(t => t.square) : [];
}

type Pin = { attacker: Square; front: Square; back: Square };

function relativePin(chess: Chess, attacker: Square, front: Square, back: Square): boolean {
  const open = new Chess(chess.fen());
  open.remove(front);
  const piece = open.get(attacker)!;
  if (open.turn() !== piece.color) {
    if (open.inCheck()) return false;
    open.setTurn(piece.color);
  }
  const capture = open.moves({ square: attacker, verbose: true }).find(m => m.to === back);
  if (!capture?.captured) return false;
  return PIECE_VALUES[capture.captured] > PIECE_VALUES[piece.type]
    || !new Chess(capture.after).isAttacked(back, chess.get(back)!.color);
}

function pins(chess: Chess, color: Move['color']): Pin[] {
  const found: Pin[] = [];
  for (const front of chess.board().flat()) {
    if (!front || front.color === color || front.type === 'k') continue;
    for (const attacker of chess.attackers(front.square, color)) {
      if (!['b', 'r', 'q'].includes(chess.get(attacker)!.type)) continue;
      const df = Math.sign(front.square.charCodeAt(0) - attacker.charCodeAt(0));
      const dr = Math.sign(Number(front.square[1]) - Number(attacker[1]));
      let file = front.square.charCodeAt(0) + df;
      let rank = Number(front.square[1]) + dr;
      while (file >= 97 && file <= 104 && rank >= 1 && rank <= 8) {
        const square = `${String.fromCharCode(file)}${rank}` as Square;
        const back = chess.get(square);
        if (back) {
          if (back.color === front.color && (back.type === 'k'
            || (front.type !== 'p' && PIECE_VALUES[back.type] > PIECE_VALUES[front.type]
              && relativePin(chess, attacker, front.square, square)))) {
            found.push({ attacker, front: front.square, back: square });
          }
          break;
        }
        file += df;
        rank += dr;
      }
    }
  }
  return found;
}

function isSoundPinner(chess: Chess, attacker: Square, mover: Move['color']): boolean {
  const piece = chess.get(attacker);
  if (!piece) return false;
  return !chess.moves({ verbose: true }).some(reply => {
    if (reply.to !== attacker || !reply.captured) return false;
    const afterReply = new Chess(reply.after);
    const cost = afterReply.isAttacked(attacker, mover) ? PIECE_VALUES[reply.piece] : 0;
    return PIECE_VALUES[piece.type] > cost;
  });
}

export function newPin(chess: Chess, move: Move): Pin | undefined {
  const after = pins(chess, move.color);
  if (!after.length) return undefined;
  const before = pins(new Chess(move.before), move.color);
  return after.find(
    pin => isSoundPinner(chess, pin.attacker, move.color)
      && !before.some(old => old.front === pin.front && old.back === pin.back),
  );
}
