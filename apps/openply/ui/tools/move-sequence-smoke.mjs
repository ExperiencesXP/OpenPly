// Calculation drills: Move sequence (off by default, legacy preference carry-over, ordered step
// marks, right-click arrows/highlights that survive sequence edits/peek/redraws, button/keyboard
// clear, promotion chooser), plus automatic graded playback with Move grades toggle after scoring.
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

async function rightClickSquare(page, square, orientation, modifiers = {}) {
  const [x, y] = await squareCenter(page, square, orientation);
  if (modifiers.shift) await page.keyboard.down('Shift');
  await page.mouse.click(x, y, { button: 'right' });
  if (modifiers.shift) await page.keyboard.up('Shift');
}

async function rightDragArrow(page, from, to, orientation, modifiers = {}) {
  const [x1, y1] = await squareCenter(page, from, orientation);
  const [x2, y2] = await squareCenter(page, to, orientation);
  if (modifiers.shift) await page.keyboard.down('Shift');
  await page.mouse.move(x1, y1);
  await page.mouse.down({ button: 'right' });
  await page.mouse.move(x2, y2, { steps: 6 });
  await page.mouse.up({ button: 'right' });
  if (modifiers.shift) await page.keyboard.up('Shift');
}

async function readOverlay(page) {
  return page.evaluate(async () => {
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const board = document.querySelector('.calc-board');
    const arrowPaths = [...board.querySelectorAll('.op-board-arrows path')].map((p) => p.getAttribute('fill'));
    const circles = board.querySelectorAll('.op-board-arrows circle').length;
    const markRects = [...board.querySelectorAll('.op-board-marks rect:not(.op-last-move)')].map((r) => r.getAttribute('fill'));
    return { arrows: arrowPaths.length, arrowColors: arrowPaths, marks: markRects.length + circles, markColors: markRects };
  });
}

async function readMarks(page) {
  return page.evaluate(async () => {
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const board = document.querySelector('.calc-board');
    const squares = [...board.querySelectorAll('cg-board square')].filter((el) => el.style.display !== 'none' && getComputedStyle(el).display !== 'none');
    const fromCount = squares.filter((el) => el.classList.contains('calc-sequence-from')).length;
    const toCount = squares.filter((el) => el.classList.contains('calc-sequence-to')).length;
    const lastMoveCount = squares.filter((el) => el.classList.contains('last-move')).length
      + board.querySelectorAll('.op-last-move').length;
    const badges = Object.fromEntries(
      [...board.querySelectorAll('.calc-sequence-badge')].map((el) => [el.dataset.square, el.dataset.steps]),
    );
    const gradeBadges = board.querySelectorAll('.board-badge svg').length;
    const live = document.querySelector('[data-role="sequence-status"]')?.textContent ?? '';
    return { fromCount, toCount, lastMoveCount, badges, gradeBadges, live };
  });
}

async function checkLegacyCarryOver() {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce', locale: 'en' });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await context.addInitScript(() => {
    localStorage.setItem('openply.calculation.premove', 'on');
  });
  await page.goto(`${base}?games=3&locale=en#/train/calculation`);
  const seqBtn = page.locator('[data-action="move-sequence"]');
  await seqBtn.waitFor();
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'true', 'carried over legacy premove=on preference');
  const keys = await page.evaluate(() => ({
    next: localStorage.getItem('openply.calculation.moveSequence'),
    legacy: localStorage.getItem('openply.calculation.premove'),
  }));
  assert.deepEqual(keys, { next: 'on', legacy: null }, 'migrated to new key and removed legacy key');
  assert.deepEqual(errors, []);
  await context.close();
}

async function run(locale, viewport) {
  const context = await browser.newContext({ viewport, reducedMotion: 'reduce', locale });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  // Enable move sounds and spy on WebAudio / HTMLAudioElement to prove move sequence plays zero sounds.
  await context.addInitScript(() => {
    window.__sequenceAudioCount = 0;
    const AC = window.AudioContext || window.webkitAudioContext;
    if (AC) {
      const origOsc = AC.prototype.createOscillator;
      AC.prototype.createOscillator = function (...args) {
        window.__sequenceAudioCount += 1;
        return origOsc.apply(this, args);
      };
    }
    const origPlay = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (...args) {
      window.__sequenceAudioCount += 1;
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
  const seqBtn = page.locator('[data-action="move-sequence"]');
  const written = (text) => page.waitForFunction((want) => document.querySelector('#calcVariationInput').value === want, text);
  await page.locator('.calc-board cg-board').waitFor();

  // 1. Default OFF: board is strictly locked, ignores moves, has no grade badge, and allows right-click drawing.
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'false', 'off by default');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-sequence'), 'false');
  assert.equal((await readMarks(page)).gradeBadges, 0, 'no move-grade badge before scoring');
  await clickMove(page, 'g8', 'f6', 'b');
  assert.equal(await input.inputValue(), '', 'locked pieces do not move');

  await rightClickSquare(page, 'e4', 'b');
  await rightDragArrow(page, 'g8', 'f6', 'b');
  let overlay = await readOverlay(page);
  assert.equal(overlay.marks, 1, 'locked board allows right-click square mark when Move sequence is off');
  assert.equal(overlay.arrows, 1, 'locked board allows right-drag arrow when Move sequence is off');

  // 2. Switch ON: board stays locked while entering a move sequence; drill prompt does not contradict it.
  await seqBtn.click();
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true', 'board remains locked');
  assert.equal(await page.locator('.calc-board').getAttribute('data-sequence'), 'true');
  assert.equal(await page.locator('.calc-lock-badge').getAttribute('data-locked'), 'true');
  const promptText = (await page.locator('.trainer-meta p').textContent()) ?? '';
  assert.doesNotMatch(promptText.toLowerCase(), /without moving|ohne.*figuren zu|sin mover las piezas/);

  // 3. Enter move sequence for both sides (click-click and drag): every from/to square stays marked,
  //    ordered numbers appear on target squares, no yellow last-move highlight, no grade badge, live region updates.
  await clickMove(page, 'g8', 'f6', 'b');
  await page.waitForFunction(() => /^\d+\.\.\. Nf6$/.test(document.querySelector('#calcVariationInput').value));
  const line = await input.inputValue();
  const next = `${Number.parseInt(line, 10) + 1}.`;
  let marks = await readMarks(page);
  assert.equal(marks.lastMoveCount, 0, 'no last-move highlight on sequence move');
  assert.equal(marks.gradeBadges, 0, 'no grade badge while entering sequence');
  assert.equal(marks.fromCount, 1);
  assert.equal(marks.toCount, 1);
  assert.deepEqual(marks.badges, { f6: '1' });
  assert.ok(marks.live.includes('Nf6'), `live region announced Nf6: "${marks.live}"`);

  await dragMove(page, 'd2', 'd3', 'b');
  await written(`${line} ${next} d3`);
  marks = await readMarks(page);
  assert.equal(marks.lastMoveCount, 0, 'no last-move highlight after second sequence move');
  assert.equal(marks.fromCount, 2, 'both sequence origin squares stay marked');
  assert.equal(marks.toCount, 2, 'both sequence target squares stay marked');
  assert.deepEqual(marks.badges, { f6: '1', d3: '2' });
  assert.ok(marks.live.includes('d3'), `live region announced d3: "${marks.live}"`);

  // 4. Right-click mark & right-drag arrow while entering a sequence:
  //    must NOT cancel the sequence, must support modifiers, and must survive adding/taking back moves, peek, and redraws.
  await rightClickSquare(page, 'e5', 'b');
  await rightDragArrow(page, 'f6', 'e4', 'b');
  await rightDragArrow(page, 'd3', 'd4', 'b', { shift: true });
  assert.equal(await input.inputValue(), `${line} ${next} d3`, 'right-click and right-drag keep the move sequence');
  overlay = await readOverlay(page);
  assert.equal(overlay.marks, 1, 'right-click drew a square mark');
  assert.equal(overlay.arrows, 2, 'right-drag drew both orange and Shift-green arrows');
  assert.ok(overlay.arrowColors.includes('#81b64c'), 'Shift+right-drag drew green arrow');

  if (shots) await page.screenshot({ path: join(shots, `sequence-arrows-${locale}-${viewport.width}.png`) });

  // Adding a move keeps drawings.
  await clickMove(page, 'g7', 'g6', 'b');
  await written(`${line} ${next} d3 g6`);
  overlay = await readOverlay(page);
  assert.equal(overlay.marks, 1, 'adding a move preserves square mark');
  assert.equal(overlay.arrows, 2, 'adding a move preserves arrows');

  // Taking back a move keeps drawings.
  await page.locator('[data-action="take-back"]').click();
  await written(`${line} ${next} d3`);
  overlay = await readOverlay(page);
  assert.equal(overlay.marks, 1, 'take back preserves square mark');
  assert.equal(overlay.arrows, 2, 'take back preserves arrows');

  // Toggle-removing an arrow and a mark works by repeating the gesture.
  await rightDragArrow(page, 'd3', 'd4', 'b', { shift: true });
  overlay = await readOverlay(page);
  assert.equal(overlay.arrows, 1, 'repeating right-drag removes the arrow');

  // 5. Peek original locked position (press & hold, window pointerup, and keyboard V) keeps drawings too.
  const peek = page.locator('[data-action="peek"]');
  await peek.dispatchEvent('pointerdown', { button: 0, pointerId: 1 });
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'true');
  marks = await readMarks(page);
  assert.equal(marks.fromCount, 0, 'peek hides sequence highlights');
  assert.deepEqual(marks.badges, {}, 'peek hides step badges');
  assert.equal(await input.inputValue(), `${line} ${next} d3`, 'peek keeps line');
  overlay = await readOverlay(page);
  assert.equal(overlay.arrows, 1, 'peek preserves arrows');
  assert.equal(overlay.marks, 1, 'peek preserves square mark');
  await page.evaluate(() => window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true })));
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'false');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { f6: '1', d3: '2' }, 'releasing peek restores badges');
  overlay = await readOverlay(page);
  assert.equal(overlay.arrows, 1, 'releasing peek preserves arrows');

  // Redraw (viewport resize) preserves drawings.
  await page.setViewportSize({ width: viewport.width + 20, height: viewport.height });
  await page.setViewportSize(viewport);
  overlay = await readOverlay(page);
  assert.equal(overlay.arrows, 1, 'redraw preserves arrows');
  assert.equal(overlay.marks, 1, 'redraw preserves marks');

  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.down('v');
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'true');
  await page.keyboard.up('v');
  assert.equal(await page.locator('.calc-board').getAttribute('data-peeking'), 'false');

  // 6. Take back via button and via Backspace (without stealing keys from the textarea).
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

  // Textarea keeps its own Escape key.
  await input.focus();
  await page.keyboard.press('Escape');
  assert.equal(await input.inputValue(), line, 'Escape inside textarea does not clear sequence');

  // Clear button clears the sequence and announces it.
  await page.locator('[data-action="clear"]').click();
  await written('');
  marks = await readMarks(page);
  assert.equal(marks.fromCount, 0);
  assert.equal(marks.toCount, 0);
  assert.deepEqual(marks.badges, {});
  assert.ok(marks.live.length > 0, 'live region announced clearing');

  // 7. Changing drills clears drawings; repeated target squares combine legibly.
  await page.locator('[data-action="pick-drill"]').selectOption('curated:calc-back-rank-deflection');
  overlay = await readOverlay(page);
  assert.equal(overlay.arrows, 0, 'changing drill clears arrows');
  assert.equal(overlay.marks, 0, 'changing drill clears marks');

  await input.fill('1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { d8: '1,2', e8: '3,4,5' }, 'repeated squares combine step numbers');
  assert.equal(marks.fromCount, 5);
  assert.equal(marks.toCount, 2);

  // Keyboard Escape outside textarea clears the sequence.
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('Escape');
  await written('');
  assert.deepEqual((await readMarks(page)).badges, {});

  // 8. Promotion chooser on Lucena drill (1K1k4/1P6/8/8/8/8/r7/4R3 w - - 0 1).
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
  // Right-click on the promotion overlay dismisses only the promotion picker, preserving earlier moves.
  const [px, py] = await squareCenter(page, 'e4', 'w');
  await page.mouse.click(px, py, { button: 'right' });
  await promo.waitFor({ state: 'detached' });
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6', 'right-click during promotion preserves sequence');
  // Escape dismisses only the promotion picker, preserving earlier moves.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await page.keyboard.press('Escape');
  await promo.waitFor({ state: 'detached' });
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6', 'Escape during promotion preserves sequence');
  // Typing a legal move while promotion is open closes the picker without stealing focus from the textarea.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await input.focus();
  await input.fill('1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=Q');
  await promo.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'calcVariationInput', 'closing promotion via typing keeps textarea focus');
  await page.locator('[data-action="take-back"]').click();
  await written('1. Rd1+ Ke7 2. Kc7 Kf6');
  // Choose underpromotion to Knight.
  await clickMove(page, 'b7', 'b8', 'w');
  await promo.waitFor();
  await promo.locator('[data-puzzle-promo="n"]').click();
  await written('1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=N');
  marks = await readMarks(page);
  assert.deepEqual(marks.badges, { d1: '1', e7: '2', c7: '3', f6: '4', b8: '5' });
  assert.equal(await page.evaluate(() => window.__sequenceAudioCount), 0, 'zero sounds played while entering/clearing sequence');

  // 9. Switch OFF returns to locked board without sequence marks while keeping the typed line.
  await seqBtn.click();
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'false');
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.equal(await page.locator('.calc-board').getAttribute('data-sequence'), 'false');
  assert.equal(await input.inputValue(), '1. Rd1+ Ke7 2. Kc7 Kf6 3. b8=N', 'turning move sequence off keeps typed text');
  assert.deepEqual((await readMarks(page)).badges, {}, 'no sequence badges when off');

  // 10. Switch back ON restores marks, then score on Back-Rank Deflection and verify AUTOMATIC playback
  //     with NO further input: reaches final move with move-grade badge shown on the piece, and Move grades toggle works.
  await seqBtn.click();
  assert.deepEqual((await readMarks(page)).badges, { d1: '1', e7: '2', c7: '3', f6: '4', b8: '5' });
  await page.locator('[data-action="pick-drill"]').selectOption('curated:calc-back-rank-deflection');
  await input.fill('1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#');
  assert.equal((await readMarks(page)).gradeBadges, 0, 'still no grade badge before scoring');

  await page.locator('[data-action="submit"]').click();
  await page.locator('.calc-replay-bar').waitFor();
  assert.equal(await seqBtn.count(), 0, 'no move-sequence switch on a scored line');

  // Move grades switch is ON by default.
  const gradesBtn = page.locator('[data-action="grades"]');
  assert.equal(await gradesBtn.getAttribute('aria-pressed'), 'true', 'Move grades is ON by default');

  // NO further input: wait for automatic playback to reach the final move (ply 5) with a grade badge visible.
  await page.locator('.calc-ply-row[data-index="5"][aria-current="step"]').waitFor({ timeout: 10_000 });
  const boardBadge = page.locator('.calc-board .board-badge svg').first();
  await boardBadge.waitFor();
  const [badgeBox, cgBox] = await Promise.all([
    boardBadge.boundingBox(),
    page.locator('.calc-board cg-board').boundingBox(),
  ]);
  assert.ok(badgeBox && cgBox && Math.abs(badgeBox.width - Math.max(20, cgBox.width / 8 * 0.46)) < 1.5, 'badge matches Game Review size');

  if (shots) {
    if (viewport.width < 500) {
      await page.locator('.calc-replay-bar').evaluate((el) => el.scrollIntoView({ block: 'start' }));
    }
    await page.screenshot({ path: join(shots, `playback-badge-${locale}-${viewport.width}.png`) });
  }

  // Toggling Move grades OFF hides the board badge; toggling ON brings it back.
  await gradesBtn.click();
  assert.equal(await gradesBtn.getAttribute('aria-pressed'), 'false');
  await page.locator('.calc-board .board-badge').waitFor({ state: 'detached' });
  await gradesBtn.click();
  assert.equal(await gradesBtn.getAttribute('aria-pressed'), 'true');
  await boardBadge.waitFor();

  // Retry clears badges and restores Move sequence preference; reload remembers Move sequence choice.
  await page.locator('[data-action="retry"]').click();
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'true');
  assert.equal((await readMarks(page)).gradeBadges, 0, 'no grade badge after retry');
  await page.reload();
  await seqBtn.waitFor();
  assert.equal(await seqBtn.getAttribute('aria-pressed'), 'true', 'the Move sequence choice is remembered');
  await seqBtn.click();
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.deepEqual(errors, []);
  await context.close();
}

try {
  browser = await launch();
  if (shots) await mkdir(shots, { recursive: true });
  await checkLegacyCarryOver();
  const runs = [
    ['en', { width: 1280, height: 800 }],
    ['de', { width: 390, height: 750 }],
  ];
  if (shots) {
    runs.push(
      ['en', { width: 390, height: 750 }],
      ['de', { width: 1280, height: 800 }],
      ['es', { width: 1280, height: 800 }],
      ['es', { width: 390, height: 750 }],
    );
  }
  for (let i = 0; i < runs.length; i += 2) {
    await Promise.all(runs.slice(i, i + 2).map(([locale, viewport]) => run(locale, viewport)));
  }
  console.log('Calculation move sequence, arrows/highlights, and automatic graded playback work cleanly.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
