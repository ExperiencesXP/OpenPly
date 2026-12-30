// Which page is a game page, and how a finished game is read and handed to OpenPly.
// No browser API is used here except inside `readGame`, which runs in the page.

/** Eight-letter Lichess pages that look like a game id. */
const LICHESS_PAGES = new Set(['analysis', 'practice', 'training', 'streamer', 'timeline', 'features', 'variant']);

/** The game a URL shows, or null. Only game pages on the two supported sites count. */
export function gameFromUrl(text) {
  let url;
  try {
    url = new URL(text);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:') return null;
  if (url.hostname === 'www.chess.com' || url.hostname === 'chess.com') {
    const match = /^\/(?:[a-z]{2}(?:[-_][A-Za-z]{2})?\/)?(?:analysis\/)?game\/(?:(live|daily)\/)?(\d{4,20})(?:\/|$)/.exec(url.pathname);
    if (!match) return null;
    const kind = match[1] ?? 'live';
    const gameId = kind === 'daily' ? `chesscom:daily-${match[2]}` : `chesscom:${match[2]}`;
    return { site: 'chesscom', kind, id: match[2], gameId };
  }
  if (url.hostname === 'lichess.org') {
    // A player's own link carries four more characters than the public id.
    const match = /^\/([A-Za-z0-9]{8})(?:[A-Za-z0-9]{4})?(?:\/(?:white|black))?\/?$/.exec(url.pathname);
    if (!match || LICHESS_PAGES.has(match[1])) return null;
    return { site: 'lichess', kind: 'game', id: match[1], gameId: `lichess:${match[1]}` };
  }
  return null;
}

/**
 * Runs in the game's page (so it must not use anything outside itself) and asks the site about the
 * game on screen.
 *
 * Fair play: the first thing looked at is whether the game has a final result. If it has none, only
 * `{ state: 'unfinished' }` leaves this function. The page itself (board, clocks, move list) is
 * never read. `withMoves` is only true after the reader pressed Send.
 */
export async function readGame(game, withMoves) {
  const FINAL = ['1-0', '0-1', '1/2-1/2'];
  const get = async (path, accept) => {
    const response = await fetch(location.origin + path, { headers: { Accept: accept } });
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return response;
  };
  try {
    if (game.site === 'lichess') {
      const header = (pgn, name) => new RegExp(`^\\[${name} "([^"]*)"\\]`, 'm').exec(pgn)?.[1];
      const path = `/game/export/${game.id}?evals=false&literate=false`;
      // Headers only: Lichess leaves the moves out of this answer.
      const head = await get(`${path}&moves=false&clocks=false&opening=false`, 'application/x-chess-pgn');
      if (!head) return { state: 'missing' };
      const headers = await head.text();
      if (!header(headers, 'Result')) return { state: 'unreadable' };
      if (!FINAL.includes(header(headers, 'Result'))) return { state: 'unfinished' };
      const variant = header(headers, 'Variant') ?? 'Standard';
      if (variant !== 'Standard' && variant !== 'From Position') return { state: 'variant' };
      if (!withMoves) return { state: 'finished' };
      const full = await get(`${path}&moves=true&clocks=true&opening=true`, 'application/x-chess-pgn');
      return full ? { state: 'finished', pgn: await full.text() } : { state: 'missing' };
    }
    const answer = await get(`/callback/${game.kind}/game/${game.id}`, 'application/json');
    if (!answer) return { state: 'missing' };
    const data = (await answer.json())?.game;
    if (typeof data?.isFinished !== 'boolean') return { state: 'unreadable' };
    if (!data.isFinished || !FINAL.includes(data.pgnHeaders?.Result)) return { state: 'unfinished' };
    if (String(data.id) !== game.id || typeof data.moveList !== 'string') return { state: 'unreadable' };
    if ((data.type ?? 'chess') !== 'chess') return { state: 'variant' };
    if (!withMoves) return { state: 'finished' };
    return { state: 'finished', headers: data.pgnHeaders, moveList: data.moveList, moveTimestamps: data.moveTimestamps ?? '' };
  } catch (error) {
    return { state: 'failed', detail: String(error?.message ?? error) };
  }
}

const TCN = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!?{~}(^)[_]@#$,./&-*++=';

/**
 * Chess.com's move list as UCI moves. Two characters are one move: the squares numbered a1, b1 … h8.
 * A second number of 64 or more is a promotion: piece (q, n, r, b) times three, plus the direction.
 */
export function decodeMoves(text) {
  if (text.length % 2) throw new Error('the move list is cut off');
  const square = (n) => {
    if (!(n >= 0 && n < 64)) throw new Error('the move list has an unknown square');
    return 'abcdefgh'[n % 8] + (Math.floor(n / 8) + 1);
  };
  const moves = [];
  for (let i = 0; i < text.length; i += 2) {
    const from = TCN.indexOf(text[i]);
    let to = TCN.indexOf(text[i + 1]);
    let promotion = '';
    if (to >= 64) {
      promotion = 'qnrb'[Math.floor((to - 64) / 3)];
      if (!promotion) throw new Error('the move list has an unknown promotion');
      to = from + (from < 16 ? -8 : 8) + ((to - 64) % 3) - 1;
    }
    moves.push(square(from) + square(to) + promotion);
  }
  return moves;
}

/** The `archive.add` entry for a finished game that `readGame` returned with its moves. */
export function archiveEntry(game, read) {
  if (read.pgn !== undefined) return { pgn: read.pgn };
  const headers = {};
  for (const [name, value] of Object.entries(read.headers)) {
    if (typeof value === 'string' || typeof value === 'number') headers[name] = String(value);
  }
  headers.Link = `https://www.chess.com/game/${game.kind}/${game.id}`;
  const entry = { headers, moves: decodeMoves(read.moveList) };
  // Tenths of a second left after each move. Daily games have none.
  const clocks = String(read.moveTimestamps).split(',').map(Number);
  if (read.moveTimestamps && clocks.every((n) => Number.isInteger(n) && n >= 0)) {
    entry.clocksMs = clocks.slice(0, entry.moves.length).map((n) => n * 100);
  }
  return entry;
}
