// Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(30_000);
  const open = route => page.goto(`${server.resolvedUrls.local[0]}?games=3#/${route}`);
  const click = selector => page.locator(selector).first().click();
  const dialog = page.locator('.line-study[open]');
  const checkBoard = async () => {
    const box = await dialog.locator('.ls-board').boundingBox();
    assert.ok(box.width > 150 && Math.abs(box.width - box.height) < 1);
    assert.ok(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth));
  };

  await open('review/game-1');
  await click('.practice-row');
  await click('[data-action=retryHint]');
  await click('[data-action=retryReveal]');
  await click('[data-coach-menu=coachMoreMenu]');
  await click('#coachMoreMenu [data-action=studyLines]');
  await checkBoard();
  await click('[data-line="1"]');
  await page.keyboard.press('End');
  assert.match(await dialog.locator('h3').innerText(), /^Best/);
  await page.keyboard.press('Escape');
  await click('[data-action=practiceMove]:visible:not(.practice-row)');
  await page.locator('[data-action=retryHint]').waitFor();

  await open('analysis');
  const fen = () => page.locator('#anFen').inputValue();
  const before = await fen();
  await click('[data-study-lines]');
  await page.keyboard.press('ArrowRight');
  assert.equal(await fen(), before);
  await page.setViewportSize({ width: 390, height: 750 });
  await checkBoard();
  await click('[data-do=flip]');
  await click('[data-do=insert]');
  assert.notEqual(await fen(), before);
  assert.equal((await fen()).split(' ')[5], '2');
  assert.deepEqual(errors, []);
  console.log('Practice, coach and analysis preview passed.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
