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
  comment: string;
  parent: AnalysisNode | null;
  /** children[0] is the main continuation; the rest are side lines. */
  children: AnalysisNode[];
}

let seq = 0;
const nextId = () => `n${(++seq).toString(36)}`;

function makeRoot(fen: string): AnalysisNode {
  return { id: nextId(), ply: 0, uci: '', san: '', fen, comment: '', parent: null, children: [] };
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
  private readonly byId = new Map<string, AnalysisNode>();
  private structureRev = 0;

  constructor(fen: string = START_FEN) {
    this.root = makeRoot(normaliseFen(fen) ?? START_FEN);
    this.current = this.root;
    this.byId.set(this.root.id, this.root);
    const parts = this.root.fen.split(' ');
    this.rootBlack = parts[1] === 'b';
    this.rootMove = Math.max(1, Number(parts[5]) || 1);
  }

  /** Monotonic revision incremented whenever nodes are added, reordered, or removed. */
  get revision(): number {
    return this.structureRev;
  }

  /** Append a pre-validated move from the current position (or step into an existing identical child). */
  appendMove(uci: string, san: string, fenAfter: string): AnalysisNode {
    const existing = this.current.children.find((c) => c.uci === uci);
    if (existing) {
      this.current = existing;
      return existing;
    }
    const node: AnalysisNode = {
      id: nextId(),
      ply: this.current.ply + 1,
      uci,
      san,
      fen: fenAfter,
      comment: '',
      parent: this.current,
      children: [],
    };
    this.current.children.push(node);
    this.byId.set(node.id, node);
    this.structureRev++;
    this.current = node;
    return node;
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
    return this.appendMove(
      `${played.move.from}${played.move.to}${played.move.promotion ?? ''}`,
      played.move.san,
      played.chess.fen(),
    );
  }

  /** Play a SAN move (PGN import, explorer rows). */
  playSan(san: string): AnalysisNode | null {
    try {
      const chess = new Chess(this.current.fen);
      const move = chess.move(san);
      return this.appendMove(`${move.from}${move.to}${move.promotion ?? ''}`, move.san, chess.fen());
    } catch {
      return null;
    }
  }

  find(id: string): AnalysisNode | null {
    return this.byId.get(id) ?? null;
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
    let changed = false;
    for (let n = this.find(id); n?.parent; n = n.parent) {
      const siblings = n.parent.children;
      const i = siblings.indexOf(n);
      if (i > 0) {
        siblings.splice(i, 1);
        siblings.unshift(n);
        changed = true;
      }
    }
    if (changed) this.structureRev++;
  }

  /** Delete the node and everything after it; the current position moves to its parent if needed. */
  remove(id: string): void {
    const node = this.find(id);
    if (!node?.parent) return;
    const inside = this.path().includes(node);
    node.parent.children = node.parent.children.filter((c) => c !== node);
    const drop = (n: AnalysisNode): void => {
      this.byId.delete(n.id);
      for (const c of n.children) drop(c);
    };
    drop(node);
    this.structureRev++;
    if (inside) this.current = node.parent;
  }

  /** Move number label for a node's move: "12." for White, "12…" for Black. */
  moveNumber(node: AnalysisNode): { number: number; white: boolean } {
    const offset = (this.rootBlack ? 1 : 0) + node.ply - 1;
    return { number: this.rootMove + Math.floor(offset / 2), white: offset % 2 === 0 };
  }

  private setupTags(): string {
    return this.root.fen === START_FEN ? '' : `[SetUp "1"]\n[FEN "${this.root.fen}"]\n`;
  }

  /** The whole tree as PGN with side lines in parentheses. */
  toPgn(title?: string): string {
    const out: string[] = [];
    const comment = (node: AnalysisNode) => {
      const text = node.comment.trim().replaceAll('{', '〔').replaceAll('}', '〕');
      if (text) out.push(`{${text}}`);
    };
    const emit = (parent: AnalysisNode, forceNumber: boolean) => {
      const [main, ...sides] = parent.children;
      if (!main) return;
      const m = this.moveNumber(main);
      out.push(m.white ? `${m.number}. ${main.san}` : forceNumber ? `${m.number}... ${main.san}` : main.san);
      comment(main);
      for (const side of sides) {
        const s = this.moveNumber(side);
        out.push(`(${s.white ? `${s.number}.` : `${s.number}...`} ${side.san}`);
        comment(side);
        emit(side, false);
        out[out.length - 1] += ')';
      }
      emit(main, sides.length > 0);
    };
    comment(this.root);
    emit(this.root, true);
    const setup = this.setupTags();
    if (title === undefined) return `${setup ? `${setup}\n` : ''}${out.join(' ')}`.trim();
    const event = title.replace(/[\r\n]/g, ' ').replace(/[\\"]/g, '\\$&');
    return `[Event "${event}"]\n${setup}[Result "*"]\n\n${[...out, '*'].join(' ')}\n`;
  }

  /** The selected line, with no side lines or comments, as an unfinished repertoire game. */
  linePgn(): string {
    const moves = this.line().slice(1).map((node, i) => {
      const { white, number } = this.moveNumber(node);
      return white ? `${number}. ${node.san}` : i === 0 ? `${number}... ${node.san}` : node.san;
    });
    return `[Event "OpenPly Study"]\n${this.setupTags()}[Result "*"]\n\n${[...moves, '*'].join(' ')}`;
  }
}

const PGN_HEADER = /^\[(\w+)\s+"((?:[^"\\]|\\.)*)"\s*\]\s*/;
const PGN_TOKEN = /\s+|\{[^}]*\}|;[^\r\n]*|^%[^\r\n]*|\d+\.(?:\.\.)?|\.{3}|\$\d+|[!?]+|[()]|[^\s{}();$]+/gym;
const PGN_RESULT = /^(?:1-0|0-1|1\/2-1\/2|\*)$/;

/** The tags a PGN text begins with, by upper-case name, and the text after them. */
export function pgnTags(text: string): { tags: Map<string, string>; rest: string } {
  const tags = new Map<string, string>();
  let rest = text.trim();
  for (let match = rest.match(PGN_HEADER); match; match = rest.match(PGN_HEADER)) {
    tags.set(match[1]!.toUpperCase(), match[2]!.replace(/\\(.)/g, '$1'));
    rest = rest.slice(match[0].length);
  }
  return { tags, rest };
}

/** A FEN or a single PGN game, including recursive variations and comments. */
export function treeFromText(text: string): AnalysisTree | null {
  if (!text.trim()) return null;
  const fen = normaliseFen(text);
  if (fen) return new AnalysisTree(fen);
  const { tags, rest } = pgnTags(text);
  const setup = tags.get('FEN');
  const root = setup === undefined ? START_FEN : normaliseFen(setup);
  if (!root) return null;

  const tree = new AnalysisTree(root);
  const chess = new Chess(root);
  const contexts: { resume: AnalysisNode; position: AnalysisNode; comment: string }[] = [];
  let end = 0;
  let finished = false;
  const playNext = (san: string): AnalysisNode | null => {
    try {
      const move = chess.move(san);
      return tree.appendMove(`${move.from}${move.to}${move.promotion ?? ''}`, move.san, chess.fen());
    } catch {
      return null;
    }
  };
  for (const match of rest.matchAll(PGN_TOKEN)) {
    const token = match[0];
    end = match.index + token.length;
    if (/^\s|^%/.test(token)) continue;
    const context = contexts.at(-1);
    if (token.startsWith('{') || token.startsWith(';')) {
      const comment = token.slice(1, token.startsWith('{') ? -1 : undefined).trim();
      const target = context?.position === tree.current ? context : tree.current;
      if (comment) target.comment = [target.comment, comment].filter(Boolean).join('\n');
    } else if (finished) {
      return null;
    } else if (token === '(') {
      if (!tree.current.parent || context?.position === tree.current) return null;
      contexts.push({ resume: tree.current, position: tree.current.parent, comment: '' });
      tree.current = tree.current.parent;
      chess.load(tree.current.fen);
    } else if (token === ')') {
      if (!context || context.position === tree.current) return null;
      contexts.pop();
      tree.current = context.resume;
      chess.load(tree.current.fen);
    } else if (PGN_RESULT.test(token)) {
      if (context) return null;
      finished = true;
    } else if (!/^(?:\d+\.|\.{3}|\$|[!?]|e\.p\.)/.test(token)) {
      if (context?.position === tree.current) {
        const node = playNext(token);
        if (!node) return null;
        if (context.comment) node.comment = [context.comment, node.comment].filter(Boolean).join('\n');
      } else if (!playNext(token)) {
        return null;
      }
    }
  }
  if (end !== rest.length || contexts.length) return null;
  return tree.root.children.length || tree.root.comment || root !== START_FEN || finished ? tree : null;
}
