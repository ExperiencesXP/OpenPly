// Run from the UI directory after npm run build.
// The panel beside the analysis board stays still while the board moves, and a pasted game is only
// stored when asked.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

// The sample game, whose positions the preview has engine results for.
const LINE = '1. e4 c5 2. Bc4 d6 3. f4 Nc6 4. Nf3 Bg4 5. O-O Nf6 6. Qe1 Bxf3 7. Rxf3 Nd4 8. Rc3 b5 *';
// The preview's own account plays Black, so the board turns around.
const GAME = `[Event "Live Chess"]
[Site "Chess.com"]
[Date "2026.12.20"]
[White "Quiet_Otter"]
[Black "OWN"]
[Result "0-1"]
[WhiteElo "1204"]
[BlackElo "1251"]

${LINE.replace('*', '0-1')}`;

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

/** The moves get their own full-height column on a wide window, unless the classic layout is chosen. */
async function movesColumn(base) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1040 } });
  page.setDefaultTimeout(30_000);
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('.an-board cg-board').waitFor();
  await settle(page);
  const boxes = () => page.evaluate(() => ['.an-boardwrap', '.an-engine', '.an-moves'].map((q) => {
    const { left, right, height, width } = document.querySelector(q).getBoundingClientRect();
    return { left, right, height, width };
  }));
  const column = (want) => page.waitForFunction((value) => document.querySelector('.analysis').dataset.movesCol === value, want);
  await column('yes');
  const [board, engine, moves] = await boxes();
  assert.ok(moves.left > engine.right && moves.height > 800, 'The moves have their own column');
  const layout = async (value) => {
    await page.evaluate(async (v) => {
      await window.openply.review.ctl.updateSettings({ analysis_layout: v });
      location.hash = '#/library';
    }, value);
    await page.locator('#view-library:not([hidden])').waitFor();
    await page.evaluate(() => { location.hash = '#/analysis'; });
  };
  await layout('classic');
  await column('no');
  const [classicBoard, classicEngine, classicMoves] = await boxes();
  assert.equal(classicMoves.left, classicEngine.left, 'Classic keeps one panel');
  assert.equal(classicBoard.width, board.width, 'The board keeps its size');
  await layout('wide');
  await column('yes');
  // Changed while the board is open, it applies at once.
  for (const [value, want] of [['classic', 'no'], ['wide', 'yes']]) {
    await page.evaluate((v) => window.openply.review.ctl.updateSettings({ analysis_layout: v }), value);
    await column(want);
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await column('no');
  await page.close();
}

async function pasteGame(base) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(30_000);
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('.an-board cg-board').waitFor();
  const own = await page.evaluate(() => [...window.openply.accounts.names()][0]);
  const paste = async (text) => {
    await page.evaluate((value) => {
      window.__pasteDone = false;
      document.addEventListener('paste', () => requestAnimationFrame(() => requestAnimationFrame(() => { window.__pasteDone = true; })), { once: true });
      return navigator.clipboard.writeText(value);
    }, text);
    await page.keyboard.press('Control+V');
    await page.waitForFunction(() => window.__pasteDone === true);
  };
  const bar = page.locator('#anGame');
  const inLibrary = async () => {
    await page.evaluate(() => { location.hash = '#/library'; });
    await page.locator('#view-library:not([hidden]) .lib-row').first().waitFor();
    await page.waitForFunction(() => {
      const overlay = document.querySelector('#libOverlay');
      const count = document.querySelector('#libCount')?.textContent ?? '';
      return !overlay?.classList.contains('is-on') && document.querySelectorAll('#view-library .lib-row').length > 0 && /\d/.test(count);
    });
    const count = await page.locator('.lib-row', { hasText: 'Quiet_Otter' }).count();
    await page.evaluate(() => { location.hash = '#/analysis'; });
    await bar.waitFor();
    return count;
  };

  // Escape closes the paste panel and gives the focus back to its button.
  await page.locator('.an-tools [data-an="load"]').click();
  await page.locator('#anLoadText').press('Escape');
  assert.equal(await page.locator('#anLoad').isVisible(), false);
  assert.equal(await page.evaluate(() => document.activeElement.matches('.an-tools [data-an="load"]')), true);
  await page.evaluate(() => document.activeElement.blur());

  await paste('Lunch at noon, 1. soup 2. salad');
  assert.equal(await page.locator('.an-move').count(), 0, 'Other text leaves the board alone');
  assert.equal(await page.locator('.toast.is-on, .toast.show').count(), 0);

  // In a field the text belongs to the field.
  await page.locator('#anStudyComment').focus();
  await paste(GAME);
  assert.equal(await page.locator('.an-move').count(), 0);
  await page.locator('#anStudyComment').fill('');
  await page.evaluate(() => document.activeElement.blur());

  await paste(GAME.replace('OWN', own));
  await bar.waitFor();
  assert.match(await bar.innerText(), /Quiet_Otter \(1204\) – .+ \(1251\) · 0-1/);
  assert.match(await bar.innerText(), /Not saved to your library/);
  const saveBoard = page.locator('[data-an="saveBoardGame"]');
  assert.equal((await saveBoard.innerText()).trim(), 'Save with details', 'Only one button is called Save to library');
  assert.match(await page.locator('#anGameStatus').textContent(), /Quiet_Otter.*Not saved/);
  assert.equal(await page.locator('.an-move').count(), 16);
  assert.equal(await page.locator('.an-move.is-current').count(), 0, 'The game opens at its first position');
  assert.equal(await page.locator('.an-board .orientation-black').count(), 1);
  assert.equal(await page.locator('#anReview').isChecked(), false);
  if (process.env.SHOTS) {
    for (const theme of ['light', 'dark']) {
      await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
      for (const width of [1280, 900]) {
        await page.setViewportSize({ width, height: 800 });
        await page.waitForFunction((w) => window.innerWidth === w && window.innerHeight === 800, width);
        await settle(page);
        await page.screenshot({ path: `${process.env.SHOTS}/paste-${width}-${theme}.png` });
      }
    }
    await page.locator('.an-tools [data-an="load"]').click();
    await page.screenshot({ path: `${process.env.SHOTS}/paste-panel-900.png` });
    await page.locator('.an-tools [data-an="load"]').click();
    await page.setViewportSize({ width: 1280, height: 800 });
  }
  await page.keyboard.press('ArrowRight');
  assert.match(await page.locator('.an-move.is-current').innerText(), /e4/);
  assert.equal(await inLibrary(), 0, 'Pasting stores nothing');

  // A move of the user's own is not lost to a paste without a question.
  await page.keyboard.press('Home');
  await page.locator('.an-pv-move').first().click();
  await page.locator('#anStudyComment').fill('My idea');
  await page.evaluate(() => document.activeElement.blur());
  await paste(GAME);
  await page.locator('#mdCancel').click();
  assert.equal(await page.locator('#anStudyComment').inputValue(), 'My idea');

  await page.locator('[data-an="saveGame"]').click();
  await page.locator('#anGameState', { hasText: 'Saved to your library' }).waitFor();
  assert.equal(await page.locator('[data-an="saveGame"]').isVisible(), false);
  assert.equal(await inLibrary(), 1, 'Save adds the game');
  assert.equal((await saveBoard.innerText()).trim(), 'Save to library');

  await paste(GAME.replace('OWN', own));
  await page.locator('#mdOk').click();
  await page.locator('#anGameState', { hasText: 'Not saved' }).waitFor();
  await page.locator('[data-an="saveGame"]').click();
  await page.locator('#anGameState', { hasText: 'Already in your library' }).waitFor();
  await page.locator('[data-an="reset"]').click();
  assert.equal(await bar.isVisible(), false);
  assert.deepEqual(errors, []);
  await context.close();
}

// Review mode shows the coach's whole note and the grade on the moved piece, which a button hides.
async function reviewMode(base) {
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('.an-board cg-board').waitFor();
  const badges = page.locator('[data-an=badges]');
  assert.equal(await badges.isDisabled(), true, 'Badges belong to Review mode');
  await page.locator('.an-tools [data-an="load"]').click();
  await page.locator('#anLoadText').fill(LINE);
  await page.locator('#anLoad [data-an=loadApply]').first().click();
  await page.locator('.an-move').nth(15).waitFor();
  await page.locator('#anReview').evaluate((el) => el.click());
  const coach = page.locator('#anCoach');
  const badge = page.locator('#anBoard .board-badge');
  await page.locator('.an-move').nth(6).click();
  await badge.waitFor({ state: 'attached' });
  await coach.locator('.deeper li').first().waitFor({ state: 'attached' });
  assert.equal(await badges.getAttribute('aria-pressed'), 'true');
  await page.waitForTimeout(500);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/analysis-review.png` });
  const top = await page.locator('.an-moves').boundingBox();
  await page.locator('.an-move').nth(8).click();
  await badge.waitFor({ state: 'attached' });
  assert.deepEqual(await page.locator('.an-moves').boundingBox(), top, 'Stepping moves nothing');
  await badges.click();
  assert.equal(await badge.count(), 0);
  assert.ok(await coach.locator('h2').count(), 'The coach stays');
  await page.reload();
  await page.locator('.an-board cg-board').waitFor();
  await page.locator('#anReview').evaluate((el) => el.click());
  assert.equal(await badges.getAttribute('aria-pressed'), 'false', 'The choice survives a reload');
  assert.deepEqual(errors, []);
  await page.close();
}

// The arrow style changes the arrows of open boards at once, from the keyboard, and is still there after a reload.
async function arrowStyles(base) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(30_000);
  const paths = (board) => page.locator(`${board} .op-board-arrows path`).evaluateAll((els) => els.map((el) => el.getAttribute('d')));
  const rightDrag = async (board, from, to) => {
    const box = await page.locator(`${board} cg-board`).boundingBox();
    const at = ([file, row]) => [box.x + (file + 0.5) * box.width / 8, box.y + (row + 0.5) * box.height / 8];
    await page.mouse.move(...at(from));
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(...at(to));
    await page.mouse.up({ button: 'right' });
  };
  const shot = async (name) => {
    if (!process.env.SHOTS) return;
    for (const theme of ['light', 'dark']) {
      await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
      await page.waitForFunction((value) => document.documentElement.dataset.theme === value, theme);
      await settle(page);
      await page.screenshot({ path: `${process.env.SHOTS}/arrows-${name}-${theme}.png` });
    }
  };
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('#anBoard .op-board-arrows path').first().waitFor();
  await rightDrag('#anBoard', [6, 7], [5, 5]);
  const analysis = await paths('#anBoard');
  assert.ok(analysis.length >= 2 && analysis.every((d) => !d.includes('A')));
  await shot('analysis-openply');

  await page.goto(`${base}?games=3#/review/game-1`);
  await page.locator('#board cg-board').waitFor();
  const ply = await page.evaluate(() => {
    const { ctl, store } = window.openply.review;
    const at = store.state.bundle.analysis.plies.find((p) => p.class === 'blunder' && p.best_uci !== p.uci).ply;
    ctl.goto(at);
    return at;
  });
  await page.locator('#board .op-board-arrows path').first().waitFor();
  // Draw a knight move and mark a square too.
  await rightDrag('#board', [1, 0], [2, 2]);
  await rightDrag('#board', [7, 4], [7, 4]);
  const own = await paths('#board');
  await shot('review-openply');

  await page.locator('[data-action="openSettings"]:visible').first().click();
  await page.locator('.drawer input[data-key="arrow_style"][data-value="openply"]').focus();
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => document.querySelector('.drawer input[data-value="lichess"]')?.checked);
  assert.equal(await page.evaluate(() => document.activeElement?.dataset.value), 'lichess', 'The keyboard focus stays');
  await shot('settings');
  const changed = await paths('#board');
  assert.equal(changed.length, own.length);
  assert.ok(changed.every((d) => d.includes('A')), 'Every arrow on the open board is redrawn');
  assert.equal(await page.locator('#board .op-board-arrows circle').count(), 1, 'The marked square gets a circle');
  assert.ok((await paths('#anBoard')).every((d) => d.includes('A')), 'So is the analysis board behind it');
  await page.keyboard.press('Escape');
  await shot('review-lichess');

  await page.reload();
  await page.locator('#board cg-board').waitFor();
  await page.evaluate((at) => window.openply.review.ctl.goto(at), ply);
  await page.locator('#board .op-board-arrows path').first().waitFor();
  assert.ok((await paths('#board')).every((d) => d.includes('A')), 'The choice survives a reload');
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('#anBoard .op-board-arrows path').first().waitFor();
  await rightDrag('#anBoard', [6, 7], [5, 5]);
  await shot('analysis-lichess');
  assert.deepEqual(errors, []);
  await page.close();
}

// Moves entered on the Analysis board are saved through the PGN import, with the details from
// the small dialog, and can be opened in Review afterwards.
async function saveBoardGame(base) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(30_000);
  await page.goto(`${base}?games=0#/analysis`);
  await page.locator('#anBoard cg-board').waitFor();
  const own = await page.evaluate(() => [...window.openply.accounts.names()][0]);
  const at = async ([file, row]) => {
    const box = await page.locator('#anBoard cg-board').boundingBox();
    return [box.x + (file + 0.5) * box.width / 8, box.y + (row + 0.5) * box.height / 8];
  };
  const play = async (from, to) => {
    const beforeFen = await page.locator('#anFen').inputValue();
    await page.mouse.click(...await at(from));
    await page.locator('#anBoard cg-board square.selected').waitFor();
    await page.mouse.click(...await at(to));
    await page.waitForFunction((prev) => document.querySelector('#anFen')?.value !== prev, beforeFen);
  };
  const open = page.locator('dialog.an-save-dialog[open]');
  const saveTool = page.locator('[data-an="saveBoardGame"]');
  const library = () => page.evaluate(async () => {
    const source = window.openply.source;
    const rows = await source.listLibrary({ limit: 20 });
    return Promise.all(rows.map(async (row) => ({
      row,
      pgn: (await source.getEditablePgn(row.id)).pgn,
      game: await source.getGame(row.id),
      local: await source.gameIsLocalOnly?.(row.id) ?? false,
    })));
  });

  // An empty board explains why it cannot be saved; Escape closes and returns the focus.
  await saveTool.click();
  await open.waitFor();
  assert.match(await open.locator('[role="alert"]').innerText(), /Play at least one move before saving/);
  assert.equal(await open.locator('[data-sg="save"]').isDisabled(), true);
  assert.equal(await open.locator('#sgWhite').isDisabled(), true);
  await page.keyboard.press('Escape');
  await page.locator('dialog.an-save-dialog[open]').waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement?.dataset.an), 'saveBoardGame');

  // Scholar's mate entered by hand: the dialog presets the result and the linked account as side.
  for (const [from, to] of [[[4, 6], [4, 4]], [[4, 1], [4, 3]], [[5, 7], [2, 4]], [[1, 0], [2, 2]], [[3, 7], [7, 3]], [[6, 0], [5, 2]], [[7, 3], [5, 1]]]) {
    await play(from, to);
  }
  assert.equal(await page.locator('.an-move').count(), 7);
  assert.match(await page.locator('.an-move').last().innerText(), /Qxf7#/);
  await saveTool.click();
  await open.waitFor();
  assert.equal(await page.locator('#sgResult').inputValue(), '1-0');
  assert.match(await page.locator('#sgDate').inputValue(), /^\d{4}-\d{2}-\d{2}$/);
  assert.equal(await page.locator('#sgUserSide').inputValue(), 'neither');
  await page.locator('#sgWhite').fill(own);
  assert.equal(await page.locator('#sgUserSide').inputValue(), 'white');
  await page.locator('#sgWhite').fill('Ada "Ace"');
  assert.equal(await page.locator('#sgUserSide').inputValue(), 'neither');
  await page.locator('#sgBlack').fill('Bob \\ Jr');
  await open.locator('summary').click();
  await page.locator('#sgWhiteElo').fill('0');
  await page.locator('#sgBlackElo').fill('1400');
  await page.locator('#sgEvent').fill('Club "A" \\ Night');
  await page.locator('#sgTimeControl').fill('600+5');
  // A rating of 0 is refused inline instead of by a native browser bubble.
  await open.locator('[data-sg="save"]').click();
  assert.match(await open.locator('#sgError').innerText(), /Ratings must be whole numbers between 1 and 9999/);
  assert.equal(await page.locator('#sgWhiteElo').getAttribute('aria-invalid'), 'true');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'sgWhiteElo');
  assert.equal((await library()).length, 0);
  await page.locator('#sgWhiteElo').fill('1500');
  await open.locator('[data-sg="save"]').click();
  await open.locator('[role="status"]', { hasText: 'Saved to your library' }).waitFor();
  assert.equal(await open.locator('[data-sg="open"]').isVisible(), true);
  assert.equal(await page.evaluate(() => document.activeElement?.dataset.sg), 'open');
  const first = (await library())[0];
  assert.equal(first.row.white.name, 'Ada "Ace"');
  assert.equal(first.row.black.name, 'Bob \\ Jr');
  assert.equal(first.row.result, '1-0');
  assert.equal(first.row.white.rating, 1500);
  assert.equal(first.row.black.rating, 1400);
  assert.match(first.pgn, /\[Event "Club \\"A\\" \\\\ Night"\]/);
  assert.match(first.pgn, /\[White "Ada \\"Ace\\""\]/);
  assert.match(first.pgn, /\[Black "Bob \\\\ Jr"\]/);
  assert.match(first.pgn, /\[TimeControl "600\+5"\]/);
  assert.match(first.pgn, /1\. e4 e5 2\. Bc4 Nc6 3\. Qh5 Nf6 4\. Qxf7# 1-0/);

  // Saving the same game twice recognises it and offers to open the existing game.
  await open.locator('[data-sg="close"]').click();
  await page.locator('dialog.an-save-dialog[open]').waitFor({ state: 'detached' });
  await saveTool.click();
  await open.waitFor();
  await page.locator('#sgWhite').fill('Ada "Ace"');
  await page.locator('#sgBlack').fill('Bob \\ Jr');
  await open.locator('summary').click();
  await page.locator('#sgWhiteElo').fill('1500');
  await page.locator('#sgBlackElo').fill('1400');
  await page.locator('#sgEvent').fill('Club "A" \\ Night');
  await page.locator('#sgTimeControl').fill('600+5');
  await open.locator('[data-sg="save"]').click();
  await open.locator('[role="status"]', { hasText: 'Already in your library' }).waitFor();
  assert.equal(await open.locator('[data-sg="open"]').isVisible(), true);
  assert.equal((await library()).length, 1);
  await open.locator('[data-sg="open"]').click();
  await page.waitForFunction(() => location.hash.startsWith('#/review/'));
  await page.locator('#board cg-board').waitFor();

  // A set-up position (FEN) keeps its FEN headers, its own result and the chosen side.
  await page.evaluate(() => { location.hash = '#/analysis'; });
  await page.locator('#anBoard cg-board').waitFor();
  const fen = '7k/8/6K1/5Q2/8/8/8/8 w - - 0 1';
  await page.locator('#anFen').fill(fen);
  await page.locator('#anFen').press('Tab');
  await page.waitForFunction((want) =>
    document.querySelector('#anFen')?.value === want &&
    document.activeElement?.id !== 'anFen' &&
    document.querySelectorAll('#anBoard cg-board piece').length === 3, fen);
  await settle(page);
  await play([5, 3], [5, 0]);
  assert.equal(await page.locator('.an-move').count(), 1);
  await saveTool.click();
  await open.waitFor();
  assert.equal(await page.locator('#sgResult').inputValue(), '1-0');
  await page.locator('#sgWhite').fill('Fen Player');
  await page.locator('#sgBlack').fill('Other');
  await page.locator('#sgUserSide').selectOption('black');
  await open.locator('[data-sg="save"]').click();
  await open.locator('[role="status"]', { hasText: 'Saved to your library' }).waitFor();
  const fenGame = (await library()).find((item) => item.row.white.name === 'Fen Player');
  assert.equal(fenGame.game.initial_fen, fen);
  assert.equal(fenGame.row.owner_side, 'black');
  assert.equal(fenGame.row.user_color, 'b');
  assert.match(fenGame.pgn, /\[SetUp "1"\]/);
  assert.match(fenGame.pgn, new RegExp(`\\[FEN "${fen.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}"\\]`));
  assert.match(fenGame.pgn, /1\. Qf8# 1-0/);
  await open.locator('[data-sg="close"]').click();
  await page.locator('dialog.an-save-dialog[open]').waitFor({ state: 'detached' });

  // A screenshot-derived game stays local-only, with its variations and notes kept in the PGN.
  await page.locator('[data-an="reset"]').click();
  await page.locator('.an-tools [data-an="load"]').click();
  await page.locator('#anLoadText').fill(`[Event "Screenshot"]\n[OpenPlyLocalOnly "1"]\n[White "Local"]\n[Black "Only"]\n[Result "*"]\n\n1. d4 d5 (1... Nf6 {Indian}) 2. c4 {Queen's gambit} *`);
  await page.locator('[data-an="loadApply"]').click();
  await page.locator('#anGame').waitFor();
  await saveTool.click();
  await open.waitFor();
  assert.match(await open.locator('[data-local-only]').innerText(), /stays on this device/);
  await page.locator('#sgWhite').fill('Local');
  await page.locator('#sgBlack').fill('Only');
  await open.locator('[data-sg="save"]').click();
  await open.locator('[role="status"]', { hasText: 'Saved to your library' }).waitFor();
  const localGame = (await library()).find((item) => item.row.white.name === 'Local');
  assert.equal(localGame.local, true);
  assert.match(localGame.pgn, /\[OpenPlyLocalOnly "1"\]/);
  assert.match(localGame.pgn, /\(1\.\.\. Nf6 \{Indian\}\)/);
  assert.match(localGame.pgn, /2\. c4 \{Queen's gambit\}/);
  assert.deepEqual(localGame.game.moves.map((move) => move.san), ['d4', 'd5', 'c4']);

  if (process.env.SHOTS) {
    for (const width of [1280, 390]) {
      await page.setViewportSize({ width, height: width === 390 ? 844 : 800 });
      for (const theme of ['light', 'dark']) {
        await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
        await page.waitForFunction((value) => document.documentElement.dataset.theme === value, theme);
        await settle(page);
        await page.screenshot({ path: `${process.env.SHOTS}/save-game-${width}-${theme}.png` });
      }
    }
  }
  assert.deepEqual(errors, []);
  await context.close();
}

async function positionSearchOnAnalysis(url) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, reducedMotion: 'reduce' });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(30_000);
  await page.goto(`${url}?games=12#/analysis`);
  await page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
  // Load a known opening line reached by preview games (`1. e4 e5`) and open position search.
  await page.locator('[data-an="load"]').first().click();
  await page.locator('#anLoadText').fill('1. e4 e5');
  await page.locator('[data-an="loadApply"]').click();
  await page.locator('[data-an="findGames"]').click();
  const card = page.locator('#anFindGames');
  await card.waitFor();
  const firstMatch = card.locator('.pm-link').first();
  await firstMatch.waitFor();
  const expectedPly = Number(await firstMatch.getAttribute('data-ply'));
  assert.ok(Number.isFinite(expectedPly) && expectedPly >= 0, 'match carries exact ply');
  await firstMatch.click();
  await page.locator('#shell[data-route="review"]').waitFor();
  await page.locator('#appRoot[data-state="ready"]').waitFor();
  await page.waitForFunction((ply) => window.openply.review.store.state.ply === ply, expectedPly);
  assert.deepEqual(errors, []);
  await context.close();
}

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  await Promise.all([reviewMode(server.resolvedUrls.local[0]), pasteGame(server.resolvedUrls.local[0]), movesColumn(server.resolvedUrls.local[0]), arrowStyles(server.resolvedUrls.local[0]), saveBoardGame(server.resolvedUrls.local[0]), positionSearchOnAnalysis(server.resolvedUrls.local[0]), ...[[1440, 900, false], [1920, 1040, true], [1440, 900, true], [1100, 700, true]].map(async ([width, height, review]) => {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    page.setDefaultTimeout(30_000);
    await page.goto(`${server.resolvedUrls.local[0]}?games=3#/analysis`);
    await page.locator('[data-an="load"]').first().click();
    await page.locator('#anLoadText').fill(LINE);
    await page.locator('[data-an="loadApply"]').click();
    if (review) await page.locator('label:has(#anReview)').click();
    await page.evaluate(() => document.activeElement.blur());
    await page.keyboard.press('Home');
    assert.equal(await page.locator('.an-move.is-current').count(), 0);
    await page.waitForFunction(() =>
      document.querySelectorAll('.an-lines li').length > 0 &&
      document.querySelectorAll('.analysis [data-held], .analysis [inert]').length === 0 &&
      (document.querySelector('#anEvalbar span')?.textContent?.trim().length ?? 0) > 0);
    await settle(page);
    await page.evaluate(() => {
      const side = document.querySelector('.an-side');
      // Low in the panel, where a jump of any card above, or of the panel itself, shows.
      side.scrollTop = 200;
      const places = () => [...side.children]
        .filter((el) => el.offsetHeight)
        .map((el) => `${el.id || el.className} ${Math.round(el.getBoundingClientRect().top)}+${el.offsetHeight}`);
      const still = places().join('\n');
      window.moved = new Set();
      const check = () => {
        const now = places().join('\n');
        if (now !== still) window.moved.add(`${still}\n->\n${now}`);
      };
      new MutationObserver(check).observe(side, { subtree: true, childList: true, attributes: true, characterData: true });
    });
    for (let i = 0; i < 12; i++) {
      const before = await page.evaluate(() => document.querySelector('.an-move.is-current')?.getAttribute('data-node') ?? null);
      await page.keyboard.press('ArrowRight');
      await page.waitForFunction((prev) => {
        const now = document.querySelector('.an-move.is-current')?.getAttribute('data-node') ?? null;
        return now !== null && now !== prev;
      }, before);
      // Intentional timed cadence: step faster (60ms) than the 400ms [data-held] opacity fade delay
      // in analysis.css, then pause past it (500ms) every third move so cards both hold and settle.
      await page.waitForTimeout(i % 3 ? 60 : 500);
    }
    await page.waitForFunction(() =>
      /Bxf3/.test(document.querySelector('.an-move.is-current')?.textContent ?? '') &&
      document.querySelectorAll('.an-lines li').length > 0 &&
      document.querySelectorAll('.analysis [data-held], .analysis [inert]').length === 0);
    await settle(page);
    const moved = await page.evaluate(() => [...window.moved]);
    assert.equal(moved.length, 0, `The panel moved ${moved.length} times at ${width}x${height}, first:\n${moved[0]}`);
    assert.ok(await page.locator('.an-lines li').count());
    // Everything held has been let go again, and is about the position on the board.
    assert.equal(await page.locator('.analysis [data-held], .analysis [inert]').count(), 0);
    assert.match(await page.locator('.an-move.is-current').innerText(), /Bxf3/);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/panel-${width}-${review}.png` });
    assert.deepEqual(errors, []);
    await page.close();
  })]);
  console.log('The analysis panel stays still while the board moves. A pasted or hand-played game is only saved on request. The arrow style applies at once.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
