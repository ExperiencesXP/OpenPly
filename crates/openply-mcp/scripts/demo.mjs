// Speaks MCP to openply-mcp over stdio, as an agent would, and shows what comes back for a short
// invented game. Needs Stockfish.
//
//   node crates/openply-mcp/scripts/demo.mjs <path to openply-mcp> [openply-mcp options]
//
// Set OPENPLY_DATA_DIR to an empty folder to keep it away from your own OpenPly settings.
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';

const PGN = `[Event "Invented evening"]
[Date "2026.03.01"]
[White "Rook Lifter"]
[Black "Pawn Storm"]
[Result "1-0"]

1. e4 e5 2. Nf3 d6 3. Bc4 Bg4 4. Nc3 g6 5. Nxe5 Bxd1 6. Bxf7+ Ke7 7. Nd5# 1-0`;

const [program, ...options] = process.argv.slice(2);
if (!program) {
  console.error('usage: node demo.mjs <path to openply-mcp> [options]');
  process.exit(2);
}
const server = spawn(program, options, { stdio: ['pipe', 'pipe', 'inherit'] });
server.on('error', (error) => {
  console.error(`could not start openply-mcp: ${error.message}`);
  process.exit(1);
});
const waiting = new Map();
createInterface({ input: server.stdout }).on('line', (line) => {
  const message = JSON.parse(line); // Throws if anything but the protocol is on stdout.
  if (message.method === 'notifications/progress') {
    console.error(message.params.message);
  } else {
    waiting.get(message.id)?.(message);
  }
});
const send = (message) => server.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
let id = 0;
const request = (method, params) => new Promise((resolve) => {
  id += 1;
  waiting.set(id, resolve);
  send({ id, method, params });
});

await request('initialize', {
  protocolVersion: '2025-11-25',
  capabilities: {},
  clientInfo: { name: 'demo', version: '1' },
});
send({ method: 'notifications/initialized' });
const { result: list } = await request('tools/list', {});
console.log(`tools: ${list.tools.map((tool) => tool.name).join(', ')}`);

const started = Date.now();
const { result, error } = await request('tools/call', {
  _meta: { progressToken: 'demo' },
  name: 'annotate_game',
  arguments: { pgn: PGN, side: 'white' },
});
if (error || result.isError) {
  console.error(error?.message ?? result.content[0].text);
  process.exitCode = 1;
} else {
  const { pgn, ...facts } = result.structuredContent;
  console.log(JSON.stringify(facts, null, 2));
  console.log(pgn);
  console.log(`${Date.now() - started} ms, ${JSON.stringify(result.structuredContent).length} characters`);
}
server.stdin.end();
