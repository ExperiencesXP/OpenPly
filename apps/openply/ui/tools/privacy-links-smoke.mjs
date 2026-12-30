import assert from 'node:assert/strict';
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
  console.log('Stockfish checks and external links passed.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
