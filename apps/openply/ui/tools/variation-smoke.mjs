// Exploring a variation in the review: arrow keys, another move halfway, and the two engine lines.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { Chess } from 'chess.js';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const shots = process.env.SHOTS;
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();

/** Legal lines for any position: the preview has real evaluations for its own games only. */
function analyse(fen, depth) {
  const lines = new Chess(fen).moves({ verbose: true }).slice(0, 3).map((move, i) => {
    const pv = [move.lan];
    const board = new Chess(move.after);
    while (pv.length < 8 && !board.isGameOver()) pv.push(board.move(board.moves()[0]).lan);
    return { uci: move.lan, score: { kind: 'cp', value: 30 - 10 * i }, pv, depth, nodes: null };
  });
  return { fen, depth, lines };
}

async function check([width, height]) {
  const name = `${width}x${height}`;
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.exposeFunction('fakeAnalyse', analyse);
    await page.goto(`${server.resolvedUrls.local[0]}?games=3#/review/game-3`, { waitUntil: 'commit' });
    await page.locator('[data-action=tour]').first().waitFor();
    const call = (method, ...args) => page.evaluate(([m, a]) => window.openply.review.ctl[m](...a), [method, args]);
    await page.evaluate(() => { window.openply.review.ctl.source.analysePosition = (fen, depth) => window.fakeAnalyse(fen, depth); });
    await call('startReview');
    await page.locator('.app[data-screen=review]').waitFor();
    for (const uci of ['d2d4', 'd7d5', 'c2c4', 'e7e6', 'b1c3', 'g8f6']) await call('exploreMove', uci);
    const moves = page.locator('#coach .vd-moves button');
    const now = page.locator('#coach .vd-moves [aria-current]');
    const on = text => page.waitForFunction(t => document.querySelector('#coach .vd-moves [aria-current]')?.textContent.endsWith(t), text);
    assert.equal(await moves.count(), 7);
    await on('Nf6');

    await page.locator('#coach [data-action=toggleVariationLines]').click();
    const lines = page.locator('#coach .vd-lines li');
    await lines.nth(1).locator('button').first().waitFor();
    assert.equal(await lines.count(), 2);
    if (shots) await page.screenshot({ path: `${shots}/variation-${name}.png` });

    const place = () => page.evaluate(() => ['#coach', '#coach .variation-dock', '#coach .vd-lines', '#coach .coach-actions'].map(s => {
      const r = document.querySelector(s).getBoundingClientRect();
      return [s, Math.round(r.top), Math.round(r.bottom)].join(' ');
    }));
    const first = await place();
    const inside = await page.evaluate(() => {
      const card = document.querySelector('#coach .coach-card').getBoundingClientRect();
      const row = document.querySelector('#coach .coach-actions').getBoundingClientRect();
      return row.height > 20 && row.bottom <= card.bottom + 1;
    });
    assert.ok(inside, `${name}: the card's buttons are cut off`);
    const linesVisible = await page.evaluate(() => {
      const body = document.querySelector('#coach .coach-body').getBoundingClientRect();
      const card = document.querySelector('#coach .coach-card').getBoundingClientRect();
      return [...document.querySelectorAll('#coach .vd-lines li')].map(el => {
        const r = el.getBoundingClientRect();
        const box = el.closest('.coach-body') ? body : card;
        return Math.max(0, Math.round(Math.min(r.bottom, box.bottom) - Math.max(r.top, box.top))) >= Math.round(r.height);
      });
    });
    assert.deepEqual(linesVisible, [true, true], `${name}: both engine lines must be completely visible`);
    // Keyboard Enter on dock move, Undo, and Engine lines must keep focus inside the card.
    await page.locator('#coach .vd-moves button').nth(2).focus();
    await page.keyboard.press('Enter');
    await on('d5');
    assert.equal(await page.evaluate(() => document.activeElement?.dataset?.action), 'exploreStep', `${name}: focus left move button`);
    await page.locator('#coach [data-action=exploreUndo]').focus();
    await page.keyboard.press('Enter');
    await on('d4');
    assert.equal(await page.evaluate(() => document.activeElement?.dataset?.action), 'exploreUndo', `${name}: focus left undo button`);
    await page.locator('#coach [data-action=toggleVariationLines]').focus();
    await page.keyboard.press('Enter');
    assert.equal(await page.evaluate(() => document.activeElement?.dataset?.action), 'toggleVariationLines', `${name}: focus left engine lines button`);
    await page.keyboard.press('Enter');
    await lines.nth(1).locator('button').first().waitFor();
    await lines.nth(1).locator('button').first().focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.activeElement?.matches('#coach .vd-moves [aria-current]'));
    for (const uci of ['d7d5', 'c2c4', 'e7e6', 'b1c3', 'g8f6']) {
      if (uci === 'd7d5') await call('exploreStep', 1);
      await call('exploreMove', uci);
    }
    await on('Nf6');
    await page.evaluate(() => document.activeElement?.blur());
    for (const san of ['Nc3', 'e6', 'c4']) {
      await page.keyboard.press('ArrowLeft');
      await on(san);
      assert.deepEqual(await place(), first, `${name}: stepping to ${san} moves the card`);
    }
    assert.equal(await moves.count(), 7, `${name}: the moves stay`);
    const visible = await now.evaluate(el => {
      const a = el.getBoundingClientRect();
      const b = el.parentElement.getBoundingClientRect();
      return a.left >= b.left && a.right <= b.right;
    });
    assert.ok(visible, `${name}: the current move is in view`);
    await page.keyboard.press('ArrowRight');
    await on('e6');
    assert.equal(await page.evaluate(() => window.openply.review.ctl.store.state.ply), 0);

    // Another move from here replaces what came after.
    await call('exploreMove', 'g1f3');
    await on('Nf3');
    assert.equal(await moves.count(), 6);

    // A click on an engine line plays it up to that move.
    await lines.nth(1).locator('button').nth(1).waitFor();
    await lines.nth(1).locator('button').nth(1).click();
    assert.equal(await moves.count(), 8);
    await moves.first().click();
    assert.equal(await now.getAttribute('data-index'), '0');

    await page.locator('#coach [data-action=toggleVariationLines]').click();
    assert.equal(await lines.count(), 0);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !window.openply.review.ctl.store.state.explore);
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.ok(wide <= 0, `${name}: the page scrolls sideways`);
    assert.deepEqual(errors, []);
  } catch (error) {
    error.message = `${name}: ${error.message}`;
    throw error;
  } finally {
    if (!errors.length) await page.close().catch(() => {});
  }
}

try {
  await Promise.all([[1600, 900], [1280, 800], [420, 800], [390, 750]].map(check));
  console.log('Variation steps, other moves and engine lines passed.');
} catch (error) {
  await saveFailure(browser, error).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await server.close();
}
