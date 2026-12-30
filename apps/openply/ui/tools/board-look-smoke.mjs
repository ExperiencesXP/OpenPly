// Run from the UI directory after npm run build.
// Board colours and pieces reach every board and shared images at once and survive a reload, and
// each move sounds once. SHOTS=<folder> also saves pictures.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const BLUE = 'rgb(80, 113, 143)';
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function open(viewport) {
  const page = await browser.newPage({ viewport });
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  page.setDefaultTimeout(30_000);
  // Counts the sounds by the first pitch of each note.
  await page.addInitScript(() => {
    window.notes = [];
    const start = OscillatorNode.prototype.start;
    OscillatorNode.prototype.start = function (...args) { window.notes.push(this.type); return start.apply(this, args); };
  });
  return page;
}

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

async function shot(page, name) {
  if (!process.env.SHOTS) return;
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
    await page.waitForFunction((value) => document.documentElement.dataset.theme === value, theme);
    await settle(page);
    await page.screenshot({ path: `${process.env.SHOTS}/look-${name}-${page.viewportSize().width}-${theme}.png` });
  }
}

/** The dark square colour and the knight every visible board under `host` really uses. */
const lookOf = (page, host) => page.evaluate((selector) => {
  const board = [...document.querySelectorAll(selector)].flatMap((el) => [...el.querySelectorAll('cg-board')]).find((el) => el.getClientRects().length);
  const piece = board?.querySelector('piece');
  return board && { squares: decodeURIComponent(getComputedStyle(board).backgroundImage), piece: getComputedStyle(piece).backgroundImage };
}, host);

async function assertLook(page, host) {
  await page.locator(host).filter({ visible: true }).locator('cg-board piece').first().waitFor();
  const look = await lookOf(page, host);
  assert.ok(look.squares.includes('#50718f'), `${host} has the blue squares`);
  assert.ok(!look.piece.includes('data:') && /\/[wb][PNBRQK]-[\w-]+\.svg/.test(look.piece), `${host} has the chosen pieces: ${look.piece.slice(0, 80)}`);
}

async function looks() {
  const page = await open({ width: 1280, height: 800 });
  await page.goto(`${base}?games=3#/review/game-1`);
  await page.locator('#board cg-board piece').first().waitFor();
  const before = await lookOf(page, '#board');
  assert.ok(before.squares.includes('#769656') && before.piece.includes('data:image/svg'), 'The present look is the default');
  await page.evaluate(() => window.openply.review.ctl.goto(6));
  await page.locator('[data-action="pinBoard"]:visible').first().click();
  await page.locator('#pinnedBoard cg-board').waitFor();

  await page.locator('[data-action="openSettings"]:visible').first().click();
  await page.locator('.drawer input[data-value="brown"]').focus();
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => document.querySelector('.drawer input[data-value="blue"]')?.checked);
  assert.equal(await page.evaluate(() => document.activeElement?.dataset.value), 'blue', 'The keyboard focus stays');
  await page.locator('.drawer input[data-value="celtic"]').click();
  for (const host of ['#board', '#pinnedBoard', '.drawer .look-preview']) await assertLook(page, host);
  await shot(page, 'drawer');

  // The volume keeps the focus while the drawer is rebuilt, and is stored as a number.
  await page.locator('#soundVolume_drawer').focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.evaluate(() => window.openply.review.store.state.settings.sound_volume), 60);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'soundVolume_drawer');
  await page.keyboard.press('Escape');

  const ply = await page.evaluate(() => {
    const { ctl, store } = window.openply.review;
    const at = store.state.bundle.analysis.plies.find((p) => p.class === 'blunder' && p.best_uci !== p.uci).ply;
    ctl.goto(at);
    return at;
  });
  await page.waitForFunction((at) => window.openply.review.store.state.ply === at, ply);
  await shot(page, 'review');
  await page.locator('#reviewTools details.tools-more > summary').click();
  await page.locator('#reviewTools [data-action="shareImage"]:enabled').click();
  const image = page.locator('#shareImage[open] .share-preview');
  await image.waitFor();
  const corner = await image.evaluate(async (img) => {
    await img.decode();
    const canvas = document.createElement('canvas');
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext('2d');
    ctx.drawImage(img, 0, 0);
    // Just inside the bottom left square, which is dark for either side.
    return `rgb(${[...ctx.getImageData(43, img.naturalHeight - 43, 1, 1).data].slice(0, 3).join(', ')})`;
  });
  assert.equal(corner, BLUE, 'The shared image has the board colours');
  await shot(page, 'share');
  await page.keyboard.press('Escape');

  await page.reload();
  await assertLook(page, '#board');
  await page.goto(`${base}?games=3#/analysis`);
  await assertLook(page, '#anBoard');
  await shot(page, 'analysis');
  await page.locator('[data-an="editBoard"]:visible').click();
  await assertLook(page, '#beBoard');
  const palette = await page.locator('.be-piece piece').first().evaluate((el) => getComputedStyle(el).backgroundImage);
  assert.ok(!palette.includes('data:'), 'The pieces to place match the board');
  await shot(page, 'editor');
  await page.keyboard.press('Escape');

  for (const [route, start] of [
    ['train/puzzles'], ['train/clock'], ['train/calculation'],
    ['train/today', '.training-today .btn-primary'], ['train/practice', '[data-action="lesson"]'],
  ]) {
    await page.goto(`${base}?games=3#/${route}`);
    if (start) await page.locator(start).first().click();
    await assertLook(page, '.practice-board, .calc-board, .clock-board, .puzzle-board-box');
  }
  await page.goto(`${base}?games=3#/insights`);
  await page.locator('.mini-board cg-board piece').first().waitFor({ state: 'attached' });
  assert.ok(await page.locator('.mini-board cg-board').evaluateAll((boards) =>
    boards.every((el) => decodeURIComponent(getComputedStyle(el).backgroundImage).includes('#50718f'))), 'Small boards follow');
  assert.deepEqual(page.errors, []);
  await page.close();
}

async function sounds() {
  const page = await open({ width: 1280, height: 800 });
  const notes = () => page.evaluate(() => window.notes.splice(0).length);
  await page.goto(`${base}?games=3#/review/game-1`);
  await page.locator('#board cg-board piece').first().waitFor();
  const waitPly = async (target) => {
    await page.waitForFunction((want) => window.openply.review.store.state.ply === want, target);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  };
  const step = async () => {
    const before = await page.evaluate(() => window.openply.review.store.state.ply);
    await page.evaluate(() => window.openply.review.ctl.next());
    await waitPly(before + 1);
  };
  await page.evaluate(() => window.openply.review.ctl.goto(0));
  await waitPly(0);
  await step();
  assert.equal(await notes(), 0, 'Off by default');

  await page.locator('[data-action="openSettings"]:visible').first().click();
  await page.locator('.drawer [data-key="move_sounds"]').click();
  assert.equal(await notes(), 1, 'Turning it on plays an example');
  await page.keyboard.press('Escape');
  await page.locator('.settings-host:not(.is-open)').waitFor({ state: 'attached' });
  await page.locator('.drawer').waitFor({ state: 'detached' });
  await step();
  assert.equal(await notes(), 1, 'One sound for one move, with other boards open behind');
  const beforeBack = await page.evaluate(() => window.openply.review.store.state.ply);
  await page.evaluate(() => window.openply.review.ctl.prev());
  await waitPly(beforeBack - 1);
  assert.equal(await notes(), 0, 'A step back is silent');
  await page.locator('#board').click({ position: { x: 5, y: 5 } });
  await page.evaluate(() => window.openply.review.ctl.goto(0));
  await waitPly(0);
  // Wait past BURST_MS (150ms) in src/logic/sounds.ts so the burst test begins with a clean window.
  await page.waitForTimeout(200);
  const totalPlies = await page.evaluate(() => window.openply.review.store.state.bundle.game.moves.length);
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press('ArrowRight');
    // Intentional timed interval: presses must arrive faster than BURST_MS (150ms) in src/logic/sounds.ts
    // to verify held-key sound throttling.
    await page.waitForTimeout(20);
  }
  await waitPly(Math.min(12, totalPlies));
  assert.ok((await notes()) <= 2, 'Holding the key gives one sound (a capture has two notes)');

  // A move of one's own on the analysis board: 1. e4 by click.
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('#view-analysis:not([hidden]) #anBoard cg-board piece').first().waitFor();
  await page.waitForFunction(() => (document.querySelector('#anFen')?.value ?? '').length > 0);
  await settle(page);
  // Wait past BURST_MS (150ms) in src/logic/sounds.ts after the burst test so a hand move is not throttled.
  await page.waitForTimeout(200);
  await notes();
  const box = await page.locator('#anBoard cg-board').boundingBox();
  for (const row of [6, 4]) await page.mouse.click(box.x + box.width * 4.5 / 8, box.y + box.height * (row + 0.5) / 8);
  await page.locator('.an-move.is-current', { hasText: 'e4' }).waitFor();
  await settle(page);
  assert.equal(await notes(), 1, 'A move by hand sounds once');
  assert.deepEqual(page.errors, []);
  await page.close();
}

async function settings(viewport) {
  const page = await open(viewport);
  await page.goto(`${base}?games=3#/settings?section=review`);
  await page.locator('#set-review .look-preview').waitFor();
  await page.locator('#set-review input[data-value="purple"]').click();
  await page.locator('#set-review input[data-value="chessnut"]').click();
  await page.waitForFunction(() => {
    const purple = document.querySelector('#set-review input[data-value="purple"]')?.checked;
    const chessnut = document.querySelector('#set-review input[data-value="chessnut"]')?.checked;
    const board = document.querySelector('#set-review .look-preview cg-board');
    const piece = board?.querySelector('piece');
    const pieceImage = piece ? getComputedStyle(piece).backgroundImage : '';
    return purple && chessnut &&
      board && decodeURIComponent(getComputedStyle(board).backgroundImage).includes('#8470a6') &&
      !pieceImage.includes('data:') && /\/[wb][PNBRQK]-[\w-]+\.svg/.test(pieceImage);
  });
  const squares = (await lookOf(page, '#set-review .look-preview')).squares;
  assert.ok(squares.includes('#8470a6'), 'The preview follows the choice');
  // The volume is a tab stop with a name, and nothing is wider than the window.
  assert.equal(await page.getByRole('slider', { name: 'Volume' }).count(), 1);
  const over = await page.evaluate(() => {
    const card = document.querySelector('#set-review').getBoundingClientRect();
    return [...document.querySelectorAll('#set-review .look-picks label, #set-review .look-preview, #set-review .voice-range')]
      .filter((el) => el.getBoundingClientRect().right > Math.min(card.right, innerWidth) + 1).map((el) => el.textContent.trim());
  });
  assert.deepEqual(over, [], 'Everything fits');
  await page.locator('#set-review .look-picks').first().scrollIntoViewIfNeeded();
  await shot(page, 'settings');
  assert.deepEqual(page.errors, []);
  await page.close();
}

try {
  browser = await launch();
  await Promise.all([looks(), sounds(), ...[[1280, 800], [390, 844], [360, 640]].map(([width, height]) => settings({ width, height }))]);
  console.log('Board look: colours and pieces on every board and in images, sounds once per move');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
