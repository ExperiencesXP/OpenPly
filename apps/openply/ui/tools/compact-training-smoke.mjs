import assert from 'node:assert/strict';
import { launch } from './smoke-browser.mjs';
import { preview } from 'vite';
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 640 } });
  page.setDefaultTimeout(30_000);
  const open = (route, locale = 'de') => page.goto(server.resolvedUrls.local[0] + '?games=3&locale=' + locale + '#/' + route);
  await open('import');
  await page.fill('#impText', '[Event "Test"]\n[White "White"]\n[Black "Black"]\n\n1. e4 e5 *');
  await page.click('#impGo');
  await page.waitForSelector('.ir-actions');
  const buttons = page.locator('.ir-actions button');
  assert.equal(await buttons.count(), 3);
  assert.ok(await buttons.evaluateAll(items => items.every(b => b.getBoundingClientRect().right <= innerWidth)));

  for (const locale of ['de', 'es']) {
    await open('review/game-3?ply=1', locale);
    await page.waitForSelector('#appRoot[data-state="ready"]');
    const bar = page.locator('.pbar:has(.pl-material)');
    for (let i = 0; i < 60 && !(await bar.count()); i++) {
      const before = await page.evaluate(() => window.openply.review.store.state.ply);
      await page.keyboard.press('ArrowRight');
      await page.waitForFunction(prev => {
        const { ply, bundle } = window.openply.review.store.state;
        return ply !== prev || ply >= (bundle?.game?.moves?.length ?? 0);
      }, before);
      await page.evaluate(() => new Promise(done => requestAnimationFrame(done)));
    }
    assert.ok(await bar.evaluate(el => {
      const rect = selector => el.querySelector(selector).getBoundingClientRect();
      return rect('.pl-name').width > 0 && rect('.pl-material').right <= rect('.pl-clock').left;
    }), locale);
  }

  await open('train/puzzles', 'en');
  await page.focus('#train-tab-puzzles');
  for (const [arrow, section] of [['ArrowRight', 'woodpecker'], ['ArrowLeft', 'puzzles'], ['End', 'clock']]) {
    await page.keyboard.press(arrow);
    await page.waitForSelector(`#train-tab-${section}[aria-selected="true"]:focus`);
  }
  await page.selectOption('.trainer [data-action="pick-drill"]', 'curated:clock-scramble-backrank');
  const input = page.locator('.trainer .puzzle-entry input');
  await input.fill('invalid');
  await input.press('Enter');
  await page.waitForSelector('.trainer .puzzle-notice:not(:empty)');
  for (const move of ['Rxd8', 'd1d8']) {
    await input.fill(move);
    await input.press('Enter');
    await page.waitForSelector('[data-action="clear-move"]:focus');
    if (move === 'Rxd8') await page.keyboard.press('Enter');
  }
  const submit = page.locator('.trainer [data-action="submit"]');
  for (let i = 0; i < 15 && !(await submit.evaluate(el => el === document.activeElement)); i++) {
    await page.keyboard.press('Tab');
  }
  await page.keyboard.press('Enter');
  await page.waitForSelector('.trainer [data-action="retry"]');
} finally {
  await browser.close();
  await server.close();
}
