import { Chess } from 'chess.js';
import { playUci } from '../data/chessutil';

export const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

/** One position in the analysis board's move tree. The root has no move. */
export interface AnalysisNode {
  id: string;
  /** Plies from the tree's root position (the root is 0). */
  ply: number;
  uci: string;
  san: string;
  /** Position after the move (the root: the starting position). */
  fen: string;
  parent: AnalysisNode | null;
  /** children[0] is the main continuation; the rest are side lines. */
  children: AnalysisNode[];
}

let seq = 0;
const nextId = () => `n${(++seq).toString(36)}`;

function makeRoot(fen: string): AnalysisNode {
  return { id: nextId(), ply: 0, uci: '', san: '', fen, parent: null, children: [] };
}

/** Normalise and validate a FEN; null when chess.js rejects it. */
export function normaliseFen(fen: string): string | null {
  const text = fen.trim().replace(/\s+/g, ' ');
  if (!text) return null;
  // Accept a bare four-field EPD too.
  const full = text.split(' ').length === 4 ? `${text} 0 1` : text;
  try {
    return new Chess(full).fen();
  } catch {
    return null;
  }
}

/**
 * The analysis board's move tree: free play from any position, with side lines. Playing a move
 * that already exists from the current position walks into it instead of duplicating it.
 */
export class AnalysisTree {
  root: AnalysisNode;
  current: AnalysisNode;
  /** The full move number and side to move of the root, for numbering. */
  private rootMove: number;
  private rootBlack: boolean;

  constructor(fen: string = START_FEN) {
    this.root = makeRoot(normaliseFen(fen) ?? START_FEN);
    this.current = this.root;
    const parts = this.root.fen.split(' ');
    this.rootBlack = parts[1] === 'b';
    this.rootMove = Math.max(1, Number(parts[5]) || 1);
  }

  /** Play `uci` from the current position. Returns the new (or existing) node, or null if illegal. */
  play(uci: string): AnalysisNode | null {
    const existing = this.current.children.find((c) => c.uci === uci);
    if (existing) {
      this.current = existing;
      return existing;
    }
    const played = playUci(this.current.fen, uci);
    if (!played) return null;
    const node: AnalysisNode = {
      id: nextId(),
      ply: this.current.ply + 1,
      uci: `${played.move.from}${played.move.to}${played.move.promotion ?? ''}`,
      san: played.move.san,
      fen: played.chess.fen(),
      parent: this.current,
      children: [],
    };
    this.current.children.push(node);
    this.current = node;
    return node;
  }

  /** Play a SAN move (PGN import, explorer rows). */
  playSan(san: string): AnalysisNode | null {
    try {
      const chess = new Chess(this.current.fen);
      const move = chess.move(san);
      return this.play(`${move.from}${move.to}${move.promotion ?? ''}`);
    } catch {
      return null;
    }
  }

  find(id: string): AnalysisNode | null {
    const walk = (n: AnalysisNode): AnalysisNode | null => {
      if (n.id === id) return n;
      for (const c of n.children) {
        const hit = walk(c);
        if (hit) return hit;
      }
      return null;
    };
    return walk(this.root);
  }

  goTo(id: string): boolean {
    const node = this.find(id);
    if (!node) return false;
    this.current = node;
    return true;
  }

  back(): boolean {
    if (!this.current.parent) return false;
    this.current = this.current.parent;
    return true;
  }

  forward(): boolean {
    const next = this.current.children[0];
    if (!next) return false;
    this.current = next;
    return true;
  }

  first(): void {
    this.current = this.root;
  }

  last(): void {
    while (this.forward()) { /* to the end of the current line */ }
  }

  /** Root..node, root included. */
  path(node: AnalysisNode = this.current): AnalysisNode[] {
    const out: AnalysisNode[] = [];
    for (let n: AnalysisNode | null = node; n; n = n.parent) out.push(n);
    return out.reverse();
  }

  /** The line through the current node: its path, then the main continuation after it. */
  line(): AnalysisNode[] {
    const out = this.path();
    for (let n = this.current.children[0]; n; n = n.children[0]) out.push(n);
    return out;
  }

  /** Make the side line containing `id` the main line at every fork above it. */
  promote(id: string): void {
    for (let n = this.find(id); n?.parent; n = n.parent) {
      const siblings = n.parent.children;
      const i = siblings.indexOf(n);
      if (i > 0) {
        siblings.splice(i, 1);
        siblings.unshift(n);
      }
    }
  }

  /** Delete the node and everything after it; the current position moves to its parent if needed. */
  remove(id: string): void {
    const node = this.find(id);
    if (!node?.parent) return;
    const inside = this.path().includes(node);
    node.parent.children = node.parent.children.filter((c) => c !== node);
    if (inside) this.current = node.parent;
  }

  /** Move number label for a node's move: "12." for White, "12…" for Black. */
  moveNumber(node: AnalysisNode): { number: number; white: boolean } {
    const offset = (this.rootBlack ? 1 : 0) + node.ply - 1;
    return { number: this.rootMove + Math.floor(offset / 2), white: offset % 2 === 0 };
  }

  /** The whole tree as PGN movetext with side lines in parentheses. */
  toPgn(): string {
    const head = this.root.fen === START_FEN ? '' : `[SetUp "1"]\n[FEN "${this.root.fen}"]\n\n`;
    const out: string[] = [];
    const emit = (parent: AnalysisNode, forceNumber: boolean) => {
      const [main, ...sides] = parent.children;
      if (!main) return;
      const m = this.moveNumber(main);
      out.push(m.white ? `${m.number}. ${main.san}` : forceNumber ? `${m.number}... ${main.san}` : main.san);
      for (const side of sides) {
        const s = this.moveNumber(side);
        out.push(`(${s.white ? `${s.number}.` : `${s.number}...`} ${side.san}`);
        emit(side, false);
        out[out.length - 1] += ')';
      }
      emit(main, sides.length > 0);
    };
    emit(this.root, true);
    return `${head}${out.join(' ')}`.trim();
  }
}

/**
 * A tree from user input: a FEN, or a PGN (its main line, with its own starting FEN when it has
 * one). Null when the text is neither.
 */
export function treeFromText(text: string): AnalysisTree | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const fen = normaliseFen(trimmed);
  if (fen) return new AnalysisTree(fen);
  try {
    const chess = new Chess();
    chess.loadPgn(trimmed);
    const history = chess.history({ verbose: true });
    const startFen = chess.getHeaders()['FEN'] ?? START_FEN;
    const tree = new AnalysisTree(startFen);
    for (const move of history) {
      if (!tree.play(`${move.from}${move.to}${move.promotion ?? ''}`)) break;
    }
    return history.length > 0 || startFen !== START_FEN ? tree : null;
  } catch {
    return null;
  }
}
