import { Chess } from 'chess.js';
import type { GameResult, OwnerSide } from '../data/types';
import { START_FEN, type AnalysisTree } from './analysisTree';
import { escapeHeader, markPgnLocalOnly } from './pgnExport';

export interface SaveGameDetails {
  white: string;
  black: string;
  result: GameResult;
  /** Date from `<input type="date">` (`YYYY-MM-DD`), or empty for unknown (`????.??.??`). */
  date: string;
  whiteElo?: number | null;
  blackElo?: number | null;
  event?: string;
  timeControl?: string;
}

/** Local calendar date formatted for `<input type="date">`. */
export function todayDateInput(now = new Date()): string {
  const y = String(now.getFullYear()).padStart(4, '0');
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

/** Convert `YYYY-MM-DD` (or `YYYY.MM.DD`) to a PGN `[Date]` tag value. */
export function formatPgnDate(raw: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(raw.trim()) ?? /^(\d{4})\.(\d{2})\.(\d{2})$/.exec(raw.trim());
  if (!m) return '????.??.??';
  const y = Number(m[1]);
  const mo = Number(m[2]);
  const d = Number(m[3]);
  const check = new Date(Date.UTC(y, mo - 1, d));
  if (check.getUTCFullYear() !== y || check.getUTCMonth() + 1 !== mo || check.getUTCDate() !== d) {
    return '????.??.??';
  }
  return `${m[1]}.${m[2]}.${m[3]}`;
}

/**
 * Parse an optional rating field. Returns `null` when empty, a positive integer when valid
 * (1..9999), or `'invalid'` otherwise.
 */
export function parseOptionalRating(raw: string): number | null | 'invalid' {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (!/^\d+$/.test(trimmed)) return 'invalid';
  const n = Number(trimmed);
  return Number.isInteger(n) && n >= 1 && n <= 9999 ? n : 'invalid';
}

/**
 * Infer which side belonged to the user from linked account names (lower case).
 * Defaults to `'neither'` when neither name matches, so games between other players do not skew
 * personal statistics.
 */
export function defaultUserSide(white: string, black: string, ownNames: ReadonlySet<string>): OwnerSide {
  const w = ownNames.has(white.trim().toLowerCase());
  const b = ownNames.has(black.trim().toLowerCase());
  if (w && b) return 'both';
  if (w) return 'white';
  if (b) return 'black';
  return 'neither';
}

/**
 * Detect whether the main line on the board has reached a finished position (checkmate, stalemate,
 * insufficient material, threefold repetition, or 50-move draw). Replays from the root so stepping
 * back in the move list still presets the finished game's result.
 */
export function detectBoardResult(tree: AnalysisTree): GameResult {
  const chess = new Chess(tree.root.fen);
  for (let node = tree.root.children[0]; node; node = node.children[0]) {
    try {
      chess.move(node.san);
    } catch {
      break;
    }
  }
  if (chess.isCheckmate()) return chess.turn() === 'w' ? '0-1' : '1-0';
  if (chess.isStalemate() || chess.isDraw()) return '1/2-1/2';
  return '*';
}

/**
 * Build a PGN string for the game on the Analysis board, ready for `importPgn`.
 *
 * The main line becomes `game.moves` in the importer. Variations and comments from the tree are
 * kept verbatim in the PGN text so nothing the user wrote is silently dropped; the desktop
 * importer keeps the raw PGN while indexing the main line, and `chess.js` in browser preview
 * accepts them too.
 *
 * Throws if the board has no moves.
 */
export function buildAnalysisGamePgn(tree: AnalysisTree, details: SaveGameDetails, localOnly = false): string {
  if (!tree.root.children.length) {
    throw new Error('no moves');
  }
  const white = details.white.trim() || 'White';
  const black = details.black.trim() || 'Black';
  const event = details.event?.trim() || 'Over the board';
  const date = formatPgnDate(details.date);
  const result = details.result;
  const headers = [
    `[Event "${escapeHeader(event)}"]`,
    '[Site "OpenPly"]',
    `[Date "${date}"]`,
    '[Round "-"]',
    `[White "${escapeHeader(white)}"]`,
    `[Black "${escapeHeader(black)}"]`,
    `[Result "${result}"]`,
  ];
  if (details.whiteElo != null && details.whiteElo > 0) headers.push(`[WhiteElo "${details.whiteElo}"]`);
  if (details.blackElo != null && details.blackElo > 0) headers.push(`[BlackElo "${details.blackElo}"]`);
  const tc = details.timeControl?.trim();
  if (tc) headers.push(`[TimeControl "${escapeHeader(tc)}"]`);
  if (tree.root.fen !== START_FEN) {
    headers.push('[SetUp "1"]');
    headers.push(`[FEN "${escapeHeader(tree.root.fen)}"]`);
  }

  // Reuse AnalysisTree.toPgn() so variation and comment formatting stays in one place.
  const raw = tree.toPgn();
  const movetext = tree.root.fen === START_FEN
    ? raw
    : raw.slice(raw.indexOf('\n\n') + 2).trim();
  const pgn = `${headers.join('\n')}\n\n${movetext} ${result}\n`;
  return localOnly ? markPgnLocalOnly(pgn) : pgn;
}
