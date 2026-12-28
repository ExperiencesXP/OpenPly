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

async function pasteGame(base) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(8000);
  await page.goto(`${base}?games=3#/analysis`);
  await page.locator('.an-board cg-board').waitFor();
  const own = await page.evaluate(() => [...window.openply.accounts.names()][0]);
  const paste = async (text) => {
    await page.evaluate((value) => navigator.clipboard.writeText(value), text);
    await page.keyboard.press('Control+V');
  };
  const bar = page.locator('#anGame');
  const inLibrary = async () => {
    await page.evaluate(() => { location.hash = '#/library'; });
    await page.locator('.lib-row').first().waitFor();
    await page.waitForTimeout(500);
    const count = await page.locator('.lib-row', { hasText: 'Quiet_Otter' }).count();
    await page.evaluate(() => { location.hash = '#/analysis'; });
    await bar.waitFor();
    return count;
  };

  await paste('Lunch at noon, 1. soup 2. salad');
  await page.waitForTimeout(200);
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
        await page.waitForTimeout(300);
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

// The arrow style changes the arrows of open boards at once, from the keyboard, and is still there after a reload.
async function arrowStyles(base) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.setDefaultTimeout(8000);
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
      await page.waitForTimeout(250);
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

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  await Promise.all([pasteGame(server.resolvedUrls.local[0]), arrowStyles(server.resolvedUrls.local[0]), ...[[1440, 900, false], [1440, 900, true], [1100, 700, true]].map(async ([width, height, review]) => {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    page.setDefaultTimeout(8000);
    await page.goto(`${server.resolvedUrls.local[0]}?games=3#/analysis`);
    await page.locator('[data-an="load"]').first().click();
    await page.locator('#anLoadText').fill(LINE);
    await page.locator('[data-an="loadApply"]').click();
    if (review) await page.locator('label:has(#anReview)').click();
    await page.evaluate(() => document.activeElement.blur());
    await page.keyboard.press('Home');
    assert.equal(await page.locator('.an-move.is-current').count(), 0);
    await page.waitForTimeout(700);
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
      await page.keyboard.press('ArrowRight');
      await page.waitForTimeout(i % 3 ? 60 : 500);
    }
    await page.waitForTimeout(700);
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
  console.log('The analysis panel stays still while the board moves. A pasted game is only saved on request. The arrow style applies at once.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
