// Run from the UI directory with node tools/puzzles-smoke.mjs after npm run build.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const app = page.locator('.puzzles-app');
  const board = app.locator('cg-board');
  const badge = app.locator('.board-badge');
  const coach = app.locator('.puzzle-coach');
  const input = app.locator('.puzzle-entry input:enabled');
  const click = action => app.locator(`[data-action="${action}"]`).click();
  const mode = id => app.locator(`button[data-mode="${id}"]`).click();
  const enter = async move => {
    await input.fill(move);
    await input.press('Enter');
  };
  async function square(file, rank) {
    const { width } = await board.boundingBox();
    await board.click({ position: { x: width * (file - 0.5) / 8, y: width * (8.5 - rank) / 8 } });
  }
  async function checkBadge(cls, file, rank) {
    await badge.locator(`.badge-${cls}`).waitFor();
    const rect = await board.boundingBox();
    const icon = await badge.boundingBox();
    const x = (icon.x + icon.width / 2 - rect.x) * 8 / rect.width;
    const y = (icon.y + icon.height / 2 - rect.y) * 8 / rect.height;
    assert.ok(x > file - 0.5 && x <= file && y >= 8 - rank && y < 8.5 - rank, `Badge at ${x},${y}`);
  }

  // The 1500-rated starter 1CHAi has a recapture on the first solver's square.
  await page.goto(`${server.resolvedUrls.local[0]}?games=3#/train/puzzles`);
  await coach.waitFor();
  await click('hint');
  assert.match(await coach.innerText(), /Hint 1 of 3/);
  assert.equal(await board.locator('.hint').count(), 0);
  await page.keyboard.press('h');
  await board.locator('.hint').waitFor();
  await click('hint');
  assert.match(await coach.innerText(), /Ne7\+/);
  await app.locator('.op-board-arrows path').first().waitFor();
  await square(6, 5);
  await square(5, 7);
  await checkBadge('best', 5, 7);
  await input.waitFor();
  assert.equal(await badge.count(), 0);
  assert.match(await coach.innerText(), /Rxe7/);
  await enter('invalid');
  await app.locator('.puzzle-notice.is-error').waitFor();
  await enter('a2a3');
  await checkBadge('miss', 1, 3);
  assert.match(await coach.innerText(), /Try again/);
  await click('continue');
  await enter('Rxe7');
  await checkBadge('best', 5, 7);
  await enter('h3g4');
  await checkBadge('best', 7, 4);
  assert.match(await coach.innerText(), /Puzzle solved/);
  assert.equal(await app.locator('[data-puzzle-rating]').innerText(), '1482', 'one recorded miss, no double credit');
  await page.keyboard.press('ArrowLeft');
  assert.equal(await badge.count(), 0);
  await app.locator('.puzzle-steps [data-ply="1"]').click();
  await checkBadge('best', 5, 7);
  await click('retry');
  assert.equal(await badge.count(), 0);
  await click('solution');
  await app.locator('[aria-label="Start of line"]').click();
  assert.match(await coach.innerText(), /Starting position/);
  await page.keyboard.press('ArrowRight');
  await checkBadge('best', 5, 7);

  for (const [width, height] of [[1000, 900], [768, 1024], [390, 844], [320, 640]]) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(100);
    await checkBadge('best', 5, 7);
    assert.ok(await app.locator('.puzzle-side').evaluate(el => el.scrollWidth <= el.clientWidth));
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await mode('themes');
  await app.locator('[data-theme="mateIn1"]').click();
  await click('solution');
  // The 1465 mateIn1 is nearest the 1482 rating; its solver move c5e3 shows at d6 on a black board.
  await checkBadge('best', 4, 6);
  await click('themes');
  await app.locator('[data-theme="fork"]').click();
  await coach.waitFor();
  await mode('daily');
  await click('hint');
  await mode('rush');
  await click('rush-start');
  await app.locator('[data-action="rush-skip"]').focus();
  await page.waitForTimeout(1100);
  assert.ok(await app.locator('[data-action="rush-skip"]').evaluate(el => el === document.activeElement));
  for (let i = 0; i < 3; i++) await click('rush-skip');
  await app.getByText('Run complete').waitFor();
  await mode('mistakes');
  await click('generate');
  await coach.waitFor();
  await click('hint');
  await click('hint');
  await click('hint');
  const [, from, to] = (await coach.innerText()).match(/\(([a-h][1-8]) to ([a-h][1-8])\)/);
  await enter(from + to);
  await badge.waitFor();
  assert.match(await coach.innerText(), /Puzzle solved/);
  await mode('stats');
  await app.getByText('Rating history').waitFor();
  await page.evaluate(() => {
    const source = window.openply.source;
    const counts = source.puzzleCounts.bind(source);
    source.puzzleCounts = async () => ({ ...await counts(), downloaded: 1 });
    source.removePuzzleDatabase = async () => { throw new Error('Removal failed'); };
  });
  await mode('database');
  await app.getByText('Lichess puzzle database', { exact: true }).waitFor();
  await click('download-remove');
  await page.locator('#mdOk').click();
  await app.getByText('Removal failed', { exact: true }).waitFor();
  await page.evaluate(() => {
    const source = window.openply.source;
    window.statusReads = 0;
    source.downloadPuzzleDatabase = async () => {};
    source.puzzleDownloadStatus = async () => {
      window.statusReads++;
      throw new Error('Status failed');
    };
  });
  await click('download-start');
  await app.getByText('Status failed', { exact: true }).waitFor();
  await page.waitForTimeout(650);
  assert.equal(await page.evaluate(() => window.statusReads), 1);
  await page.evaluate(() => {
    const source = window.openply.source;
    source.puzzleDownloadStatus = async () => ({ phase: 'complete' });
    source.puzzleStats = async () => { throw new Error('Stats failed'); };
  });
  await click('download-start');
  await app.getByText('Stats failed', { exact: true }).waitFor();
  assert.deepEqual(errors, []);
  console.log('Puzzle hints, board feedback, retry, line review, responsive layouts and all seven modes passed.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
