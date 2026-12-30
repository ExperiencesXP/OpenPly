import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { archiveEntry, decodeMoves, gameFromUrl, readGame } from '../games.js';

test('only game pages on the two sites are games', () => {
  const ids = {
    'https://www.chess.com/game/live/123456789': 'chesscom:123456789',
    'https://www.chess.com/game/123456789': 'chesscom:123456789',
    'https://www.chess.com/de/game/daily/123456?move=3': 'chesscom:daily-123456',
    'https://www.chess.com/game/daily/123456789': 'chesscom:daily-123456789',
    'https://www.chess.com/analysis/game/live/123456789/review': 'chesscom:123456789',
    'https://lichess.org/abcd1234': 'lichess:abcd1234',
    'https://lichess.org/abcd1234/black#12': 'lichess:abcd1234',
    'https://lichess.org/abcd1234WXYZ': 'lichess:abcd1234',
  };
  for (const [url, id] of Object.entries(ids)) assert.equal(gameFromUrl(url)?.gameId, id, url);
  assert.equal(gameFromUrl('https://www.chess.com/game/daily/123456').kind, 'daily');
  for (const url of [
    '',
    'about:blank',
    'https://www.chess.com/play/online',
    'https://www.chess.com/game/computer/123456',
    'https://www.chess.com/member/alex',
    'https://lichess.org/training',
    'https://lichess.org/study/abcd1234',
    'https://lichess.org/tournament',
    'http://lichess.org/abcd1234',
    'https://lichess.org.example.com/abcd1234',
    'https://example.com/game/live/123456789',
  ]) assert.equal(gameFromUrl(url), null, url);
});

test('the move list becomes UCI moves', () => {
  assert.deepEqual(decodeMoves('mC0Sks'), ['e2e4', 'e7e6', 'c2c3']);
  // a8=Q, axb8=N, and Black's hxg1=R.
  assert.deepEqual(decodeMoves('W~W)p['), ['a7a8q', 'a7b8n', 'h2g1r']);
  assert.throws(() => decodeMoves('mC0'), /cut off/);
  assert.throws(() => decodeMoves('m '), /unknown square/);
});

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
  delete globalThis.location;
});

/** A fake site: `answers` maps a path prefix to a body; every request is recorded. */
function site(origin, answers) {
  const requests = [];
  globalThis.location = { origin };
  globalThis.fetch = async (url) => {
    requests.push(url.slice(origin.length));
    const hit = Object.entries(answers).find(([path]) => url.startsWith(origin + path));
    if (!hit) return new Response('', { status: 404 });
    return hit[1] instanceof Response ? hit[1] : new Response(typeof hit[1] === 'string' ? hit[1] : JSON.stringify(hit[1]));
  };
  return requests;
}

const lichess = gameFromUrl('https://lichess.org/abcd1234');
const chesscom = gameFromUrl('https://www.chess.com/game/live/123456789');
const pgn = (result, extra = '') => `[Site "https://lichess.org/abcd1234"]\n[Result "${result}"]\n${extra}\n`;

test('a Lichess game in progress is asked for its headers and nothing else', async () => {
  const requests = site('https://lichess.org', { '/game/export/': pgn('*') });
  assert.deepEqual(await readGame(lichess, true), { state: 'unfinished' });
  assert.equal(requests.length, 1);
  assert.match(requests[0], /moves=false/);
});

test('a Chess.com game in progress returns nothing about itself', async () => {
  const headers = { Result: '*', White: 'alex' };
  site('https://www.chess.com', { '/callback/live/game/123456789': { game: { id: 123456789, isFinished: false, pgnHeaders: headers, moveList: 'mC' } } });
  assert.deepEqual(await readGame(chesscom, true), { state: 'unfinished' });
  // A final-looking result on a running game does not count either.
  site('https://www.chess.com', { '/callback/': { game: { id: 123456789, isFinished: false, pgnHeaders: { Result: '1-0' }, moveList: 'mC' } } });
  assert.deepEqual(await readGame(chesscom, true), { state: 'unfinished' });
});

test('the moves of a finished game are read only when asked for', async () => {
  const requests = site('https://lichess.org', { '/game/export/': pgn('1-0') });
  assert.deepEqual(await readGame(lichess, false), { state: 'finished' });
  assert.equal(requests.length, 1);
  assert.deepEqual(archiveEntry(lichess, await readGame(lichess, true)), { pgn: pgn('1-0') });
});

test('a finished Chess.com game becomes headers, moves and clocks', async () => {
  const game = { id: 123456789, isFinished: true, type: 'chess', pgnHeaders: { White: 'alex', WhiteElo: 1500, Result: '0-1', Odd: { a: 1 } }, moveList: 'mC0S', moveTimestamps: '1799,1787' };
  site('https://www.chess.com', { '/callback/live/game/123456789': { game } });
  assert.deepEqual(await readGame(chesscom, false), { state: 'finished' });
  assert.deepEqual(archiveEntry(chesscom, await readGame(chesscom, true)), {
    headers: { White: 'alex', WhiteElo: '1500', Result: '0-1', Link: 'https://www.chess.com/game/live/123456789' },
    moves: ['e2e4', 'e7e6'],
    clocksMs: [179900, 178700],
  });
  const daily = archiveEntry(chesscom, { headers: { Result: '1-0' }, moveList: 'mC', moveTimestamps: '' });
  assert.equal('clocksMs' in daily, false);
});

test('other answers are named, never guessed at', async () => {
  const state = async (game, origin, answers) => {
    site(origin, answers);
    return (await readGame(game, true)).state;
  };
  assert.equal(await state(lichess, 'https://lichess.org', {}), 'missing');
  assert.equal(await state(lichess, 'https://lichess.org', { '/': '<html>' }), 'unreadable');
  assert.equal(await state(lichess, 'https://lichess.org', { '/': pgn('1-0', '[Variant "Atomic"]') }), 'variant');
  assert.equal(await state(lichess, 'https://lichess.org', { '/': new Response('', { status: 429 }) }), 'failed');
  assert.equal(await state(chesscom, 'https://www.chess.com', { '/': {} }), 'unreadable');
  assert.equal(await state(chesscom, 'https://www.chess.com', { '/': 'not json' }), 'failed');
  const other = { id: 5, isFinished: true, pgnHeaders: { Result: '1-0' }, moveList: 'mC' };
  assert.equal(await state(chesscom, 'https://www.chess.com', { '/': { game: other } }), 'unreadable');
  assert.equal(await state(chesscom, 'https://www.chess.com', { '/': { game: { ...other, id: 123456789, type: 'chess960' } } }), 'variant');
});
