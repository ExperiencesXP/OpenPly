// Ask Coach on every main screen: absent without a model, and useful with one.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium;
// SHOTS=<dir> also saves screenshots. The model is a stand-in inside the page; nothing is sent.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { chromium } from 'playwright';
import { preview } from 'vite';

const SIZES = [[1280, 860], [390, 750], [360, 640]];
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function open(width, height, hash) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce', deviceScaleFactor: process.env.SHOTS ? 2 : 1 });
  page.setDefaultTimeout(8000);
  page.errors = [];
  page.on('pageerror', error => page.errors.push(error.message));
  page.on('request', request => {
    if (!/^(blob|data):/.test(request.url()) && !request.url().startsWith(base)) page.errors.push(`contacted ${request.url()}`);
  });
  await page.goto(`${base}?games=3${hash}`);
  // Everything a model would be asked goes through these.
  await page.waitForFunction(() => window.openply?.source);
  await page.evaluate(() => {
    window.asked = [];
    window.openply.source.coachChat = async request => {
      window.asked.push(request);
      const fen = request.fen;
      const move = fen && window.lineFor?.[fen];
      const segments = [{ kind: 'text', text: 'The idea is to use the most active piece first' }];
      if (move) segments.push({ kind: 'text', text: ', starting with ' }, { kind: 'move', text: move.san, check: 'engine', san: move.san, uci: move.line[0], fen, line: move.line, line_san: [move.san] });
      segments.push({ kind: 'text', text: '.' });
      if (request.scope === 'archive') return { reply: { segments, illegal_moves: [] }, model: 'fake', games: [{ id: 'game-3', label: 'A game' }] };
      return { reply: { segments, illegal_moves: [] }, model: 'fake', games: [] };
    };
    for (const name of ['coachListModels', 'coachTestConnection']) {
      window.openply.source[name] = async request => { window.asked.push(request); return { models: ['small:4b'], model: 'fake', elapsed_ms: 900, on_this_computer: true }; };
    }
  });
  return page;
}

const configure = page => page.evaluate(() => window.openply.review.ctl.updateSettings({ coach_ai_provider: 'ollama', coach_ai_ollama_model: 'fake' }));
const shot = (page, name) => (process.env.SHOTS ? page.screenshot({ path: join(process.env.SHOTS, `${name}-${page.viewportSize().width}.png`) }) : null);
/** The drawer fits: nothing sticks out sideways, and the input can be reached. */
async function fits(page, where) {
  const wide = await page.evaluate(() => {
    const el = [...document.querySelectorAll('.coach-chat')].find(x => x.getClientRects().length);
    const r = el.getBoundingClientRect();
    return { left: r.left, right: r.right, page: document.documentElement.scrollWidth, width: innerWidth };
  });
  assert.ok(wide.left >= -1 && wide.right <= wide.width + 1 && wide.page <= wide.width + 1, `${where}: ${JSON.stringify(wide)}`);
  await page.locator('.coach-chat:visible .cc-input').scrollIntoViewIfNeeded();
  assert.ok(await page.locator('.coach-chat:visible .cc-input').isVisible(), `${where}: input`);
}

async function askStarter(page, where) {
  const drawer = page.locator('.coach-chat:visible');
  await drawer.waitFor();
  if (await drawer.locator('.cc-toggle').getAttribute('aria-expanded') !== 'true') await drawer.locator('.cc-toggle').click();
  await fits(page, where);
  await shot(page, `${where}-starters`);
  await drawer.locator('.cc-starters button').first().click();
  await drawer.getByText('most active piece').first().waitFor();
  await fits(page, where);
  await shot(page, where);
  return page.evaluate(() => window.asked.at(-1));
}

async function solvePuzzle(page) {
  await page.evaluate(() => { location.hash = '#/train/puzzles'; });
  const solution = page.locator('.train-body [data-action=solution]').first();
  await solution.waitFor();
  assert.equal(await page.locator('.coach-chat:visible').count(), 0, 'no coach on an unsolved puzzle');
  await solution.click();
}

const screens = {
  summary: async page => page.locator('[data-action=tour]').first().waitFor(),
  review: async page => page.evaluate(() => window.openply.review.ctl.startReview(null, 9)),
  guide: async page => {
    await page.locator('[data-action=tour]').first().click();
    await page.locator('.guide-host [aria-current]').waitFor({ state: 'attached' });
  },
  analysis: async page => page.evaluate(() => { location.hash = '#/analysis'; }),
  insights: async page => page.evaluate(() => { location.hash = '#/insights'; }),
  train: solvePuzzle,
};
const only = process.env.ONLY?.split(',');

async function check([width, height]) {
  for (const [name, reach] of Object.entries(screens)) {
    if (only && !only.includes(name)) continue;
    const page = await open(width, height, '#/review/game-3');
    await page.locator('[data-action=tour]').first().waitFor();
    if (name !== 'train') {
      await reach(page);
      await page.waitForTimeout(150);
      assert.equal(await page.locator('.coach-chat:visible, [data-action=guideAskCoach]').count(), 0, `${name}: nothing without a model`);
      assert.deepEqual(await page.evaluate(() => window.asked), [], `${name}: nothing asked without a model`);
      await configure(page);
      if (name === 'analysis' || name === 'insights') {
        // As a user would: change it in Settings and come back.
        await page.evaluate(() => { location.hash = '#/settings'; });
        await page.locator('#set-coachai').waitFor();
        await reach(page);
      }
    } else {
      await configure(page);
      await reach(page);
    }
    if (name === 'guide') await page.locator('[data-action=guideAskCoach]').click();
    const request = await askStarter(page, name);
    assert.equal(request.scope, { summary: 'game', insights: 'archive' }[name] ?? 'position', name);
    if (name === 'train') assert.ok(request.exercise?.solution.length, 'the finished exercise goes along');
    assert.equal((await page.evaluate(() => window.asked)).length, 1, `${name}: one question, one request`);
    assert.deepEqual(page.errors, [], name);
    await page.close();
  }
  console.log(`${width}x${height} ok`);
}

try {
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
  await Promise.all(SIZES.map(check));
} finally {
  await browser?.close();
  await server.close();
}
