// Run from the UI directory after npm run build.
// The panel beside the analysis board stays still while the board moves.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

// The sample game, whose positions the preview has engine results for.
const LINE = '1. e4 c5 2. Bc4 d6 3. f4 Nc6 4. Nf3 Bg4 5. O-O Nf6 6. Qe1 Bxf3 7. Rxf3 Nd4 8. Rc3 b5 *';
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  await Promise.all([[1440, 900, false], [1440, 900, true], [1100, 700, true]].map(async ([width, height, review]) => {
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
  }));
  console.log('The analysis panel stays still while the board moves.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
