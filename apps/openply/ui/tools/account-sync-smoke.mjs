// A failed account sync: the reason stands beside its icon, fits a narrow window, and the other
// accounts still sync. Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
const shots = process.env.SHOTS;
let browser;

async function run(locale, width, expected) {
  const name = `${locale}-${width}`;
  const context = await browser.newContext({ viewport: { width, height: 800 }, reducedMotion: 'reduce', locale });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  await page.goto(`${base}?games=12&accounts=0#/import`);
  await page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
  await page.evaluate(async () => {
    const { accounts } = window.openply;
    await accounts.link('chesscom', 'offline-example', false);
    await accounts.link('lichess', 'example-player', false);
    await accounts.syncLinkedAccounts();
  });
  const failed = page.locator('.acct-res.is-warn:visible');
  await failed.waitFor();
  assert.ok((await failed.innerText()).startsWith(expected), `${name}: the reason is in the language of the page`);
  assert.equal(await page.locator('.acct-res.is-ok:visible').count(), 1, `${name}: the other account synced`);
  for (const line of await page.locator('.acct-res:visible').all()) {
    const box = await line.evaluate((el) => {
      const rect = (part) => { const { left, right, top, height } = part.getBoundingClientRect(); return { left, right, top, height }; };
      return { icon: rect(el.querySelector('svg')), text: rect(el.querySelector('span')) };
    });
    assert.ok(box.text.left >= box.icon.right, `${name}: the text is right of the icon`);
    assert.ok(box.icon.top >= box.text.top - 1 && box.icon.top + box.icon.height <= box.text.top + box.text.height + 4, `${name}: icon and text share a line`);
    assert.ok(box.text.right <= width, `${name}: the text fits`);
  }
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name}: no sideways scrolling`);
  if (shots) await page.locator('.acct-list:visible').screenshot({ path: join(shots, `accounts-${name}.png`) });
  await context.close();
}

try {
  browser = await launch();
  await run('en-US', 360, 'Chess.com could not be reached');
  await run('de-DE', 360, 'Chess.com ist nicht erreichbar');
  await run('es-ES', 1280, 'No se puede acceder a Chess.com');
  console.log('account sync smoke passed');
} catch (error) {
  await saveFailure(browser, 'account-sync');
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
