// A stand-in for www.chess.com and lichess.org. The browser is pointed at `port` as its proxy, and
// every host it asks for ends here, so nothing in a test can reach the real sites.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import { join } from 'node:path';

const LICHESS = {
  finish01: {
    head: '[Event "Rated blitz game"]\n[Site "https://lichess.org/finish01"]\n[Date "2026.12.01"]\n[White "alex"]\n[Black "sam"]\n[Result "0-1"]\n[Variant "Standard"]\n[TimeControl "180+2"]\n[Termination "Normal"]\n',
    moves: '1. f3 { [%clk 0:03:00] } 1... e5 { [%clk 0:03:00] } 2. g4 { [%clk 0:02:58] } 2... Qh4# { [%clk 0:02:59] } 0-1',
  },
  running1: { head: '[Site "https://lichess.org/running1"]\n[White "alex"]\n[Black "sam"]\n[Result "*"]\n[Variant "Standard"]\n', moves: '1. e4 *' },
};

const CHESSCOM = {
  1234567: {
    id: 1234567, isFinished: true, type: 'chess', moveList: 'nv0KoE7F', moveTimestamps: '1800,1795,1780,1790',
    pgnHeaders: { Event: 'Live Chess', Site: 'Chess.com', Date: '2026.12.02', White: 'alex', Black: 'sam', Result: '0-1', WhiteElo: 1500, BlackElo: 1510, TimeControl: '180+2', Termination: 'sam won by checkmate' },
  },
  7654321: { id: 7654321, isFinished: false, type: 'chess', moveList: 'mC', moveTimestamps: '1800', pgnHeaders: { White: 'alex', Black: 'sam', Result: '*' } },
};

function answer(request, response) {
  const url = new URL(request.url, `https://${request.headers.host}`);
  const send = (type, body) => response.writeHead(200, { 'Content-Type': type }).end(body);
  const exported = /^\/game\/export\/(\w+)$/.exec(url.pathname)?.[1];
  const callback = /^\/callback\/live\/game\/(\d+)$/.exec(url.pathname)?.[1];
  if (url.host === 'lichess.org' && LICHESS[exported]) {
    const game = LICHESS[exported];
    return send('application/x-chess-pgn', `${game.head}\n${url.searchParams.get('moves') === 'false' ? '' : game.moves}\n`);
  }
  if (url.host === 'www.chess.com' && CHESSCOM[callback]) return send('application/json', JSON.stringify({ game: CHESSCOM[callback] }));
  if (request.headers.accept?.includes('text/html')) return send('text/html', '<!doctype html><title>Fake game page</title><h1>Fake game page</h1>');
  response.writeHead(404).end();
}

/** Starts the site. `hosts` collects every host the browser asked for, `requests` every URL served. */
export async function startSite(dir) {
  const [key, cert] = [join(dir, 'site.key'), join(dir, 'site.crt')];
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=fake', '-addext', 'subjectAltName=DNS:lichess.org,DNS:www.chess.com', '-keyout', key, '-out', cert], { stdio: 'ignore' });
  const requests = [];
  const hosts = new Set();
  const site = https.createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (request, response) => {
    requests.push(`https://${request.headers.host}${request.url}`);
    answer(request, response);
  });
  await new Promise((ready) => site.listen(0, '127.0.0.1', ready));
  const proxy = http.createServer((_, response) => response.writeHead(502).end());
  proxy.on('connect', (request, socket) => {
    const host = request.url.replace(/:443$/, '');
    hosts.add(host);
    socket.on('error', () => {});
    if (host !== 'lichess.org' && host !== 'www.chess.com') return socket.end('HTTP/1.1 502 Blocked\r\n\r\n');
    const upstream = net.connect(site.address().port, '127.0.0.1', () => {
      socket.write('HTTP/1.1 200 OK\r\n\r\n');
      socket.pipe(upstream).pipe(socket);
    });
    upstream.on('error', () => socket.destroy());
  });
  await new Promise((ready) => proxy.listen(0, '127.0.0.1', ready));
  return {
    port: proxy.address().port,
    requests,
    hosts,
    close: () => [proxy, site].forEach((server) => (server.closeAllConnections(), server.close())),
  };
}
