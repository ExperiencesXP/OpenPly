// Removing a linked account: the dialog asks which of its games leave the library too.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const shots = process.env.SHOTS;
const browser = await launch();
let page;
try {
  for (const [width, height, pick] of [[1280, 800, 'none'], [1024, 560, 'own'], [390, 750, 'all']]) {
    page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(10_000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    // The demo player and one of their opponents are both linked: some games belong to both.
    await page.addInitScript((key) => {
      if (localStorage.getItem(key)) return;
      const now = Date.now();
      const account = (username) => ({ platform: 'lichess', username, synced_until: now, last_sync_at: now, enabled: true, is_owner: true });
      localStorage.setItem(key, JSON.stringify([account('thibault'), account('brile50')]));
    }, 'openply.preview.accounts.v1');
    await page.goto(`${server.resolvedUrls.local[0]}?games=400#/import`, { waitUntil: 'commit' });
    const remove = page.locator('#view-import .acct-remove').first();
    await remove.waitFor();
    await remove.click();
    const dialog = page.getByRole('dialog', { name: /^Remove / });
    await dialog.waitFor();
    if (shots) await page.screenshot({ path: `${shots}/remove-account-${width}.png` });
    assert.ok(await dialog.locator('input[value=none]').isChecked(), 'keeping the games is preselected');
    const box = await dialog.boundingBox();
    assert.ok(box && box.x >= 0 && box.y >= 0 && box.x + box.width <= width && box.y + box.height <= height, `dialog inside ${width}x${height}`);
    await page.keyboard.press('Escape');
    assert.equal(await dialog.count(), 0);
    assert.equal(await page.locator('#view-import .acct-item').count(), 2, 'Escape removes nothing');
    await remove.click();
    const choice = dialog.locator(`input[value=${pick}]`);
    await choice.check();
    await dialog.getByRole('button', { name: 'Remove account' }).click();
    await page.waitForFunction(() => document.querySelectorAll('#view-import .acct-item').length === 1);
    assert.equal(await dialog.count(), 0);
    // The opponent only ever met this player, so its dialog shows what became of the shared games.
    await remove.click();
    await dialog.waitFor();
    const choices = await dialog.locator('input[name=games]').evaluateAll((inputs) => inputs.map((input) => input.value));
    assert.deepEqual(choices, pick === 'all' ? [] : ['none', 'own'], `after ${pick}`);
    assert.deepEqual(errors, []);
    await page.close();
  }
  console.log('remove account smoke passed');
} catch (error) {
  await saveFailure(browser, error).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await server.close();
}
