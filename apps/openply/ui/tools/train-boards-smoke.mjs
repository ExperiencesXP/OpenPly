// Run from the UI directory with node tools/train-boards-smoke.mjs after npm run build.
// Every Train section with a board shows it at the same size, and none scrolls the page on 16:9.
// Woodpecker and Blunder Shield read from the desktop app, so they get one stand-in exercise each.
import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { preview } from 'vite';

const BOARD = '.practice-board, .calc-board, .clock-board, .puzzle-board-box';
const SIDE = '.practice-coach, .trainer-panel, .puzzle-side';
const SIZES = [[1920, 1080], [1600, 900], [1366, 768], [1280, 720], [1180, 780], [900, 700], [800, 600], [768, 1024], [390, 844]];
const click = (selector) => async (page) => page.locator(selector).first().click();
const SECTIONS = {
  puzzles: ['puzzles', async () => {}],
  today: ['today', click('.training-today .btn-primary')],
  blunder: ['blunder-shield', click('[data-action="start"]')],
  woodpecker: ['woodpecker', click('[data-action="resume"]')],
  lesson: ['practice', click('[data-action="lesson"]')],
  conversion: ['practice', async (page) => { await click('[data-tab="conversions"]')(page); await click('[data-action="conversion-challenge"]')(page); }],
  clock: ['clock', async () => {}],
  calculation: ['calculation', async () => {}],
  sequence: ['calculation', click('[data-action="move-sequence"]')],
  scored: ['calculation', async (page) => {
    await page.locator('#calcVariationInput').fill('Rxd8 Rxd8 Qe8+ Rxe8 Rxe8#');
    await click('[data-action="submit"]')(page);
    await page.locator('.calc-replay-bar').waitFor();
  }],
};

/** Runs in the page: the desktop-only calls, on every data source and invisible to enumeration. */
function standIns() {
  const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const drill = { fen, game_id: 'test', ply: 1, safe: 'e2e4', trap: 'f2f3', refutation: ['e7e5', 'g2g4', 'd8h4'], note: { why: [], better: [] } };
  const set = {
    id: 1, options: { size: 25, source: 'game', themes: [], min_rating: null, max_rating: null },
    cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 500, last_played: null }],
    puzzle: {
      id: 'one', fen, convention: 'solver-first', moves: ['e2e4', 'e7e5', 'g1f3'], accepted_moves: [], rating: 1500, rating_deviation: 80,
      popularity: 90, plays: 10, themes: [], game_url: null, opening_tags: [], source: 'game', origin: null, daily_date: null,
    },
    step: 0, pending_ms: 500,
  };
  const calls = { blunderShield: async () => [drill], woodpeckerSets: async () => [set], createWoodpecker: async () => set, saveWoodpecker: async () => set };
  for (const [name, value] of Object.entries(calls)) Object.defineProperty(Object.prototype, name, { value, writable: true, configurable: true });
}

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const shots = process.env.TRAIN_SHOTS;
const failures = [];
const widths = new Map(SIZES.map((size) => [size.join('x'), {}]));
let browser;

const settle = async (page) => {
  await page.waitForFunction(() => document.getAnimations({ subtree: true }).every((a) => {
    const iterations = a.effect?.getTiming?.().iterations;
    return iterations === Infinity || a.playState !== 'running';
  }));
  await page.evaluate(async () => {
    await document.fonts?.ready;
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  });
};

async function check(name, [route, open]) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  page.setDefaultTimeout(30_000);
  if (route === 'blunder-shield' || route === 'woodpecker') await page.addInitScript(standIns);
  page.on('pageerror', (error) => failures.push(`${name}: ${error.message}`));
  await page.goto(`${server.resolvedUrls.local[0]}?games=3#/train/${route}`);
  await open(page);
  await page.locator(BOARD).locator('cg-board').waitFor();
  for (const [width, height] of SIZES) {
    await page.setViewportSize({ width, height });
    await page.waitForFunction(([w, h]) => window.innerWidth === w && window.innerHeight === h, [width, height]);
    await settle(page);
    const m = await page.evaluate(([boardSelector, sideSelector]) => {
      const body = document.querySelector('.train-body');
      const rect = (selector) => document.querySelector(selector).getBoundingClientRect();
      const board = rect(boardSelector);
      return {
        width: board.width, height: board.height,
        overflow: body.scrollHeight - body.clientHeight,
        sideways: body.scrollWidth - body.clientWidth,
        cut: Math.max(board.bottom, rect(sideSelector).bottom) - body.getBoundingClientRect().bottom,
        side: rect(sideSelector).height,
        clipped: document.querySelector(sideSelector).scrollHeight > document.querySelector(sideSelector).clientHeight + 1,
        submit: (() => {
          const button = document.querySelector('.trainer-panel [data-action="submit"]');
          return button ? button.getBoundingClientRect().bottom - rect(sideSelector).bottom : 0;
        })(),
      };
    }, [BOARD, SIDE]);
    const label = `${name} ${width}x${height}`;
    widths.get(`${width}x${height}`)[name] = Math.round(m.width);
    if (shots) await page.screenshot({ path: `${shots}/${name}-${width}x${height}.png` });
    if (Math.abs(m.width - m.height) > 1) failures.push(`${label}: board is not square`);
    if (m.sideways > 0) failures.push(`${label}: sideways overflow ${m.sideways}px`);
    // Narrower windows stack the board and its card, and scroll.
    if (width >= 900 && width / height > 4 / 5) {
      if (m.overflow > 0) failures.push(`${label}: page scrolls ${m.overflow}px`);
      if (m.cut > 0) failures.push(`${label}: board or card cut off by ${Math.round(m.cut)}px`);
      if (m.submit > 0) failures.push(`${label}: the score button is out of view`);
      if (m.clipped && m.side < 150) failures.push(`${label}: card is only ${Math.round(m.side)}px tall`);
    }
  }
  if (name === 'scored') {
    // An open conversation takes a column of its own; the exercise still fits beside it.
    await page.setViewportSize({ width: 1600, height: 900 });
    await page.waitForFunction(() => window.innerWidth === 1600 && window.innerHeight === 900);
    await page.locator('.train-coach .cc-toggle').click();
    await page.locator('.train-coach .cc-toggle[aria-expanded="true"]').waitFor();
    await page.locator('.train-coach .cc-body:not([hidden])').waitFor();
    await settle(page);
    if (shots) await page.screenshot({ path: `${shots}/conversation.png` });
    assert.ok(await page.locator('.train-body').evaluate((el) => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth));
    await page.locator('.train-coach .cc-toggle').click();
    // Stepping repaints the card; it must not lose the reader's place.
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.locator('.calc-mode-tab').last().click();
    const card = page.locator('.trainer-panel');
    const before = await card.evaluate((el) => (el.scrollTop = el.scrollHeight, el.scrollTop));
    assert.ok(before > 0, 'a long card scrolls by itself');
    await page.locator('[data-action="replay-next"]').click();
    assert.equal(await card.evaluate((el) => el.scrollTop), before);
  }
  await page.close();
}

try {
  browser = await chromium.launch();
  const queue = Object.entries(SECTIONS);
  // A few pages at a time: each one may run an engine.
  await Promise.all(Array.from({ length: 3 }, async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const [name, section] = next;
      await check(name, section).catch((error) => failures.push(`${name}: ${error.message}`));
    }
  }));
  for (const [size, boards] of widths) {
    console.log(size, JSON.stringify(boards));
    const all = Object.values(boards);
    if (Math.max(...all) - Math.min(...all) > 1) failures.push(`${size}: boards differ in size`);
  }
  assert.deepEqual(failures, []);
  console.log('Every Train board has the same size and fits without scrolling.');
} finally {
  await browser?.close();
  await server.close();
}
