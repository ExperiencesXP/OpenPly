import { Chess } from 'chess.js';

/**
 * The visual board editor's pure model: a position as pieces plus turn, castling, en-passant and
 * move counters, with manual FEN parsing (chess.js normalises the en-passant field, so it cannot be
 * trusted to round-trip what the user set) and a validator that explains every problem it finds.
 */

export type EditorColor = 'w' | 'b';
export type EditorRole = 'p' | 'n' | 'b' | 'r' | 'q' | 'k';

export interface EditorPiece {
  color: EditorColor;
  role: EditorRole;
}

export interface EditorState {
  /** Board contents keyed a1..h8; absent keys are empty squares. */
  pieces: Map<string, EditorPiece>;
  turn: EditorColor;
  castling: { K: boolean; Q: boolean; k: boolean; q: boolean };
  /** En-passant target square like "e6", or null. */
  ep: string | null;
  halfmove: number;
  fullmove: number;
}

export const FILES = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
const ROLES = 'pnbrqk';
const ROLE_OF: Record<string, EditorRole> = { p: 'p', n: 'n', b: 'b', r: 'r', q: 'q', k: 'k' };
/** Which rook square each castling right needs, with the king square. */
const CASTLING_NEEDS: Record<'K' | 'Q' | 'k' | 'q', { king: string; rook: string; label: string }> = {
  K: { king: 'e1', rook: 'h1', label: "White's kingside castling right needs the king on e1 and a rook on h1." },
  Q: { king: 'e1', rook: 'a1', label: "White's queenside castling right needs the king on e1 and a rook on a1." },
  k: { king: 'e8', rook: 'h8', label: "Black's kingside castling right needs the king on e8 and a rook on h8." },
  q: { king: 'e8', rook: 'a8', label: "Black's queenside castling right needs the king on e8 and a rook on a8." },
};

function square(file: number, rank: number): string {
  return `${FILES[file]}${rank}`;
}

function fileRank(key: string): [number, number] | null {
  if (key.length !== 2) return null;
  const file = FILES.indexOf(key[0]);
  const rank = Number(key[1]);
  if (file < 0 || !Number.isInteger(rank) || rank < 1 || rank > 8) return null;
  return [file, rank];
}

function pieceAt(state: EditorState, key: string): EditorPiece | undefined {
  return state.pieces.get(key);
}

/** Is `key` attacked by any piece of `by`? Pawns, knights, sliders and kings. */
function attackedBy(state: EditorState, key: string, by: EditorColor): boolean {
  const target = fileRank(key);
  if (!target) return false;
  const [tf, tr] = target;
  const own = (f: number, r: number) => pieceAt(state, square(f, r));

  // Pawns attack diagonally towards the enemy rank.
  const pawnFrom = by === 'w' ? tr - 1 : tr + 1;
  for (const df of [-1, 1]) {
    const p = own(tf + df, pawnFrom);
    if (p && p.color === by && p.role === 'p') return true;
  }
  // Knights.
  for (const [df, dr] of [[1, 2], [2, 1], [2, -1], [1, -2], [-1, -2], [-2, -1], [-2, 1], [-1, 2]]) {
    const p = own(tf + df, tr + dr);
    if (p && p.color === by && p.role === 'n') return true;
  }
  // Kings.
  for (let df = -1; df <= 1; df++) {
    for (let dr = -1; dr <= 1; dr++) {
      if (df === 0 && dr === 0) continue;
      const p = own(tf + df, tr + dr);
      if (p && p.color === by && p.role === 'k') return true;
    }
  }
  // Sliding pieces.
  const rays: [number, number, string][] = [
    [1, 0, 'rq'], [-1, 0, 'rq'], [0, 1, 'rq'], [0, -1, 'rq'],
    [1, 1, 'bq'], [-1, 1, 'bq'], [1, -1, 'bq'], [-1, -1, 'bq'],
  ];
  for (const [df, dr, roles] of rays) {
    for (let f = tf + df, r = tr + dr; f >= 0 && f < 8 && r >= 1 && r <= 8; f += df, r += dr) {
      const p = own(f, r);
      if (!p) continue;
      if (p.color === by && roles.includes(p.role)) return true;
      break;
    }
  }
  return false;
}

/** The king square of `color`, or null when it is missing or duplicated. */
function kingSquare(state: EditorState, color: EditorColor): string | null {
  let found: string | null = null;
  for (const [key, piece] of state.pieces) {
    if (piece.color !== color || piece.role !== 'k') continue;
    if (found) return null;
    found = key;
  }
  return found;
}

function countPieces(state: EditorState, color: EditorColor): { total: number; pawns: number; n: number; b: number; r: number; q: number } {
  const out = { total: 0, pawns: 0, n: 0, b: 0, r: 0, q: 0 };
  for (const piece of state.pieces.values()) {
    if (piece.color !== color) continue;
    out.total++;
    if (piece.role === 'p') out.pawns++;
    else if (piece.role === 'n') out.n++;
    else if (piece.role === 'b') out.b++;
    else if (piece.role === 'r') out.r++;
    else if (piece.role === 'q') out.q++;
  }
  return out;
}

/**
 * Parse a placement field (Chessground's `getFen()` output) into pieces. Tolerates the `~` suffix
 * Chessground puts on promoted pieces. Null when the field is not a well-formed rank list.
 */
export function parsePlacement(placement: string): Map<string, EditorPiece> | null {
  const ranks = placement.split('/');
  if (ranks.length !== 8) return null;
  const pieces = new Map<string, EditorPiece>();
  for (let i = 0; i < 8; i++) {
    const rank = 8 - i;
    let file = 0;
    for (const ch of ranks[i]) {
      if (ch === '~') continue; // promoted-piece marker, not a square
      if (ch >= '1' && ch <= '8') {
        file += Number(ch);
        continue;
      }
      const lower = ch.toLowerCase();
      if (!ROLES.includes(lower)) return null;
      if (file > 7) return null;
      pieces.set(square(file, rank), { color: ch === lower ? 'b' : 'w', role: ROLE_OF[lower] });
      file++;
    }
    if (file !== 8) return null;
  }
  return pieces;
}

/**
 * Parse a full FEN (or a 4-field EPD: the counters default to "0 1") into editor state. The
 * castling and en-passant fields are preserved exactly as written. Null on malformed input.
 */
export function parseEditorFen(fen: string): EditorState | null {
  const fields = fen.trim().split(/\s+/).filter(Boolean);
  if (fields.length < 4 || fields.length > 6) return null;
  const [placement, turn, castling, ep] = fields;
  const pieces = parsePlacement(placement);
  if (!pieces) return null;
  if (turn !== 'w' && turn !== 'b') return null;
  const rights = { K: false, Q: false, k: false, q: false };
  if (castling !== '-') {
    if (!/^[KQkq]+$/.test(castling)) return null;
    for (const ch of castling) {
      if (rights[ch as 'K' | 'Q' | 'k' | 'q']) return null; // duplicate right
      rights[ch as 'K' | 'Q' | 'k' | 'q'] = true;
    }
  }
  if (ep !== '-' && !/^[a-h][36]$/.test(ep)) return null;
  const halfmove = fields.length > 4 ? parseCounter(fields[4]) : 0;
  const fullmove = fields.length > 5 ? parseCounter(fields[5]) : 1;
  if (halfmove === null || fullmove === null) return null;
  return {
    pieces,
    turn,
    castling: rights,
    ep: ep === '-' ? null : ep,
    halfmove,
    fullmove,
  };
}

/** A move counter: a whole number (negatives parse too so the validator can explain them). */
function parseCounter(text: string): number | null {
  if (!/^-?\d+$/.test(text)) return null;
  return Number(text);
}

/** The full 6-field FEN for the state, castling in canonical KQkq order. */
export function editorToFen(state: EditorState): string {
  const rows: string[] = [];
  for (let rank = 8; rank >= 1; rank--) {
    let row = '';
    let empty = 0;
    for (let file = 0; file < 8; file++) {
      const piece = state.pieces.get(square(file, rank));
      if (!piece) {
        empty++;
        continue;
      }
      if (empty) {
        row += String(empty);
        empty = 0;
      }
      const letter = piece.role;
      row += piece.color === 'w' ? letter.toUpperCase() : letter;
    }
    if (empty) row += String(empty);
    rows.push(row);
  }
  const castling = (['K', 'Q', 'k', 'q'] as const).filter((c) => state.castling[c]).join('') || '-';
  return [rows.join('/'), state.turn, castling, state.ep ?? '-', String(state.halfmove), String(state.fullmove)].join(' ');
}

/**
 * Every reason the position is not a legal standard-chess position. Empty when it is legal.
 * The messages are for humans: the editor shows all of them at once.
 */
export function validateEditor(state: EditorState): string[] {
  if (state.pieces.size === 0) return ['The board is empty.'];
  const errors: string[] = [];
  const names: Record<EditorColor, string> = { w: 'White', b: 'Black' };

  for (const color of ['w', 'b'] as EditorColor[]) {
    const kings = [...state.pieces.values()].filter((p) => p.color === color && p.role === 'k').length;
    if (kings === 0) errors.push(`${names[color]} is missing a king.`);
    if (kings > 1) errors.push(`${names[color]} has more than one king.`);
  }

  for (const color of ['w', 'b'] as EditorColor[]) {
    const count = countPieces(state, color);
    const backPawns = countPawnsOnBackRank(state, color);
    if (backPawns) errors.push(`${names[color]} has a pawn on the first or eighth rank.`);
    if (count.pawns > 8) errors.push(`${names[color]} has more than 8 pawns.`);
    if (count.total > 16) errors.push(`${names[color]} has more than 16 pieces.`);
    // Material feasibility: every piece beyond the starting seven needs a promoted pawn.
    const promotions = Math.max(0, count.q - 1) + Math.max(0, count.r - 2) + Math.max(0, count.b - 2) + Math.max(0, count.n - 2);
    if (promotions > 8 - count.pawns) {
      errors.push(`${names[color]} has more non-pawn pieces than its pawns allow (too many promotions).`);
    }
  }

  const whiteKing = kingSquare(state, 'w');
  const blackKing = kingSquare(state, 'b');
  if (whiteKing && blackKing) {
    const [wf, wr] = fileRank(whiteKing) as [number, number];
    const [bf, br] = fileRank(blackKing) as [number, number];
    if (Math.abs(wf - bf) <= 1 && Math.abs(wr - br) <= 1) {
      errors.push('The kings stand next to each other.');
    }
  }

  // The side that just moved may not have left its own king in check.
  const mover: EditorColor = state.turn === 'w' ? 'b' : 'w';
  const moverKing = kingSquare(state, mover);
  if (moverKing && attackedBy(state, moverKing, state.turn)) {
    errors.push('The side that just moved cannot leave its own king in check.');
  }

  for (const right of ['K', 'Q', 'k', 'q'] as const) {
    if (!state.castling[right]) continue;
    const needs = CASTLING_NEEDS[right];
    const king = pieceAt(state, needs.king);
    const rook = pieceAt(state, needs.rook);
    const okKing = king && king.role === 'k' && king.color === (right === right.toUpperCase() ? 'w' : 'b');
    const okRook = rook && rook.role === 'r' && rook.color === (right === right.toUpperCase() ? 'w' : 'b');
    if (!okKing || !okRook) errors.push(needs.label);
  }

  errors.push(...epProblems(state));
  errors.push(...counterProblems(state));

  // Final syntax gate: let chess.js judge the assembled FEN too.
  if (errors.length === 0) {
    try {
      new Chess(editorToFen(state));
    } catch (e) {
      errors.push(e instanceof Error ? e.message : String(e));
    }
  }
  return errors;
}

/** Pawns of `color` on rank 1 or 8. */
function countPawnsOnBackRank(state: EditorState, color: EditorColor): number {
  let n = 0;
  for (const [key, piece] of state.pieces) {
    if (piece.color !== color || piece.role !== 'p') continue;
    const at = fileRank(key);
    if (at && (at[1] === 1 || at[1] === 8)) n++;
  }
  return n;
}

/** Every problem with the en-passant field, or [] when it is fine. */
function epProblems(state: EditorState): string[] {
  const ep = state.ep;
  if (!ep) return [];
  const errors: string[] = [];
  const at = fileRank(ep);
  if (!at) return [`The en-passant square ${ep} is not a valid square.`];
  const [file, rank] = at;
  const mover: EditorColor = state.turn;
  const pusher: EditorColor = mover === 'w' ? 'b' : 'w';
  const names = mover === 'w' ? 'White' : 'Black';
  const pusherName = pusher === 'w' ? 'White' : 'Black';
  const expectedRank = mover === 'w' ? 6 : 3;
  const pushedRank = mover === 'w' ? 5 : 4;
  const originRank = mover === 'w' ? 7 : 2;

  if (rank !== expectedRank) {
    const where = mover === 'w' ? 'sixth' : 'third';
    errors.push(`The en-passant square must be on the ${where} rank when ${names} is to move.`);
  }
  if (pieceAt(state, ep)) {
    errors.push(`The en-passant square ${ep} is occupied.`);
    return errors;
  }
  const pushed = pieceAt(state, square(file, pushedRank));
  if (!pushed || pushed.color !== pusher || pushed.role !== 'p') {
    errors.push(`The en-passant square ${ep} needs a ${pusherName.toLowerCase()} pawn on ${square(file, pushedRank)}.`);
    return errors;
  }
  if (pieceAt(state, square(file, originRank))) {
    errors.push(`The en-passant square ${ep} needs ${square(file, originRank)} to be empty (the pawn just came from there).`);
  }
  const captureSquares = [square(file - 1, pushedRank), square(file + 1, pushedRank)].filter((s) => fileRank(s));
  const canCapture = captureSquares.some((s) => {
    const p = pieceAt(state, s);
    return p && p.color === mover && p.role === 'p';
  });
  if (!canCapture) {
    const or = captureSquares.join(' or ');
    errors.push(`No ${names.toLowerCase()} pawn on ${or} can capture on ${ep}.`);
  }
  return errors;
}

function counterProblems(state: EditorState): string[] {
  const errors: string[] = [];
  if (!Number.isInteger(state.halfmove) || state.halfmove < 0) {
    errors.push('The halfmove clock must be a non-negative whole number.');
  }
  if (!Number.isInteger(state.fullmove) || state.fullmove < 1) {
    errors.push('The fullmove number must be a whole number of at least 1.');
  }
  return errors;
}

export function isLegalEditor(state: EditorState): boolean {
  return validateEditor(state).length === 0;
}

/** The state with castling rights cleared when their king or rook is not on its square. */
export function pruneCastling(state: EditorState): EditorState {
  const castling = { ...state.castling };
  for (const right of ['K', 'Q', 'k', 'q'] as const) {
    if (!castling[right]) continue;
    const needs = CASTLING_NEEDS[right];
    const color: EditorColor = right === right.toUpperCase() ? 'w' : 'b';
    const king = pieceAt(state, needs.king);
    const rook = pieceAt(state, needs.rook);
    const okKing = king && king.role === 'k' && king.color === color;
    const okRook = rook && rook.role === 'r' && rook.color === color;
    if (!okKing || !okRook) castling[right] = false;
  }
  return { ...state, castling };
}

/**
 * The en-passant target squares that make sense for the side to move: rank 6 when White is to
 * move (Black just double-pushed), rank 3 when Black is to move.
 */
export function epFilesForTurn(state: EditorState): string[] {
  const rank = state.turn === 'w' ? 6 : 3;
  return FILES.map((f) => `${f}${rank}`);
}
