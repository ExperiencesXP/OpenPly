// Run from the UI directory with node tools/puzzles-smoke.mjs after npm run build.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(30_000);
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
  await checkBadge('blunder', 1, 3);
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
  // Playback starts from startFen and shows intermediate moves before the final ply (5).
  await app.locator('.puzzle-steps [data-ply="1"][aria-current="true"]').waitFor();
  await checkBadge('best', 5, 7);
  await app.locator('.puzzle-steps [data-ply="2"][aria-current="true"]').waitFor();
  assert.equal(await badge.count(), 0);
  // Stepping during playback cancels it immediately and jumps to the chosen ply.
  await app.locator('[aria-label="Start of line"]').click();
  assert.match(await coach.innerText(), /Starting position/);
  assert.equal(await app.locator('.puzzle-steps [aria-current="true"]').count(), 0);
  await page.keyboard.press('ArrowRight');
  await app.locator('.puzzle-steps [data-ply="1"][aria-current="true"]').waitFor();
  await checkBadge('best', 5, 7);

  for (const [width, height] of [[1000, 900], [768, 1024], [390, 844], [320, 640]]) {
    await page.setViewportSize({ width, height });
    await page.waitForFunction(([w, h]) => window.innerWidth === w && window.innerHeight === h, [width, height]);
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await checkBadge('best', 5, 7);
    assert.ok(await app.locator('.puzzle-side').evaluate(el => el.scrollWidth <= el.clientWidth));
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  const rated = app.locator('[data-action="rated"]');
  const rating = () => app.locator('[data-puzzle-rating]').innerText();
  const attempts = () => page.evaluate(async () => (await window.openply.source.puzzleHistory(100)).map(a => [a.mode, a.rated]));
  assert.equal(await rated.count(), 0, 'the Rated mode has no switch');
  const before = await rating();
  await mode('themes');
  await app.locator('[data-theme="mateIn1"]').click();
  assert.equal(await rated.getAttribute('aria-checked'), 'false');
  await rated.focus();
  await page.keyboard.press('Space');
  assert.equal(await rated.getAttribute('aria-checked'), 'true');
  assert.ok(await rated.evaluate(el => el === document.activeElement), 'the switch keeps keyboard focus');
  await rated.click();
  await click('hint');
  assert.ok(await rated.isDisabled(), 'a hint fixes whether the attempt counts');
  await click('retry');
  assert.ok(await rated.isDisabled(), 'a restart does not unlock it');
  await click('solution');
  assert.equal(await rating(), before, 'an unrated miss leaves the rating alone');
  assert.deepEqual((await attempts())[0], ['themes', false]);
  await app.locator('.puzzle-delay-link').waitFor();
  // The 1465 mateIn1 is nearest the 1482 rating; its solver move c5e3 plays onto d6 on a black board.
  await app.locator('.puzzle-steps [data-ply="1"][aria-current="true"]').waitFor();
  await checkBadge('best', 4, 6);
  await click('themes');
  await app.locator('[data-theme="fork"]').click();
  await coach.waitFor();
  // Clicking Next during playback cancels it immediately without waiting for the line to finish.
  await click('solution');
  await app.locator('.puzzle-steps [data-ply="1"][aria-current="true"]').waitFor();
  await click('next');
  await input.waitFor();
  assert.equal(await app.locator('.puzzle-steps [data-ply]').count(), 0);
  await mode('daily');
  await click('hint');
  await mode('rush');
  await rated.click();
  await click('rush-start');
  assert.equal(await app.locator('[data-rush-rated]').textContent(), 'Rated');
  assert.equal(await rated.count(), 0, 'no switch during a run');
  await app.locator('[data-action="rush-skip"]').focus();
  const clockBefore = await app.locator('[data-rush-clock]').textContent();
  await page.waitForFunction(was => document.querySelector('[data-rush-clock]')?.textContent !== was, clockBefore);
  assert.ok(await app.locator('[data-action="rush-skip"]').evaluate(el => el === document.activeElement));
  for (let i = 0; i < 3; i++) await click('rush-skip');
  await app.getByText('Run complete').waitFor();
  assert.deepEqual((await attempts()).slice(0, 3), Array(3).fill(['rush', true]));
  await rated.click();
  assert.equal(await app.locator('[data-rush-rated]').textContent(), 'Rated', 'the finished run stays as it was');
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
  assert.equal((await app.locator('.rating-line').getAttribute('points')).split(' ').length, 4, 'one rated miss and three rush misses');
  await page.goto(`${page.url().split('#')[0]}#/settings?section=puzzles`);
  const form = page.locator('[data-form="missDelay"]');
  await form.locator('[name="days"]').fill('5');
  await form.locator('[name="up_to"]').fill('2');
  await form.locator('[name="up_to"]').press('Enter');
  await page.locator('#set-puzzles [role="alert"]').waitFor();
  assert.equal(await form.locator('[name="days"]').inputValue(), '5', 'a refused value stays to be corrected');
  await form.locator('[name="up_to"]').fill('7');
  await form.locator('button[type="submit"]').click();
  await page.locator('#set-puzzles [role="status"]').waitFor();
  assert.deepEqual(await page.evaluate(async () => (await window.openply.source.getSettings()).missed_puzzle_delay), { days: 5, up_to: 7 });
  await page.goto(`${page.url().split('#')[0]}#/train/puzzles`);
  await coach.waitFor();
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
  // Negative timing check: wait past one 500 ms download-poll interval to verify polling stopped.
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
