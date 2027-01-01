// The move list starts at the top whenever a review starts on the start position.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();

async function check(layout, motion) {
  const name = `${layout}, motion ${motion}`;
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: motion });
  page.setDefaultTimeout(30_000);
  try {
    await page.goto(`${server.resolvedUrls.local[0]}?games=3#/review/game-3`, { waitUntil: 'commit' });
    await page.locator('[data-action=tour]').first().waitFor();
    await page.evaluate(v => window.openply.review.ctl.updateSettings({ review_layout: v }), layout);
    const call = (method, ...args) => page.evaluate(([m, a]) => window.openply.review.ctl[m](...a), [method, args]);
    const top = () => page.locator('#moves .ml-body').evaluate(list => list.scrollTop);
    const scrolled = wanted => page.waitForFunction(w => (document.querySelector('#moves .ml-body').scrollTop > 100) === w, wanted);
    const atTop = async what => {
      await page.waitForFunction(() => document.querySelector('#moves .ml-body').scrollTop === 0, null, { timeout: 3000 })
        .catch(async () => assert.fail(`${name}: ${what}: the list is ${await top()}px down`));
    };
    const end = async () => {
      await call('goto', 59);
      await scrolled(true);
    };

    await call('startReview');
    await atTop('first start');
    // The same game again, from its summary.
    await end();
    await page.evaluate(() => window.openply.review.ctl.store.set({ screen: 'summary' }));
    await call('startReview');
    await atTop('started again from the summary');
    // Back to the start position.
    await end();
    await call('goto', 0);
    await atTop('back to the start');
    // Scrolled by hand on the start position, then left for the summary.
    await page.locator('#moves .ml-body').evaluate(list => list.scrollTo({ top: 300, behavior: 'instant' }));
    await page.evaluate(() => window.openply.review.ctl.store.set({ screen: 'summary' }));
    await call('startReview');
    await atTop('scrolled by hand, then started again');
    // Another game.
    await end();
    await call('loadGame', 'game-2');
    await page.locator('.app[data-screen=summary][data-state=ready]').waitFor();
    await call('startReview');
    await atTop('another game');
    // A scroll by hand stays when the grades are redrawn, as a deeper pass does.
    await page.locator('#moves .ml-body').evaluate(list => list.scrollTo({ top: 100, behavior: 'instant' }));
    await page.evaluate(() => {
      const { ctl } = window.openply.review;
      ctl.updateSettings({ show_time_per_move: !ctl.store.state.settings.show_time_per_move });
    });
    await page.waitForTimeout(400);
    assert.equal(await top(), 100, `${name}: a redraw moved the list`);
    // A review opened on a later move shows that move.
    await page.evaluate(() => window.openply.review.ctl.store.set({ screen: 'summary' }));
    await call('startReview', null, 50);
    await page.waitForFunction(() => document.querySelector('#moves .ml-body').scrollTop > 0);
    return `${name}: starts at the top`;
  } catch (error) {
    await saveFailure(browser, error);
    throw error;
  } finally {
    await page.close();
  }
}

try {
  const runs = [['wide', 'reduce'], ['wide', 'no-preference'], ['classic', 'reduce']];
  for (const line of await Promise.all(runs.map(run => check(...run)))) console.log(line);
} finally {
  await browser.close();
  await server.close();
}
