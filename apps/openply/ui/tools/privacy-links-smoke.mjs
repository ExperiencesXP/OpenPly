import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;
try {
  browser = await launch();
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  await page.context().route('**/*', route =>
    route.request().url().startsWith(base) ? route.continue() : route.abort());
  await page.goto(`${base}?games=3&engine=missing#/settings?section=engine`);
  await page.waitForFunction(() => window.openply?.source);
  await page.locator('[data-check-stockfish]').click();
  await page.getByText('No newer releases found.').waitFor();

  await page.locator('[data-jump=voice]').click();
  await page.locator('[data-panel=kokoro]').click();
  const source = page.locator('.vm-licence a').first();
  // Observe the browser default without following a real external URL.
  await page.evaluate(() => {
    window.opened = [];
    window.addEventListener('click', event => {
      if (!event.target.closest('a[target="_blank"]')) return;
      window.handled = event.defaultPrevented;
      event.preventDefault();
    });
  });
  await source.click();
  assert.equal(await page.evaluate(() => window.handled), false);
  await page.evaluate(() => {
    window.openply.source.openExternalLink = async url => { window.opened.push(url); };
  });
  const delegated = async link => {
    const href = await link.getAttribute('href');
    await link.click();
    assert.equal(await page.evaluate(() => window.handled), true);
    assert.equal(await page.evaluate(() => window.opened.pop()), href);
  };
  await delegated(source);
  await page.locator('[data-panel=piper]').click();
  await delegated(page.locator('.vm-meta a').first());
  await page.evaluate(() => { location.hash = '#/analysis'; });
  await delegated(page.locator('#anExplorer .ox-source').first());
  // OpenPly's own pages, which the desktop has on its list of approved links.
  const approved = await readFile(new URL('../../src-tauri/src/wikibooks.rs', import.meta.url), 'utf8');
  await page.evaluate(() => { location.hash = '#/settings?section=about'; });
  const own = page.locator('#set-about a[target=_blank]');
  await own.first().waitFor();
  assert.equal(await own.count(), 4);
  for (const link of await own.all()) {
    assert.ok(approved.includes(`"${await link.getAttribute('href')}"`), 'the desktop opens this page');
    await delegated(link);
  }
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/about.png` });
  console.log('Stockfish checks and external links passed.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
