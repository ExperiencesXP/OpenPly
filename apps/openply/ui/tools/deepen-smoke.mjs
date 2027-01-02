// The Deepen buttons: a choice of depths in the Library and in the review, by mouse and keyboard.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const shots = process.env.SHOTS;
const browser = await launch();
let page;
try {
  for (const [width, height] of [[1280, 800], [1024, 560], [390, 750]]) {
    page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(10_000);
    // A quick pass over everything: nothing continues by itself, so depth 12 stays until Deepen.
    await page.addInitScript((key) => {
      const now = JSON.parse(localStorage.getItem(key) ?? '{}');
      localStorage.setItem(key, JSON.stringify({ ...now, analysis_depth: 'fast' }));
    }, 'openply.preview.settings.v2');
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    const menu = page.locator('.depth-menu');
    const shot = async (name) => { if (shots) await page.screenshot({ path: `${shots}/${name}-${width}.png` }); };
    const inWindow = async () => {
      const box = await menu.boundingBox();
      assert.ok(box && box.x >= 0 && box.y >= 0 && box.x + box.width <= width && box.y + box.height <= height, `menu inside ${width}x${height}: ${JSON.stringify(box)}`);
    };

    await page.goto(`${server.resolvedUrls.local[0]}?games=40#/library`, { waitUntil: 'commit' });
    const row = page.locator('[data-action=deepenRow][aria-haspopup=menu]').first();
    await row.waitFor();
    const id = await row.getAttribute('data-id');
    await row.click();
    await inWindow();
    assert.deepEqual(await menu.locator('.tm-label').allTextContents(), ['Deepen to depth 18', 'Deepen to depth 24']);
    await shot('library');
    await row.click();
    assert.equal(await menu.count(), 0, 'a second click on the button closes the menu');

    // The selected games get the same choice, with how many games each depth covers.
    await page.locator(`[data-action=selectRow][data-id="${id}"]`).first().click();
    const batch = page.locator('[data-action=batchDeepen]');
    await batch.click();
    await inWindow();
    assert.equal(await menu.locator('.tm-item').count(), 2);
    await shot('batch');
    await page.keyboard.press('Escape');
    assert.equal(await menu.count(), 0);
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.action), 'batchDeepen', 'Escape returns to the button');

    await page.goto(`${server.resolvedUrls.local[0]}?games=40#/review/${id}`, { waitUntil: 'commit' });
    await page.reload({ waitUntil: 'commit' });
    const deepen = page.locator('.an-deepen[data-action=deepen]');
    await deepen.waitFor();
    await deepen.focus();
    await page.keyboard.press('Enter');
    await inWindow();
    await shot('review');
    assert.ok(await menu.locator('.tm-item').first().evaluate((el) => el === document.activeElement));
    await page.keyboard.press('ArrowDown');
    assert.ok(await menu.locator('.tm-item').nth(1).evaluate((el) => el === document.activeElement));
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Enter');
    await page.getByText('Deepening to depth 18').first().waitFor();
    // The engine light follows the work and goes green after the last game.
    await page.locator('#navEngine[data-health=busy]').waitFor({ state: 'attached' });
    await page.locator('#navEngine[data-health=ready]').waitFor({ state: 'attached', timeout: 60_000 });
    assert.equal(await menu.count(), 0);

    // A game analysed from the list shows its accuracy there as soon as it is done.
    await page.goto(`${server.resolvedUrls.local[0]}?games=40#/library`, { waitUntil: 'commit' });
    await page.reload({ waitUntil: 'commit' });
    const start = page.locator('[data-action=analyseRow]').first();
    await page.locator('.lib-row').first().waitFor();
    for (let i = 0; i < 20 && !(await start.count()); i++) {
      await page.locator('#libScroll').evaluate((el) => el.scrollBy(0, 200));
      await page.waitForTimeout(100);
    }
    const fresh = await start.getAttribute('data-id');
    const cells = page.locator(`.lib-row:has([data-action=selectRow][data-id="${fresh}"])`).first();
    assert.equal(await cells.locator('.lr-acc.is-none').count(), 1);
    await start.click();
    await cells.locator('.st-done').waitFor({ timeout: 60_000 });
    await cells.locator('.lr-acc:not(.is-none)').waitFor({ state: 'attached' });
    assert.deepEqual(errors, []);
    await page.close();
  }
  console.log('deepen smoke passed');
} catch (error) {
  await saveFailure(browser, error).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await server.close();
}
