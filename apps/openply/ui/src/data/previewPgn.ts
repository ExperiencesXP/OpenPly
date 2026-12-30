import { Chess } from 'chess.js';
import type { Platform } from './appTypes';
import type { Game, GameResult } from './types';

export function splitPgn(text: string): string[] {
  const normalised = text.replace(/\r\n?/g, '\n').trim();
  if (!normalised) return [];
  const parts = normalised.split(/\n\s*\n(?=\[Event )/);
  return parts.map((p) => p.trim()).filter(Boolean);
}

export function num(v: string | undefined): number | null {
  const n = v ? Number(v) : NaN;
  return Number.isFinite(n) ? n : null;
}

const CANONICAL_PGN_HEADERS: Record<string, string> = {
  WHITE: 'White', BLACK: 'Black', RESULT: 'Result', EVENT: 'Event', SITE: 'Site',
  LINK: 'Link', DATE: 'Date', UTCDATE: 'UTCDate', UTCTIME: 'UTCTime',
  WHITEELO: 'WhiteElo', BLACKELO: 'BlackElo', WHITETITLE: 'WhiteTitle', BLACKTITLE: 'BlackTitle',
  TIMECONTROL: 'TimeControl', TERMINATION: 'Termination', OPENING: 'Opening', ECO: 'ECO', FEN: 'FEN',
};

export function headerMap(tags: Map<string, string>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [key, value] of tags) out[CANONICAL_PGN_HEADERS[key] ?? key] = value;
  return out;
}

export function previewPgnResult(result: string | undefined): GameResult {
  return result === '1-0' || result === '0-1' || result === '1/2-1/2' ? result : '*';
}

export function parsePgnDate(date: string | undefined, time: string | undefined, fallback = Date.now()): number {
  const m = /^(\d{4})\.(\d{2}|\?\?)\.(\d{2}|\?\?)$/.exec(date ?? '');
  if (!m) return fallback;
  const [hh, mm, ss] = (time ?? '00:00:00').split(':').map((x) => Number(x) || 0);
  return Date.UTC(Number(m[1]), (Number(m[2]) || 1) - 1, Number(m[3]) || 1, hh, mm, ss);
}

/** Canonical `YYYY.MM.DD`, or empty when unknown or not a real calendar date. */
export function pgnDateTag(raw: string | undefined): string {
  const m = /^(\d{4})[.\/-](\d{1,2})[.\/-](\d{1,2})$/.exec((raw ?? '').trim());
  if (!m) return '';
  const y = Number(m[1]);
  const mo = Number(m[2]);
  const d = Number(m[3]);
  const check = new Date(Date.UTC(y, mo - 1, d));
  if (check.getUTCFullYear() !== y || check.getUTCMonth() + 1 !== mo || check.getUTCDate() !== d) return '';
  return `${String(y).padStart(4, '0')}.${String(mo).padStart(2, '0')}.${String(d).padStart(2, '0')}`;
}

export function platformFromHeaders(h: Record<string, string>, hint: Platform | null | undefined): Platform {
  const text = `${h['Link'] ?? ''} ${h['Site'] ?? ''}`.toLowerCase();
  if (text.includes('chess.com')) return 'chesscom';
  if (text.includes('lichess')) return 'lichess';
  return hint ?? 'unknown';
}

export function positionKey(fen: string): string {
  const fields = fen.trim().split(/[\s_]+/).filter(Boolean);
  return fields.length ? `${fields[0]} ${fields[1] ?? 'w'}` : '';
}

export function importedPositions(game: Game): string[] {
  return [game.initial_fen, ...game.moves.map((move) => move.fen_after)];
}

export function generatePgn(game: Game): string {
  const chess = new Chess(game.initial_fen);
  const headers: Record<string, string> = {
    White: game.white.name, Black: game.black.name, Result: game.result, TimeControl: game.time_control.raw,
  };
  if (game.white.rating != null) headers['WhiteElo'] = String(game.white.rating);
  if (game.black.rating != null) headers['BlackElo'] = String(game.black.rating);
  if (game.white.title) headers['WhiteTitle'] = game.white.title;
  if (game.black.title) headers['BlackTitle'] = game.black.title;
  if (game.started_at != null) {
    const date = new Date(game.started_at).toISOString();
    headers['UTCDate'] = date.slice(0, 10).replaceAll('-', '.');
    headers['UTCTime'] = date.slice(11, 19);
  }
  for (const [name, value] of Object.entries(headers)) chess.setHeader(name, value);
  for (const move of game.moves) chess.move(move.san);
  return chess.pgn({ maxWidth: 80 });
}

export function buildImportedGame(
  id: string,
  h: Record<string, string>,
  white: string,
  black: string,
  result: GameResult,
  when: number,
  chess: Chess,
  platform: Platform,
): Game {
  const history = chess.history({ verbose: true });
  const moves = history.map((move, i) => ({
    ply: i + 1, san: move.san, uci: `${move.from}${move.to}${move.promotion ?? ''}`,
    fen_after: move.after, clock_ms: null, think_ms: null,
  }));
  const raw = h['TimeControl'] ?? '-';
  const [base, inc] = raw.split('+').map((x) => Number(x));
  return {
    id,
    platform,
    external_id: null,
    url: null,
    white: { name: white, rating: num(h['WhiteElo']), title: h['WhiteTitle'] ?? null },
    black: { name: black, rating: num(h['BlackElo']), title: h['BlackTitle'] ?? null },
    user_color: null,
    result,
    termination: h['Termination'] ?? null,
    time_control: {
      raw,
      initial_ms: (base || 0) * 1000,
      increment_ms: (inc || 0) * 1000,
      delay_ms: 0,
      delay_kind: 'none',
      periods: [],
      daily_seconds_per_move: null,
      speed: base ? (base < 180 ? 'bullet' : base < 480 ? 'blitz' : base < 1500 ? 'rapid' : 'classical') : null,
      speed_origin: 'derived',
    },
    rated: null,
    started_at: when,
    initial_fen: history[0]?.before ?? chess.fen(),
    moves,
    opening: h['Opening'] ? { eco: h['ECO'] ?? null, name: h['Opening'], book_plies: null } : null,
    favourite: false,
  };
}
