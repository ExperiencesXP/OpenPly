import assert from 'node:assert/strict';
import { test } from 'node:test';
import { disconnectCode, Link } from '../link.js';

/** A browser runtime whose native host answers with `reply(frame)`. */
function runtime(reply) {
  const listeners = { message: [], disconnect: [] };
  const self = {
    lastError: null,
    sent: [],
    connectNative: () => ({
      onMessage: { addListener: (f) => listeners.message.push(f) },
      onDisconnect: { addListener: (f) => listeners.disconnect.push(f) },
      postMessage: (frame) => {
        self.sent.push(frame);
        const answer = reply(frame);
        if (answer) queueMicrotask(() => listeners.message.forEach((f) => f(answer)));
      },
    }),
    disconnect: (message) => {
      self.lastError = { message };
      listeners.disconnect.forEach((f) => f({}));
    },
  };
  return self;
}

const HELLO = { type: 'hello', capabilities: ['archive.add', 'game.status', 'app.open'], features: { archive: true } };
const result = (frame, payload) => ({ type: 'result', requestId: frame.requestId, payload });

test('a game is stored, looked up and opened', async () => {
  const host = runtime((frame) => ({
    hello: HELLO,
    'archive.add': result(frame, { results: [{ gameId: 'lichess:abcd1234', status: 'inserted' }] }),
    'game.status': result(frame, { games: [{ gameId: 'lichess:abcd1234', state: 'archived' }] }),
    'app.open': result(frame, { opened: true }),
  })[frame.type]);
  const link = new Link(host);
  await link.hello('0.1.0');
  assert.equal(await link.add({ pgn: 'x' }), 'lichess:abcd1234');
  assert.equal(await link.status('lichess:abcd1234'), 'archived');
  await link.open('lichess:abcd1234');
  assert.equal(host.sent.at(-1).route, 'game/lichess:abcd1234');
});

test('an older OpenPly and an unreadable library are told apart', async () => {
  await assert.rejects(new Link(runtime(() => ({ ...HELLO, capabilities: ['game.status'] }))).hello(), { code: 'outdated' });
  await assert.rejects(new Link(runtime(() => ({ ...HELLO, features: { archive: false } }))).hello(), { code: 'archive' });
});

test('a refused game carries the reason', async () => {
  const link = new Link(runtime((frame) => (frame.type === 'hello' ? HELLO : result(frame, { results: [{ gameId: null, status: 'failed', error: 'not finished' }] }))));
  await link.hello();
  await assert.rejects(link.add({}), { code: 'refused', detail: 'not finished' });
});

test('the browser’s own message says why there is no connection', async () => {
  for (const [message, code] of [
    ['Specified native messaging host not found.', 'not_registered'],
    ['No such native application openply_link', 'not_registered'],
    ['Access to the specified native messaging host is forbidden.', 'forbidden'],
    ['Native host has exited.', 'stopped'],
    ['', 'stopped'],
  ]) assert.equal(disconnectCode(message), code, message);
  const host = runtime(() => null);
  const link = new Link(host);
  const waiting = link.hello();
  host.disconnect('Specified native messaging host not found.');
  await assert.rejects(waiting, { code: 'not_registered' });
  await assert.rejects(link.status('x'), { code: 'not_registered' });
});
