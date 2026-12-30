// The keyboard focus survives redraws, dialogs keep their keys, and the narrow review keeps its order.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium;
// SHOTS=<dir> also saves screenshots of the narrow review.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function open(hash, viewport = { width: 1280, height: 860 }, games = 12) {
  const page = await (await browser.newContext({ viewport, reducedMotion: 'reduce', locale: 'en-GB' })).newPage();
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  await page.goto(`${base}?games=${games}${hash}`);
  await page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
  return page;
}
const done = async (page) => {
  assert.deepEqual(page.errors, []);
  await page.context().close();
};
const settle = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
const focused = (page) => page.evaluate(() => {
  const el = document.activeElement;
  return el.dataset.action ?? el.dataset.an ?? el.dataset.node ?? el.getAttribute('href') ?? el.name ?? el.tagName;
});

async function library() {
  const page = await open('#/library');
  await page.locator('.lib-row').first().waitFor();
  // Both names of a game that is not the reader's own are links; a live update redraws the row.
  const kept = await page.evaluate(() => {
    const view = window.openply.library;
    const at = view.items.findIndex((row) => row);
    const node = document.querySelector(`.lib-row[data-index="${at}"]`);
    const row = { ...view.items[at], user_color: null, owner_side: 'neither', platform: 'lichess', white: { name: 'invented-one', rating: 1500 }, black: { name: 'invented-two', rating: 1500 } };
    view.fill(node, row, at, new Set());
    const links = node.querySelectorAll('.lr-player-link');
    links[1].focus();
    view.fill(node, row, at, new Set());
    return { links: links.length, on: document.activeElement.textContent };
  });
  assert.deepEqual(kept, { links: 2, on: 'invented-two' });

  await page.evaluate(() => {
    const view = window.openply.library;
    let total = 5;
    view.deps.queue.view = () => ({ current: null, running: 1, position: 1, total, paused: false, searching: 1, fraction: 1 / total, etaMs: null, detail: '' });
    window.redrawQueue = () => { total += 1; view.renderQueue(); };
    window.redrawQueue();
    document.querySelector('[data-action="queueCancel"]').focus();
    window.redrawQueue();
  });
  assert.equal(await focused(page), 'queueCancel');
  await done(page);
}

async function analysis() {
  const page = await open('#/analysis', undefined, 3);
  await page.locator('[data-an="load"]').first().click();
  await page.locator('#anLoadText').fill('1. e4 c5 2. Bc4 d6 3. f4 Nc6 4. Nf3 Bg4 5. O-O Nf6 6. Qe1 Bxf3 7. Rxf3 Nd4 8. Rc3 b5 *');
  await page.locator('[data-an="loadApply"]').click();
  await page.locator('.an-pv-move').first().focus();
  await page.evaluate(() => window.openply.analysis.renderEngine());
  assert.ok(await page.evaluate(() => document.activeElement.matches('.an-pv-move')), 'an engine move keeps the focus');
  const move = page.locator('.an-move').nth(1);
  const id = await move.getAttribute('data-node');
  await move.focus();
  await page.keyboard.press('Enter');
  await page.locator(`.an-move.is-current[data-node="${id}"]`).waitFor();
  await page.waitForFunction(() => {
    const v = window.openply.analysis;
    const fen = v.tree.current.fen;
    return !v.inFlight && v.queue.length === 0 && (v.evals.has(fen) || v.failed.has(fen));
  });
  await settle(page);
  assert.equal(await focused(page), id, 'the pressed move keeps the focus');
  // Pressed until nothing is left to delete: the focus stays in the card.
  await page.locator('#anMoves [data-an="delete"]').focus();
  await page.evaluate(() => { const v = window.openply.analysis; v.tree.goTo(v.tree.root.id); v.renderMoves(); });
  assert.equal(await page.evaluate(() => document.activeElement.id), 'anMoves');
  await done(page);
}

async function exportDialog() {
  const page = await open('#/review/game-1', undefined, 3);
  await page.waitForFunction(() => window.openply.review.store.state.bundle);
  await page.evaluate(async () => {
    const { ctl } = window.openply.review;
    await ctl.updateSettings({ class_labels: { blunder: 'Howler' } });
    const { source } = window.openply;
    const real = source.exportAnnotatedPgn?.bind(source);
    window.previews = 0;
    // Keep a deliberate async delay so the preview resolves after focus moves to another control.
    if (real) source.exportAnnotatedPgn = async (options) => { await new Promise((r) => setTimeout(r, 300)); const result = await real(options); window.previews += 1; return result; };
    ctl.openExportPgn(true);
  });
  const dialog = page.locator('#exportPgn');
  await dialog.locator('textarea').waitFor();
  assert.equal(await dialog.locator('label', { hasText: 'Howler' }).count(), 1, 'the reader\'s own class name');
  await dialog.locator('textarea').focus();
  await page.waitForFunction(() => window.previews >= 1);
  await settle(page);
  assert.equal(await page.evaluate(() => document.activeElement.tagName), 'TEXTAREA', 'the preview does not pull the focus away');
  const previews = await page.evaluate(() => window.previews);
  await dialog.locator('input[name="cls"][value="miss"]').focus();
  await page.keyboard.press('Space');
  await page.waitForFunction((count) => window.previews > count, previews);
  await settle(page);
  assert.equal(await page.evaluate(() => document.activeElement.value), 'miss');
  await done(page);
}

async function dialogs() {
  const page = await open('#/settings/live', undefined, 3);
  await page.locator('[data-action="toggleLive"]').click();
  await page.locator('.modal-scrim').waitFor();
  await page.evaluate(() => {
    window.leaked = 0;
    document.addEventListener('keydown', () => { window.leaked += 1; });
    document.activeElement.blur();
  });
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.evaluate(() => window.leaked), 0, 'no key reaches the page behind a dialog');
  assert.ok(await page.evaluate(() => document.querySelector('.modal').contains(document.activeElement)));
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('.modal-scrim').count(), 0);
  assert.equal(await focused(page), 'toggleLive', 'the focus goes back to the switch');
  assert.equal(await page.locator('.set-nav [aria-current="location"]').count(), 1);
  await done(page);
}

/** The language is chosen in Settings, so every other screen has been left and is built again. */
async function language() {
  const page = await open('#/train/clock', undefined, 3);
  assert.equal(await page.locator('.train-tabs [aria-selected="true"]').getAttribute('aria-controls'), await page.locator('.train-body[role="tabpanel"]').getAttribute('id'));
  const screens = [
    ['#/train/clock', '#shell[data-route="train"] #trainPanel .trainer h2'],
    ['#/player/lichess/invented-one', '#shell[data-route="player"] #view-player .player-content > :not([role="status"])'],
    ['#/opening/Sicilian%20Defense', '#shell[data-route="opening"] #view-opening .player-content > :not([role="status"])'],
  ];
  const texts = async () => {
    const out = [];
    for (const [hash, ready] of screens) {
      await page.evaluate((to) => { location.hash = to; }, hash);
      await page.locator(ready).first().waitFor();
      out.push(await page.locator('.view:not([hidden])').innerText());
    }
    return out;
  };
  const english = await texts();
  await page.evaluate(() => { location.hash = '#/settings'; });
  await page.locator('[data-language]').selectOption('de');
  await page.waitForFunction(() => document.documentElement.lang === 'de');
  const german = await texts();
  const words = [['Zeitmanagementtraining', /Clock/], ['Bibliothek', /Library/], ['Bibliothek', /Library/]];
  for (const [i, [word, old]] of words.entries()) {
    assert.match(english[i], old, screens[i][0]);
    assert.ok(german[i].includes(word) && german[i] !== english[i], `${screens[i][0]}: ${german[i].slice(0, 200)}`);
  }
  await done(page);
}

/** The move strip and the controls are both in sight before any scrolling, one above the other. */
async function pinnedControls(width, height) {
  const page = await open('#/review/game-1?ply=6', { width, height }, 3);
  await page.waitForFunction(() => window.openply.review.store.state.bundle && window.openply.review.store.state.screen === 'review');
  for (const pinned of [false, true]) {
    if (pinned) {
      await page.evaluate(() => window.openply.review.ctl.pinCurrentBoard());
      await page.locator('#appRoot[data-pinned="yes"]').waitFor();
      await page.locator('#pinnedBoard:not([hidden]) .pinned-board').waitFor();
    } else {
      await page.locator('#reviewTools').waitFor();
      await page.locator('#mstrip').waitFor();
      await page.locator('#controls').waitFor();
    }
    await settle(page);
    const [strip, controls, tools, card, board] = await page.evaluate(() => ['#mstrip', '#controls', '#reviewTools', '#pinnedBoard', '#pinnedBoard .pinned-board']
      .map((sel) => document.querySelector(sel)?.getBoundingClientRect().toJSON()));
    const seen = JSON.stringify({ width, height, pinned, strip, controls, tools, card, board });
    assert.ok(strip.height > 0 && strip.top >= 0 && strip.bottom <= controls.top && controls.bottom <= height, seen);
    if (!pinned) assert.ok(tools.height > 0 && tools.bottom <= strip.top, seen);
    if (pinned) assert.ok(board.width > 0 && board.left >= card.left && board.right <= card.right && board.bottom <= card.bottom, seen);
  }
  await done(page);
}

async function narrow() {
  const page = await open('#/review/game-1?ply=6', { width: 390, height: 844 }, 3);
  await page.waitForFunction(() => window.openply.review.store.state.bundle && window.openply.review.store.state.screen === 'review');
  await page.evaluate(() => window.openply.review.ctl.pinCurrentBoard());
  await page.locator('#appRoot[data-pinned="yes"]').waitFor();
  await page.locator('#pinnedBoard:not([hidden]) .pinned-board').waitFor();
  await settle(page);
  const shown = await page.evaluate(() => ['pbarTop', 'openingHeader', 'coach', 'boardwrap', 'pinnedBoard', 'pbarBottom', 'openingExplorer', 'reviewTools', 'under', 'coachChat', 'mstrip', 'controls']
    .map((id) => ({ id, box: document.getElementById(id).getBoundingClientRect() }))
    .filter(({ box }) => box.height > 0)
    // The move strip and the controls stick to the bottom of the window, whatever is above them.
    .filter(({ id }) => id !== 'controls' && id !== 'mstrip')
    .map(({ id, box }) => ({ id, top: Math.round(box.top) })));
  if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, 'narrow-review.png') });
  assert.ok(shown.some(({ id }) => id === 'pinnedBoard'), JSON.stringify(shown));
  assert.deepEqual(shown.map(({ top }) => top), shown.map(({ top }) => top).sort((a, b) => a - b), JSON.stringify(shown));
  await done(page);
}

try {
  browser = await launch();
  await Promise.all([library(), analysis(), exportDialog()]);
  await Promise.all([dialogs(), language(), narrow(), pinnedControls(390, 750), pinnedControls(360, 560)]);
  console.log('The focus survives redraws, dialogs keep their keys, and the narrow review keeps its order.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
