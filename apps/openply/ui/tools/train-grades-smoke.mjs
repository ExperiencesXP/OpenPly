// Train: the grade badge on a played move, strong moves that are not the answer, and single hints.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const shots = process.env.SHOTS;
const browser = await launch();
try {
  for (const [width, height] of [[1280, 800], [390, 750]]) {
    const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(10_000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    const shot = async (name) => { if (shots) await page.screenshot({ path: `${shots}/${name}-${width}.png` }); };
    const open = async (section) => {
      await page.goto('about:blank');
      await page.goto(`${server.resolvedUrls.local[0]}?games=3&locale=en#/train/practice`);
      await page.waitForSelector('.practice-home');
      // The preview has no engine: every move is graded as told.
      await page.evaluate(() => {
        const { source } = window.openplyPractice.deps;
        window.grade = 'excellent';
        const played = source.practiceCoachMove.bind(source);
        source.practiceCoachMove = async (input) => ({ ...await played(input), class: window.grade, is_nudge: false, note: null });
      });
      if (section !== 'practice') await page.evaluate((name) => { location.hash = `#/train/${name}`; }, section);
    };
    /** A badge as large as in review (46 % of a square), on the board. */
    const badge = async (box) => {
      const mark = page.locator(`${box} .board-badge svg`).first();
      await mark.waitFor();
      const [size, board] = await Promise.all([mark.boundingBox(), page.locator(`${box} cg-board`).boundingBox()]);
      assert.ok(Math.abs(size.width - Math.max(20, board.width / 8 * 0.46)) < 1.5, `badge ${size.width} on a board of ${board.width}`);
    };

    await open('puzzles');
    const entry = page.locator('.puzzle-entry input');
    await entry.waitFor();
    await page.locator('.puzzle-entry input:not(:disabled)').waitFor();
    await page.locator('[data-action=hint]').click();
    await page.locator('[data-action=hint]').click();
    await page.locator('.puzzle-board-box square.hint').waitFor();
    const typed = async (candidates, done) => {
      for (const san of candidates) {
        await entry.fill(san);
        await entry.press('Enter');
        if (await page.locator('.puzzle-notice.is-error').count()) continue;
        return done();
      }
      throw new Error('no legal move found');
    };
    const quiet = ['a3', 'a6', 'h3', 'h6', 'b3', 'b6', 'g3', 'g6', 'a4', 'a5', 'h4', 'h5', 'Kh1', 'Kh8', 'Kg1', 'Kg8', 'Kf1', 'Kf8', 'c3', 'c6', 'Kb1', 'Kb8'];
    await typed(quiet, () => badge('.puzzle-board-box'));
    await shot('grade-puzzle');
    await page.getByText('but not the one we are looking for').first().waitFor();
    await page.locator('.puzzle-board-box .board-badge').waitFor({ state: 'detached' });
    assert.equal(await page.locator('.puzzle-solve').getAttribute('data-feedback'), '', 'a near miss is not a miss');
    assert.match(await page.locator('.puzzle-coach').textContent(), /Nearly!/);
    await page.evaluate(() => { window.grade = 'inaccuracy'; });
    await typed(quiet, () => page.locator('.puzzle-solve[data-feedback=wrong]').waitFor());
    assert.match(await page.locator('.puzzle-grade').textContent(), /Inaccuracy/);
    await badge('.puzzle-board-box');
    await page.locator('[data-action=grades]').click();
    await page.locator('.puzzle-board-box .board-badge').waitFor({ state: 'detached' });
    await page.locator('[data-action=grades]').click();
    await badge('.puzzle-board-box');

    await open('practice');
    await page.click('[data-tab="position"]');
    await page.click('[data-action="start-position"]');
    await page.evaluate(() => { void window.openplyPractice.playSession('e2e4'); });
    await badge('.practice-board');
    await shot('grade-practice');

    await open('today');
    await page.locator('[data-today-action=start]').click();
    for (let i = 0, seen = 0; i < 12 && seen < 2; i++) {
      const hint = page.locator('[data-today-action=hint]:not(:disabled)');
      if (!await hint.count()) { await page.locator('[data-today-action=next]').click(); continue; }
      await hint.click();
      await page.locator('[data-today-action=hint]:disabled').waitFor();
      assert.ok((await page.locator('.training-feedback').textContent()).length > 5, 'the hint says something');
      if (seen++ === 0) await shot('hint-today');
      await page.locator('[data-today-action=next]:not(:disabled)').click();
      if (await page.locator('[data-today-action=reload]').count()) break;
    }
    // A strong move that is not the answer goes back; the exercise stays open and nothing is recorded.
    await open('today');
    await page.locator('[data-today-action=start]').click();
    const today = page.locator('.training-today .puzzle-entry input:not(:disabled)');
    await today.waitFor();
    for (const san of quiet) {
      await today.fill(san);
      await today.press('Enter');
      if (/not a legal move/i.test(await page.locator('.training-feedback').textContent())) continue;
      await badge('.practice-board');
      await shot('grade-today');
      break;
    }
    await page.locator('.practice-board .board-badge').waitFor({ state: 'detached' });
    assert.match(await page.locator('.training-feedback').textContent(), /but not the one we are looking for/);
    assert.equal(await page.locator('[data-today-action=again]').count(), 0);
    await today.waitFor();

    assert.deepEqual(errors, []);
    await page.close();
  }
  console.log('Move grades, near misses and single hints work in Train.');
} catch (error) {
  await saveFailure(browser, error).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await server.close();
}
