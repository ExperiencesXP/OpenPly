// Calculation drills: the board stays locked, and with Premove switched on, both sides can queue
// chess.com-style premoves with persistent from/to highlights, ordered step numbers, peek,
// right-click/Escape cancel, Backspace/Z take-back, promotion, two-way typing sync, and scoring.
// Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
const shots = process.env.SHOTS;
let browser;

async function squareCenter(page, square, orientation) {
  await page.locator('.calc-board').evaluate((el) => el.scrollIntoView({ block: 'center' }));
  // A new drill redraws the board: measure once the current element keeps its place for two frames.
  const box = await page.evaluate(async () => {
    const frame = () => new Promise((r) => requestAnimationFrame(r));
    const measure = () => {
      const r = document.querySelector('.calc-board cg-board')?.getBoundingClientRect();
      return r?.width ? { x: r.x, y: r.y, width: r.width, height: r.height } : null;
    };
    for (let attempt = 0; attempt < 120; attempt += 1) {
      const before = measure();
      await frame();
      await frame();
      const after = measure();
      if (before && JSON.stringify(before) === JSON.stringify(after)) return after;
    }
    return null;
  });
  assert.ok(box, 'the board settles');
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  const col = orientation === 'w' ? file : 7 - file;
  const row = orientation === 'w' ? 7 - rank : rank;
  return [
    box.x + (col + 0.5) * box.width / 8,
    box.y + (row + 0.5) * box.height / 8,
  ];
}

async function clickMove(page, from, to, orientation) {
  await page.mouse.click(...await squareCenter(page, from, orientation));
  await page.mouse.click(...await squareCenter(page, to, orientation));
}

async function dragMove(page, from, to, orientation) {
  const [x1, y1] = await squareCenter(page, from, orientation);
  const [x2, y2] = await squareCenter(page, to, orientation);
  await page.mouse.move(x1, y1);
  await page.mouse.down();
  await page.mouse.move(x2, y2, { steps: 6 });
  await page.mouse.up();
}

async function readMarks(page) {
  return page.evaluate(async () => {
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const board = document.querySelector('.calc-board');
    const squares = [...board.querySelectorAll('cg-board square')].filter((el) => el.style.display !== 'none' && getComputedStyle(el).display !== 'none');
    const fromCount = squares.filter((el) => el.classList.contains('calc-premove-from')).length;
    const toCount = squares.filter((el) => el.classList.contains('calc-premove-to')).length;
    const lastMoveCount = squares.filter((el) => el.classList.contains('last-move')).length
      + board.querySelectorAll('.op-last-move').length;
    const badges = Object.fromEntries(
      [...board.querySelectorAll('.calc-premove-badge')].map((el) => [el.dataset.square, el.dataset.steps]),
    );
    const live = document.querySelector('[data-role="premove-status"]')?.textContent ?? '';
    return { fromCount, toCount, lastMoveCount, badges, live };
  });
}

async function run(locale, viewport) {
  const context = await browser.newContext({ viewport, reducedMotion: 'reduce', locale });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  // Enable move sounds and spy on WebAudio / HTMLAudioElement to prove premoves play zero sounds.
  await context.addInitScript(() => {
    window.__premoveAudioCount = 0;
    const AC = window.AudioContext || window.webkitAudioContext;
    if (AC) {
      const origOsc = AC.prototype.createOscillator;
      AC.prototype.createOscillator = function (...args) {
        window.__premoveAudioCount += 1;
        return origOsc.apply(this, args);
      };
    }
    const origPlay = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (...args) {
      window.__premoveAudioCount += 1;
      return origPlay.apply(this, args);
    };
    try {
      const key = 'openply.preview.settings.v2';
      const cur = JSON.parse(localStorage.getItem(key) || '{}');
      localStorage.setItem(key, JSON.stringify({ ...cur, move_sounds: true }));
    } catch {}
  });
  await page.goto(`${base}?games=3&locale=${locale}#/train/calculation`);
  const input = page.locator('#calcVariationInput');
  const premove = page.locator('[data-action="premove"]');
  const written = (text) => page.waitForFunction((want) => document.querySelector('#calcVariationInput').value === want, text);
  await page.locator('.calc-board cg-board').waitFor();

  // 1. Default OFF: board is strictly locked and ignores moves.
  assert.equal(await premove.getAttribute('aria-pressed'), 'false', 'off by default');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-premove'), 'false');
  await clickMove(page, 'g8', 'f6', 'b');
  assert.equal(await input.inputValue(), '', 'locked pieces do not move');

  // 2. Switch ON: board stays locked while planning premoves; drill prompt does not contradict it.
  await premove.click();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true', 'board remains locked');
  assert.equal(await page.locator('.calc-board').getAttribute('data-premove'), 'true');
  assert.equal(await page.locator('.calc-lock-badge').getAttribute('data-locked'), 'true');
  const promptText = (await page.locator('.trainer-meta p').textContent()) ?? '';
  assert.doesNotMatch(promptText.toLowerCase(), /without moving|ohne.*figuren zu|sin mover las piezas/);

  // 3. Queue premoves for both sides (click-click and drag): every from/to square stays marked,
  //    ordered numbers appear on target squares, no yellow last-move highlight, live region updates.
  await clickMove(page, 'g8', 'f6', 'b');
  await page.waitForFunction(() => /^\d+\.\.\. Nf6$/.test(document.querySelector('#calcVariationInput').value));
  const line = await input.inputValue();
  const next = `${Number.parseInt(line, 10) + 1}.`;
  let marks = await readMarks(page);
  assert.equal(marks.lastMoveCount, 0, 'no last-move highlight on premove');
  assert.equal(marks.fromCount, 1);
  assert.equal(marks.toCount, 1);
  assert.deepEqual(marks.badges, { f6: '1' });
  assert.ok(marks.live.includes('Nf6'), `live region announced Nf6: "${marks.live}"`);

  await dragMove(page, 'd2', 'd3', 'b');
  await written(`${line} ${next} d3`);
  marks = await readMarks(page);
  assert.equal(marks.lastMoveCount, 0, 'no last-move highlight after second premove');
  assert.equal(marks.fromCount, 2, 'both premove origin squares stay marked');
  assert.equal(marks.toCount, 2, 'both premove target squares stay marked');
  assert.deepEqual(marks.badges, { f6: '1', d3: '2' });
  assert.ok(marks.live.includes('d3'), `live region announced d3: "${marks.live}"`);

  if (shots) await page.screenshot({ path: join(shots, `premove-${locale}-${viewport.width}.png`) });

  // 4. Peek original locked position (press & hold, including pointer release outside button and keyboard V).
  const peek = page.locator('[data-action="peek"]');
  await peek.dispatchEvent('pointerdown', { button: 0, pointerId: 1 });
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'true');
  marks = await readMarks(page);
  assert.equal(marks.fromCount, 0, 'peek hides premove highlights');
  assert.deepEqual(marks.badges, {}, 'peek hides step badges');
  assert.equal(await input.inputValue(), `${line} ${next} d3`, 'peek keeps line');
  // Releasing pointer anywhere on the window (even dragged off Original) ends peek cleanly.
  await page.evaluate(() => window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true })));
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'false');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { f6: '1', d3: '2' }, 'releasing peek restores badges');

  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.down('v');
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'true');
  await page.keyboard.up('v');
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'false');

  // 5. Take back via button and via Backspace (without stealing keys from the textarea).
  await page.locator('[data-action="take-back"]').click();
  await written(line);
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { f6: '1' });
  assert.ok(marks.live.includes('d3'), `live region announced take-back: "${marks.live}"`);

  await clickMove(page, 'b1', 'c3', 'b');
  await written(`${line} ${next} Nc3`);
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('Backspace');
  await written(line);

  // Textarea keeps its own Backspace and Escape keys.
  await input.focus();
  await page.keyboard.press('Escape');
  assert.equal(await input.inputValue(), line, 'Escape inside textarea does not clear premoves');

  // 6. Two-way typing sync (including illegal tail trimmed when continuing on the board).
  await input.fill(`${line} ${next} d3 Qa1xx`);
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { f6: '1', d3: '2' }, 'typing updates board premove badges');
  await clickMove(page, 'g7', 'g6', 'b');
  await written(`${line} ${next} d3 g6`);
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { f6: '1', d3: '2', g6: '3' });

  // 7. Right-click on the board cancels all premoves and returns to the drill position.
  const [cx, cy] = await squareCenter(page, 'e4', 'b');
  await page.mouse.click(cx, cy, { button: 'right' });
  await written('');
  marks = await readMarks(page);
  assert.equal(marks.fromCount, 0);
  assert.equal(marks.toCount, 0);
  assert.deepEqual(marks.badges, {});
  assert.ok(marks.live.length > 0, 'live region announced cancellation');

  // 8. Repeated target squares combine legibly, and promotion offers the piece chooser.
  await page.locator('[data-action="pick-drill"]').selectOption('curated:calc-back-rank-deflection');
  await input.fill('1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { d8: '1,2', e8: '3,4,5' }, 'repeated squares combine step numbers');
  assert.equal(marks.fromCount, 5);
  assert.equal(marks.toCount, 2);

  // Keyboard Escape outside textarea clears all premoves.
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('Escape');
  await written('');
  assert.deepEqual((await readMarks(page)).badges, {});

  // Promotion chooser on Lucena drill (1K1k4/1P6/8/8/8/8/r7/4R3 w - - 0 1).
  await page.locator('[data-action="pick-drill"]').selectOption('curated:calc-lucena-bridge');
  await clickMove(page, 'e1', 'd1', 'w');
  await written('1. Rd1+');
  await clickMove(page, 'd8', 'e7', 'w');
  await written('1. Rd1+ Ke7');
  await clickMove(page, 'b8', 'c7', 'w');
  await written('1. Rd1+ Ke7 2. Kc7');
  await clickMove(page, 'e7', 'f6', 'w');
  await written('1. Rd1+ Ke7 2. Kc7 Kf6');
  await clickMove(page, 'b7', 'b8', 'w');
  const promo = page.locator('.calc-board .puzzle-promo-card[role="dialog"]');
  await promo.waitFor();
  // Right-click on the promotion overlay cancels only the promotion picker, preserving earlier premoves.
  const [px, py] = await squareCenter(page, 'e4', 'w');
  await page.mouse.click(px, py, { button: 'right' });
  await promo.waitFor({ state: 'detached' });
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6', 'right-click during promotion preserves earlier premoves');
  // Escape cancels only the promotion picker, keeping earlier premoves.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await page.keyboard.press('Escape');
  await promo.waitFor({ state: 'detached' });
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6', 'cancelling promotion preserves earlier premoves');
  // Typing a legal move while promotion is open closes the picker without stealing focus from the textarea.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await input.focus();
  await input.fill('1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=Q');
  await promo.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'calcVariationInput', 'closing promotion via typing keeps textarea focus');
  await page.locator('[data-action="take-back"]').click();
  await written('1. Rd1+ Ke7 2. Kc7 Kf6');
  // Choose underpromotion to Knight to verify piece choice works.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await promo.locator('[data-puzzle-promo="n"]').click();
  await written('1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=N');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { d1: '1', e7: '2', c7: '3', f6: '4', b8: '5' });
  assert.equal(await page.evaluate(() => window.__premoveAudioCount), 0, 'zero sounds played while queueing/cancelling premoves');

  // 9. Switch OFF returns to locked board without premove marks while keeping the typed line.
  await premove.click();
  assert.equal(await premove.getAttribute('aria-pressed'), 'false');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-premove'), 'false');
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=N', 'turning premove off keeps typed text');
  assert.deepEqual((await readMarks(page)).badges, {}, 'no premove badges when off');

  // Switch back ON restores marks, then score & verify persistence across retry and reload.
  await premove.click();
  assert.deepEqual((await readMarks(page)).badges, { d1: '1', e7: '2', c7: '3', f6: '4', b8: '5' });
  await page.locator('[data-action="submit"]').click();
  await page.locator('.calc-replay-bar').waitFor();
  assert.equal(await premove.count(), 0, 'no premoves on a scored line');
  await page.locator('[data-action="retry"]').click();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true');
  await page.reload();
  await premove.waitFor();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true', 'the choice is remembered');
  await premove.click();
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.deepEqual(errors, []);
  await context.close();
}

try {
  browser = await launch();
  if (shots) await mkdir(shots, { recursive: true });
  await Promise.all([run('en', { width: 1280, height: 800 }), run('de', { width: 390, height: 844 })]);
  console.log('Premoves in calculation drills queue for both sides, mark every square, cancel on right-click, promote, sync and score.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
