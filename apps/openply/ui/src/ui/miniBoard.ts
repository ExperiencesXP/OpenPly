import { Chess } from 'chess.js';

/**
 * Static, inert mini boards (Insights thumbnails, the pinned comparison board).
 *
 * These used to be Chessground instances. Chessground places every piece with a pixel
 * `translate()` computed from a cached `getBoundingClientRect()` of the board, and shrinks its
 * container to a whole number of device pixels per square. A thumbnail is often measured at a
 * moment when that rect is not its final size (mounted while its view is hidden, inside a card
 * that is still animating or scaled, before a late stylesheet or a display-scale change), and
 * nothing re-measures it once the box settles, so the pieces drift off their squares. Re-centring
 * the shrunken container (the previous fix) cannot help with that.
 *
 * A mini board does not need dragging or animation, so it is drawn here as plain markup in the
 * same Chessground DOM shape (and so the same skin: board.css squares, pieces.css pieces,
 * coordinates). Every square and piece is 12.5% of the board and is moved by a multiple of its
 * own size (`translate(300%, 500%)`), so the pieces and the checkerboard are laid out from the
 * one box the browser sizes. They cannot disagree at any size, zoom or display scale, and need
 * no measuring, observers or redraws.
 */

export type BoardColor = 'white' | 'black';

export interface MiniBoardOptions {
  fen: string;
  orientation?: BoardColor;
  /** The move to highlight: a UCI string (`e2e4`, `e7e8q`) or a `[from, to]` pair. */
  lastMove?: string | readonly string[] | null;
  /** Highlight the king of the side to move when it is in check (default true). */
  check?: boolean;
  /** Draw rank and file labels on the edge squares, like the main board. */
  coordinates?: boolean;
}

export interface PlacedPiece {
  role: 'pawn' | 'knight' | 'bishop' | 'rook' | 'queen' | 'king';
  color: BoardColor;
  square: string;
  /** Column and row on screen, 0..7 from the top-left corner for this orientation. */
  col: number;
  row: number;
}

const ROLES: Record<string, PlacedPiece['role']> = { p: 'pawn', n: 'knight', b: 'bishop', r: 'rook', q: 'queen', k: 'king' };
const FILES = 'abcdefgh';

/** `e4` -> its on-screen column and row (0..7 from the top-left) for the orientation, or null. */
export function squareCell(square: string, orientation: BoardColor = 'white'): { col: number; row: number } | null {
  if (!/^[a-h][1-8]$/.test(square)) return null;
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  return orientation === 'white' ? { col: file, row: 7 - rank } : { col: 7 - file, row: rank };
}

/** The pieces of a FEN's placement field with their on-screen cells. Malformed ranks are skipped. */
export function placePieces(fen: string, orientation: BoardColor = 'white'): PlacedPiece[] {
  const placement = fen.trim().split(/\s+/)[0] ?? '';
  const ranks = placement.split('/');
  if (ranks.length !== 8) return [];
  const out: PlacedPiece[] = [];
  ranks.forEach((text, i) => {
    let file = 0;
    for (const ch of text) {
      if (/[1-8]/.test(ch)) {
        file += Number(ch);
        continue;
      }
      const role = ROLES[ch.toLowerCase()];
      if (!role || file > 7) return;
      const square = `${FILES[file]}${8 - i}`;
      const cell = squareCell(square, orientation);
      if (cell) out.push({ role, color: ch === ch.toUpperCase() ? 'white' : 'black', square, ...cell });
      file++;
    }
  });
  return out;
}

/** The two squares of a move to highlight, or none. */
export function moveSquares(lastMove: MiniBoardOptions['lastMove']): string[] {
  if (!lastMove) return [];
  const pair = typeof lastMove === 'string' ? [lastMove.slice(0, 2), lastMove.slice(2, 4)] : [...lastMove];
  return pair.filter((s) => /^[a-h][1-8]$/.test(s));
}

/** The square of the king in check in this position (side to move), or null. */
export function checkSquare(fen: string): string | null {
  try {
    const chess = new Chess(fen);
    if (!chess.inCheck()) return null;
    const turn = chess.turn();
    for (const row of chess.board()) {
      for (const p of row) if (p && p.type === 'k' && p.color === turn) return p.square;
    }
  } catch {
    // A thumbnail of an unreadable position just has no check highlight.
  }
  return null;
}

const at = (col: number, row: number): string => `transform:translate(${col * 100}%,${row * 100}%)`;

function coords(orientation: BoardColor): string {
  const black = orientation === 'black' ? ' black' : '';
  const ranks = [1, 2, 3, 4, 5, 6, 7, 8].map((r) => `<coord>${r}</coord>`).join('');
  const files = [...FILES].map((f) => `<coord>${f}</coord>`).join('');
  return `<coords class="ranks${black}">${ranks}</coords><coords class="files${black}">${files}</coords>`;
}

/** The board's inner markup (a `cg-container`), for a host that carries `miniBoardClass()`. */
export function miniBoardInner(opts: MiniBoardOptions): string {
  const orientation = opts.orientation ?? 'white';
  const squares: string[] = [];
  for (const sq of moveSquares(opts.lastMove)) {
    const cell = squareCell(sq, orientation);
    if (cell) squares.push(`<square class="last-move" style="${at(cell.col, cell.row)}"></square>`);
  }
  const check = opts.check === false ? null : checkSquare(opts.fen);
  if (check) {
    const cell = squareCell(check, orientation);
    if (cell) squares.push(`<square class="check" style="${at(cell.col, cell.row)}"></square>`);
  }
  const pieces = placePieces(opts.fen, orientation)
    .map((p) => `<piece class="${p.color} ${p.role}" style="${at(p.col, p.row)}"></piece>`)
    .join('');
  return `<cg-container><cg-board>${squares.join('')}${pieces}</cg-board>${opts.coordinates ? coords(orientation) : ''}</cg-container>`;
}

/** Classes a mini board host needs (the shared Chessground skin plus the static layout). */
export function miniBoardClass(orientation: BoardColor = 'white'): string {
  return `cg-wrap mini-board orientation-${orientation}`;
}

/** Draw a mini board into an existing host element (replacing its content). */
export function renderMiniBoard(host: HTMLElement, opts: MiniBoardOptions): void {
  const orientation = opts.orientation ?? 'white';
  host.classList.remove('orientation-white', 'orientation-black');
  host.classList.add(...miniBoardClass(orientation).split(' '));
  host.innerHTML = miniBoardInner(opts);
}
