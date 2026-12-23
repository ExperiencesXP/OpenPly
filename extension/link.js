// The connection to OpenPly on this computer: browser native messaging, protocol 2 (spec/link).

const HOST = 'openply_link';
const TIMEOUT_MS = 15_000;

/** A failure with a code the popup explains: see the `error_*` messages. */
export class LinkError extends Error {
  constructor(code, detail = '') {
    super(detail || code);
    this.code = code;
    this.detail = detail;
  }
}

/**
 * Why the browser ended the connection, from its own message. Firefox says "No such native
 * application" both when nothing is registered and when the registration does not allow this
 * extension; the same button in OpenPly fixes both.
 */
export function disconnectCode(message) {
  if (/forbidden/i.test(message)) return 'forbidden';
  if (/not found|no such native application/i.test(message)) return 'not_registered';
  return 'stopped';
}

export class Link {
  #port;
  #pending = new Map();
  #next = 1;
  #failure = null;

  constructor(runtime) {
    this.#port = runtime.connectNative(HOST);
    this.#port.onMessage.addListener((frame) => this.#receive(frame));
    this.#port.onDisconnect.addListener((port) => {
      const message = port?.error?.message ?? runtime.lastError?.message ?? '';
      this.#failure = new LinkError(disconnectCode(message), message);
      for (const { reject } of this.#pending.values()) reject(this.#failure);
      this.#pending.clear();
    });
  }

  /** Says hello and makes sure this OpenPly can do what the extension needs. */
  async hello(clientVersion) {
    const hello = await this.#send('hello', { type: 'hello', protocolVersion: 2, client: 'openply-extension', clientVersion });
    const can = hello.capabilities ?? [];
    if (!['archive.add', 'game.status', 'app.open'].every((name) => can.includes(name))) throw new LinkError('outdated');
    if (!hello.features?.archive) throw new LinkError('archive');
  }

  async status(gameId) {
    const answer = await this.#request('game.status', { gameIds: [gameId] });
    return answer.games[0].state;
  }

  /** Stores one game; resolves with its id in OpenPly. */
  async add(entry) {
    const [result] = (await this.#request('archive.add', { games: [entry] })).results;
    if (result.status === 'failed') throw new LinkError('refused', result.error);
    return result.gameId;
  }

  async open(gameId) {
    await this.#request('app.open', { route: `game/${gameId}` });
  }

  async #request(type, fields) {
    const requestId = `r${this.#next++}`;
    return (await this.#send(requestId, { type, requestId, ...fields })).payload;
  }

  #send(key, frame) {
    if (this.#failure) return Promise.reject(this.#failure);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#pending.delete(key);
        reject(new LinkError('silent'));
      }, TIMEOUT_MS);
      const settle = (done) => (value) => {
        clearTimeout(timer);
        done(value);
      };
      this.#pending.set(key, { resolve: settle(resolve), reject: settle(reject) });
      this.#port.postMessage(frame);
    });
  }

  #receive(frame) {
    const key = frame.requestId ?? 'hello';
    const waiting = this.#pending.get(key);
    if (!waiting) return;
    this.#pending.delete(key);
    if (frame.type === 'error') waiting.reject(new LinkError('refused', frame.message ?? ''));
    else waiting.resolve(frame);
  }
}
