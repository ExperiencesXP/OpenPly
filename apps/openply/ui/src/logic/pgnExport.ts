import { Chess } from 'chess.js';
import type {
  AnnotatedPgnExport,
  ExportNote,
  ExportPgnOptions,
  ExportVariation,
  ExportVariationNode,
} from '../data/appTypes';
import type { NamedBranch, ReviewBookmark, VariationNode } from '../data/reviewBookmarks';
import type { CoachNote, Color, Game, MoveClass, ReviewBundle, Score, Span } from '../data/types';
import { toWhitePov } from './evalmath';

const NAG_GLYPH: Partial<Record<MoveClass, string>> = {
  brilliant: '!!',
  great: '!',
  inaccuracy: '?!',
  mistake: '?',
  blunder: '??',
};

/** The single-game export's default "Key & errors" class preset, shared by the batch dialog. */
export const KEY_EXPORT_CLASSES: readonly MoveClass[] = [
  'brilliant',
  'great',
  'inaccuracy',
  'mistake',
  'miss',
  'blunder',
];

const CLASS_LABEL: Record<MoveClass, string> = {
  brilliant: 'Brilliant',
  great: 'Great',
  best: 'Best',
  excellent: 'Excellent',
  good: 'Good',
  book: 'Book',
  inaccuracy: 'Inaccuracy',
  mistake: 'Mistake',
  miss: 'Miss',
  blunder: 'Blunder',
  forced: 'Forced',
};

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

const LOCAL_ONLY_MARKER = '[OpenPlyLocalOnly "1"]';

/** The tag pairs a line starts with, and whether nothing follows them. The closing `]` is optional. */
function leadingTags(line: string): { tags: [name: string, value: string][]; onlyTags: boolean } {
  const pair = /[\s\u0085]*\[[\s\u0085]*(\w+)[\s\u0085]*"((?:[^"\\]|\\[^])*)"(?:[\s\u0085]*\])?/y;
  const tags: [string, string][] = [];
  let end = 0;
  for (let match = pair.exec(line); match; match = pair.exec(line)) {
    tags.push([match[1]!, match[2]!]);
    end = pair.lastIndex;
  }
  return { tags, onlyTags: tags.length > 0 && line.slice(end).trim() === '' };
}

/**
 * Whether the mark is among the headers, read as the importer reads them: several tags may share a
 * line, and lines may end in LF, CRLF or a lone CR. Keep in step with `pgn_is_local_only` in
 * openply-core.
 */
export function pgnIsLocalOnly(pgn: string): boolean {
  return pgn
    .split(/[\r\n]/)
    .some((line) =>
      leadingTags(line).tags.some(
        ([name, value]) => name.toLowerCase() === 'openplylocalonly' && value.trim() === '1',
      ),
    );
}

/** `pgn` with the header that keeps screenshot positions on this computer after a later import. */
export function markPgnLocalOnly(pgn: string): string {
  if (pgnIsLocalOnly(pgn)) return pgn;
  const end = pgn.indexOf('\n');
  // Moves may follow the tags on one line. A header after those would start another game.
  return pgn.startsWith('[') && end >= 0 && leadingTags(pgn.slice(0, end)).onlyTags
    ? `${pgn.slice(0, end)}\n${LOCAL_ONLY_MARKER}${pgn.slice(end)}`
    : `${LOCAL_ONLY_MARKER}\n\n${pgn.replace(/^\uFEFF+/, '')}`;
}

function sanitizeComment(raw: string): string {
  return raw
    .replaceAll('{', '(')
    .replaceAll('}', ')')
    .replace(/\s+/g, ' ')
    .trim();
}

function formatEval(score: Score): string {
  if (score.kind === 'mate') return `#${score.value}`;
  const val = score.value / 100;
  return `${val >= 0 ? '+' : ''}${val.toFixed(2)}`;
}

function formatClock(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  const frac = ms % 1000;
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  const base = `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return frac === 0 ? base : `${base}.${String(frac).padStart(3, '0')}`;
}

function spanText(spans: readonly Span[]): string {
  return spans
    .map((sp) => (sp.kind === 'move' ? sp.san : sp.kind === 'square' ? sp.text : sp.text))
    .join('');
}

function coachText(note: CoachNote): string {
  return [spanText(note.why), spanText(note.missed ?? []), spanText(note.better)]
    .map((s) => s.trim())
    .filter(Boolean)
    .join(' ');
}

export function escapeHeader(value: string): string {
  return value.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replace(/[\r\n]+/g, ' ');
}

function formatDate(ms: number | null): string {
  if (!ms || ms <= 0) return '????.??.??';
  const d = new Date(ms);
  const y = d.getUTCFullYear();
  const m = String(d.getUTCMonth() + 1).padStart(2, '0');
  const day = String(d.getUTCDate()).padStart(2, '0');
  return `${y}.${m}.${day}`;
}

function pushVariationStep(
  node: ExportVariationNode,
  color: Color,
  moveNumber: number,
  forceNumber: boolean,
  out: string[],
): void {
  let step = '';
  if (color === 'w') step += `${moveNumber}. `;
  else if (forceNumber) step += `${moveNumber}... `;
  step += node.san;
  if (node.note) {
    const clean = sanitizeComment(node.note);
    if (clean) step += ` { ${clean} }`;
  }
  out.push(step);
}

function renderVariationNodes(
  nodes: readonly ExportVariationNode[],
  color: Color,
  moveNumber: number,
  forceNumber: boolean,
  out: string[],
): void {
  if (nodes.length === 0) return;
  if (nodes.length > 1 && nodes.every((n) => !n.children || n.children.length === 0)) {
    let curColor = color;
    let curNum = moveNumber;
    let forced = forceNumber;
    for (const node of nodes) {
      pushVariationStep(node, curColor, curNum, forced, out);
      forced = Boolean(node.note?.trim());
      if (curColor === 'b') curNum += 1;
      curColor = curColor === 'w' ? 'b' : 'w';
    }
    return;
  }

  let cursor: ExportVariationNode | undefined = nodes[0];
  let curColor = color;
  let curNum = moveNumber;
  let forced = forceNumber;
  while (cursor) {
    pushVariationStep(cursor, curColor, curNum, forced, out);
    const hasNote = Boolean(cursor.note?.trim());
    const nextColor: Color = curColor === 'w' ? 'b' : 'w';
    const nextNum = curColor === 'b' ? curNum + 1 : curNum;
    const children: readonly ExportVariationNode[] = cursor.children ?? [];
    for (let i = 1; i < children.length; i++) {
      const nested = renderRav([children[i]!], null, nextColor, nextNum);
      if (nested) out.push(nested);
    }
    forced = hasNote || children.length > 1;
    curColor = nextColor;
    curNum = nextNum;
    cursor = children[0];
  }
}

function renderRav(
  nodes: readonly ExportVariationNode[],
  name: string | null | undefined,
  color: Color,
  moveNumber: number,
): string {
  const parts: string[] = [];
  if (name) {
    const clean = sanitizeComment(name);
    if (clean) parts.push(`{ ${clean} }`);
  }
  renderVariationNodes(nodes, color, moveNumber, true, parts);
  return parts.length ? `(${parts.join(' ')})` : '';
}

function wrapTokens(tokens: readonly string[]): string {
  let body = '';
  let lineLen = 0;
  for (const token of tokens) {
    if (lineLen > 0) {
      if (lineLen + 1 + token.length > 80) {
        body += '\n';
        lineLen = 0;
      } else {
        body += ' ';
        lineLen += 1;
      }
    }
    body += token;
    lineLen += token.length;
  }
  return body;
}

/**
 * Pure TypeScript annotated PGN renderer + `chess.js` reimport verifier (used in browser preview
 * and unit tests; desktop uses the Rust `export_annotated_pgn` command).
 */
export function renderAnnotatedPgn(bundle: ReviewBundle, options: ExportPgnOptions): AnnotatedPgnExport {
  const { game, analysis, coach } = bundle;
  const headers: string[] = [
    `[Event "${escapeHeader(game.opening?.name ? `OpenPly Review · ${game.opening.name}` : 'OpenPly Review')}"]`,
    `[Site "${escapeHeader(game.url ?? 'OpenPly')}"]`,
    `[Date "${formatDate(game.started_at)}"]`,
    '[Round "-"]',
    `[White "${escapeHeader(game.white.name)}"]`,
    `[Black "${escapeHeader(game.black.name)}"]`,
    `[Result "${game.result}"]`,
  ];
  if (game.white.rating != null) headers.push(`[WhiteElo "${game.white.rating}"]`);
  if (game.black.rating != null) headers.push(`[BlackElo "${game.black.rating}"]`);
  if (game.time_control.raw) headers.push(`[TimeControl "${escapeHeader(game.time_control.raw)}"]`);
  if (game.opening?.eco) headers.push(`[ECO "${escapeHeader(game.opening.eco)}"]`);
  if (game.opening?.name) headers.push(`[Opening "${escapeHeader(game.opening.name)}"]`);
  if (game.initial_fen && game.initial_fen !== START_FEN) {
    headers.push('[SetUp "1"]');
    headers.push(`[FEN "${escapeHeader(game.initial_fen)}"]`);
  }

  const selected = new Set(options.selected_classes.map((c) => c.trim().toLowerCase()).filter(Boolean));
  const classSelected = (cls: MoveClass) => selected.size === 0 || selected.has(cls);

  const notesByPly = new Map<number, typeof options.notes>();
  for (const n of options.notes) {
    const bucket = notesByPly.get(n.ply);
    if (bucket) bucket.push(n);
    else notesByPly.set(n.ply, [n]);
  }
  const variationsByPly = new Map<number, typeof options.variations>();
  const trailingVariations: typeof options.variations = [];
  for (const v of options.variations) {
    if (v.moves.length === 0) continue;
    if (v.ply >= game.moves.length) {
      trailingVariations.push(v);
    } else {
      const bucket = variationsByPly.get(v.ply);
      if (bucket) bucket.push(v);
      else variationsByPly.set(v.ply, [v]);
    }
  }

  const tokens: string[] = [];
  for (const n of notesByPly.get(0) ?? []) {
    const clean = sanitizeComment(n.text);
    if (clean) tokens.push(`{ ${clean} }`);
  }

  const initFen = game.initial_fen || START_FEN;
  const first: Color = initFen.split(' ')[1] === 'b' ? 'b' : 'w';
  const startMove = Math.max(1, Number.parseInt(initFen.split(' ')[5] ?? '1', 10) || 1);
  const firstOffset = first === 'w' ? 0 : 1;
  let needBlackNumber = false;

  for (let i = 0; i < game.moves.length; i++) {
    const mv = game.moves[i]!;
    const color: Color = i % 2 === 0 ? first : first === 'w' ? 'b' : 'w';
    const num = startMove + Math.floor((i + firstOffset) / 2);
    let token = color === 'w' ? `${num}. ` : (i === 0 || needBlackNumber ? `${num}... ` : '');
    token += mv.san;

    const plyAn = analysis.plies[i];
    const parts: string[] = [];
    if (options.include_grades && plyAn && classSelected(plyAn.class)) {
      const glyph = NAG_GLYPH[plyAn.class];
      if (glyph) token += glyph;
      else parts.push(CLASS_LABEL[plyAn.class]);
    }
    if (options.include_clocks && mv.clock_ms != null) {
      parts.push(`[%clk ${formatClock(mv.clock_ms)}]`);
    }
    if (options.include_evals && plyAn) {
      parts.push(`[%eval ${formatEval(toWhitePov(plyAn.score_after, plyAn.color))}]`);
    }
    if (options.include_coach_notes && coach[i]) {
      if (!options.include_grades || !plyAn || classSelected(plyAn.class)) {
        const txt = sanitizeComment(coachText(coach[i]!));
        if (txt) parts.push(txt);
      }
    }
    for (const n of notesByPly.get(i + 1) ?? []) {
      const clean = sanitizeComment(n.text);
      if (clean) parts.push(clean);
    }

    const hasComment = parts.length > 0;
    if (hasComment) token += ` { ${parts.join(' ')} }`;
    tokens.push(token);

    let hasVariation = false;
    for (const v of variationsByPly.get(i) ?? []) {
      const rav = renderRav(v.moves, v.name, color, num);
      if (rav) {
        tokens.push(rav);
        hasVariation = true;
      }
    }
    needBlackNumber = color === 'w' && (hasComment || hasVariation);
  }

  for (const v of trailingVariations) {
    const startColor: Color = game.moves.length % 2 === 0 ? first : first === 'w' ? 'b' : 'w';
    const nextNum = startMove + Math.floor((game.moves.length + firstOffset) / 2);
    const flat: string[] = [];
    renderVariationNodes(v.moves, startColor, nextNum, true, flat);
    if (flat.length > 0) {
      const prefix = v.name ? `Continuation (${sanitizeComment(v.name)}): ` : 'Continuation: ';
      tokens.push(`{ ${prefix}${sanitizeComment(flat.join(' '))} }`);
    }
  }

  const body = wrapTokens(tokens);
  const pgn = `${headers.join('\n')}\n\n${body ? `${body} ` : ''}${game.result}\n`;
  return verifyAnnotatedPgnReimport(pgn, game);
}

export function verifyAnnotatedPgnReimport(pgn: string, expected: Game): AnnotatedPgnExport {
  try {
    const chess = new Chess();
    chess.loadPgn(pgn);
    const history = chess.history({ verbose: true });
    if (history.length !== expected.moves.length) {
      return {
        pgn,
        verified: false,
        reimported_plies: history.length,
        warning: `Reimported ${history.length} of ${expected.moves.length} moves.`,
      };
    }
    for (let i = 0; i < history.length; i++) {
      const actualUci = `${history[i]!.from}${history[i]!.to}${history[i]!.promotion ?? ''}`;
      if (actualUci !== expected.moves[i]!.uci) {
        return {
          pgn,
          verified: false,
          reimported_plies: i,
          warning: `Move mismatch at ply ${i + 1}: expected ${expected.moves[i]!.uci}, got ${actualUci}.`,
        };
      }
    }
    return { pgn, verified: true, reimported_plies: history.length, warning: null };
  } catch (err) {
    return {
      pgn,
      verified: false,
      reimported_plies: 0,
      warning: err instanceof Error ? err.message : String(err),
    };
  }
}

function toExportNode(node: VariationNode, includeNotes: boolean): ExportVariationNode {
  return {
    uci: node.uci,
    san: node.san,
    note: includeNotes && node.note.trim() ? node.note.trim() : null,
    children: node.children.map((c) => toExportNode(c, includeNotes)),
  };
}

export function bookmarksToExportPayload(
  bookmarks: readonly ReviewBookmark[],
  gameId: string,
  selectedBranchIds: ReadonlySet<string> | null,
  includePositionNotes: boolean,
  includeBranchNotes: boolean,
): { variations: ExportVariation[]; notes: ExportNote[] } {
  const variations: ExportVariation[] = [];
  const notes: ExportNote[] = [];

  for (const bm of bookmarks) {
    if (bm.gameId !== gameId) continue;
    if (includePositionNotes && bm.note.trim()) {
      notes.push({ ply: bm.ply, text: bm.note.trim() });
    }
    for (const branch of bm.branches ?? []) {
      if (selectedBranchIds && !selectedBranchIds.has(branch.id)) continue;
      if (branch.moves.length === 0) continue;
      variations.push({
        ply: bm.ply,
        name: branch.name,
        moves: branch.moves.map((n) => toExportNode(n, includeBranchNotes)),
      });
    }
  }

  return { variations, notes };
}

export function branchFromBundleBestLine(
  bundle: ReviewBundle,
  ply: number,
): ExportVariation | null {
  const pos = bundle.positions[ply - 1];
  const an = bundle.analysis.plies[ply - 1];
  const best = pos?.lines[0];
  if (!pos || !an || !best || best.uci === an.uci || best.pv.length === 0) return null;
  let root: ExportVariationNode | null = null;
  for (let i = Math.min(best.pv.length, 6) - 1; i >= 0; i--) {
    root = {
      uci: best.pv[i]!,
      san: best.pv_san[i] ?? best.pv[i]!,
      note: null,
      children: root ? [root] : [],
    };
  }
  return root ? { ply: ply - 1, name: 'Engine best', moves: [root] } : null;
}

export type { NamedBranch };
