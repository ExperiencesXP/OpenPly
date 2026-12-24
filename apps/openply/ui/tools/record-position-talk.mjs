#!/usr/bin/env node
// Records what the coach says about each position of the fixture games, so the browser preview shows
// the desktop app's own answers. Run it after changing what `openply_coach::position_talk` says.
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createServer } from 'vite';

/** Deep enough for the coach to explain. */
const DEPTH = 18;
const root = resolve(import.meta.dirname, '..');
const server = await createServer({ root, server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' });
try {
  const { FixtureSource } = await server.ssrLoadModule('/src/data/fixtureSource.ts');
  const { positionEvaluationAt } = await server.ssrLoadModule('/src/logic/branch.ts');
  const source = new FixtureSource();
  const asked = [];
  const bundles = await Promise.all(['game-1', 'game-2', 'game-3'].map((id) => source.getBundle(id)));
  // The games share openings, and the preview answers with the first search it finds.
  const search = (fen) => bundles.map((bundle) => positionEvaluationAt(bundle, fen)).find((ev) => ev) ?? { fen, lines: [] };
  for (const bundle of bundles) {
    let before = null;
    for (const { fen, uci } of [{ fen: bundle.game.initial_fen, uci: null }, ...bundle.game.moves.map((m) => ({ fen: m.fen_after, uci: m.uci }))]) {
      const found = search(fen);
      // The fixtures are finished Stockfish searches that do not say how deep they went.
      const evaluation = { ...found, depth: found.lines.length ? DEPTH : 0 };
      asked.push({ eval: evaluation, before, uci });
      before = evaluation;
    }
  }
  const talks = JSON.parse(execFileSync('cargo', ['run', '-q', '-p', 'openply-coach', '--example', 'position_talk'], {
    cwd: resolve(root, '../../..'), input: JSON.stringify(asked), maxBuffer: 1 << 28, stdio: ['pipe', 'pipe', 'inherit'],
  }).toString());
  const out = {};
  asked.forEach((a, i) => { if (talks[i].length) out[`${a.eval.fen}|${a.uci ?? ''}`] = talks[i]; });
  writeFileSync(resolve(root, 'fixtures/position-talk.json'), `${JSON.stringify(out)}\n`);
  console.log(`${Object.keys(out).length} positions recorded`);
} finally {
  await server.close();
}
