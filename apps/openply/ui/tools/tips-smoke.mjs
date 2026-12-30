// First-time tips: the tip line covers nothing, stays away once answered or turned off, the tour walks
// the screens and comes back, and the Faster analysis switches store their settings.
// Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
const shots = process.env.SHOTS;
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js');
let browser;

const ready = (page) => page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
const settings = (page) => page.evaluate(() => window.openply.review.store.state.settings);
const shot = async (page, name) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };

async function accessible(page, selector) {
  if (!await page.evaluate(() => 'axe' in window)) await page.addScriptTag({ path: axePath });
  for (const theme of ['light', 'dark']) {
    await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
    // Colours fade to the new theme: flush layout, then measure once transitions have settled.
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running' || a.effect?.getTiming().iterations === Infinity));
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(r)));
    const found = await page.evaluate(async (target) => (await window.axe.run(target)).violations
      .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`), selector);
    assert.deepEqual(found, [], `${selector} in the ${theme} theme`);
  }
}

async function open(locale, viewport, query = '&tips') {
  const context = await browser.newContext({ viewport, reducedMotion: 'reduce', locale });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  await page.goto(`${base}?games=12${query}#/library`);
  await ready(page);
  return page;
}

async function run(locale, viewport) {
  const name = `${locale}-${viewport.width}`;
  const page = await open(locale, viewport);
  const tip = page.locator('#tip');
  await tip.waitFor();
  await shot(page, `${name}-welcome`);
  const layout = await page.evaluate(() => {
    const bar = document.querySelector('#tip').getBoundingClientRect();
    const view = document.querySelector('#view-library').getBoundingClientRect();
    const nav = document.querySelector('#nav').getBoundingClientRect();
    return { gap: view.top - bar.bottom, right: bar.right, bottom: view.bottom, limit: document.querySelector('#shell').dataset.nav === 'bar' ? nav.top : innerHeight };
  });
  assert.ok(Math.abs(layout.gap) < 1.5, `${name}: the screen starts below the tip`);
  assert.ok(layout.right <= viewport.width + 1 && layout.bottom <= layout.limit + 1, `${name}: tip and screen fit`);
  assert.equal(await page.evaluate(() => document.querySelector('#tip').contains(document.activeElement)), false, 'a tip takes no focus');
  await accessible(page, '#tip');

  // The tour.
  await tip.locator('[data-tip="act"]').click();
  const card = page.locator('.tour-card');
  await card.waitFor();
  await accessible(page, '.tour-card');
  for (const route of ['import', 'library', 'insights', 'train', 'analysis', 'settings']) {
    await page.locator(`#shell[data-route="${route}"]`).waitFor();
    await page.waitForFunction((r) => {
      const n = document.querySelector(`[data-nav-route="${r}"]`)?.getBoundingClientRect();
      const s = document.querySelector('.tour-spot')?.getBoundingClientRect();
      return Boolean(n && s && Math.abs(n.left - s.left) < 2 && Math.abs(n.top - s.top) < 2);
    }, route);
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running' || a.effect?.getTiming().iterations === Infinity));
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    const state = await page.evaluate((r) => {
      const c = document.querySelector('.tour-card').getBoundingClientRect();
      const n = document.querySelector(`[data-nav-route="${r}"]`).getBoundingClientRect();
      const s = document.querySelector('.tour-spot').getBoundingClientRect();
      return {
        focus: document.querySelector('.tour-card').contains(document.activeElement),
        fits: c.left >= 0 && c.top >= 0 && c.right <= innerWidth + 1 && c.bottom <= innerHeight + 1,
        on: Math.abs(n.left - s.left) < 2 && Math.abs(n.top - s.top) < 2,
        covers: c.left < n.right && c.right > n.left && c.top < n.bottom && c.bottom > n.top,
      };
    }, route);
    assert.deepEqual(state, { focus: true, fits: true, on: true, covers: false }, `${name}: tour at ${route}`);
    if (route === 'train') await shot(page, `${name}-tour`);
    await card.locator('[data-tour="next"]').click();
  }
  await page.locator('#shell[data-route="library"]').waitFor();
  assert.equal(await card.count(), 0);

  // Each screen gives its own tip once; an answered tip stays away after a restart.
  await tip.waitFor();
  await tip.locator('[data-tip="ok"]').click();
  assert.equal(await tip.isHidden(), true);
  await page.reload();
  await ready(page);
  assert.equal(await tip.isHidden(), true, 'answered tips do not return');

  // Faster analysis.
  await page.evaluate(() => window.openply.tips.openSpeed());
  await page.locator('.speed-card').waitFor();
  await shot(page, `${name}-speed`);
  await accessible(page, '.speed-card');
  const before = await settings(page);
  assert.equal(before.cloud_evals, false);
  for (const id of ['threads', 'depth', 'cloud']) {
    await page.locator(`[data-speed="${id}"]`).click();
    await page.locator(`[data-speed="${id}"][aria-checked="true"]`).waitFor();
  }
  let now = await settings(page);
  assert.deepEqual([now.engine_threads, now.analysis_depth, now.cloud_evals], [4, 'fast', true]);
  for (const id of ['threads', 'depth', 'cloud']) {
    await page.locator(`[data-speed="${id}"]`).click();
    await page.locator(`[data-speed="${id}"][aria-checked="false"]`).waitFor();
  }
  now = await settings(page);
  assert.deepEqual([now.engine_threads ?? null, now.analysis_depth, now.cloud_evals], [null, before.analysis_depth, false]);
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('.speed-card').count(), 0);

  // Off from the tip line, on again in Settings.
  await page.evaluate(() => { location.hash = '#/insights'; });
  await tip.waitFor();
  await tip.locator('[data-tip="off"]').click();
  await page.evaluate(() => { location.hash = '#/train'; });
  await page.locator('#shell[data-route="train"]').waitFor();
  assert.equal(await tip.isHidden(), true);
  await page.evaluate(() => { location.hash = '#/settings?section=tips'; });
  const toggle = page.locator('[data-action="toggleTips"]');
  assert.equal(await toggle.getAttribute('aria-checked'), 'false');
  await shot(page, `${name}-settings`);
  await toggle.click();
  assert.equal(await toggle.getAttribute('aria-checked'), 'true');
  await page.locator('[data-action="restartTips"]').click();
  await tip.waitFor();
  assert.deepEqual(page.errors, []);
  await page.context().close();
}

// A long analysis brings up the speed tip, also in place of the welcome.
async function slowAnalysis() {
  const page = await open('en', { width: 1280, height: 860 }, '&tips');
  await page.locator('#tip').waitFor();
  await page.evaluate(() => {
    const tips = window.openply.tips;
    tips.slow = true;
    tips.pick();
  });
  assert.match(await page.locator('#tip').innerText(), /Analysis taking a while/);
  await shot(page, 'en-1280-slow');
  await page.locator('[data-tip="act"]').click();
  await page.locator('.speed-card').waitFor();
  await page.context().close();
}

try {
  browser = await launch();
  if (shots) await mkdir(shots, { recursive: true });
  await Promise.all([
    run('en', { width: 1280, height: 860 }),
    run('de', { width: 390, height: 750 }),
    run('es', { width: 360, height: 560 }),
    slowAnalysis(),
  ]);
  const plain = await open('en', { width: 1280, height: 860 }, '');
  assert.equal(await plain.locator('#tip').isHidden(), true, 'the preview shows no tips unless asked');
  console.log('Tips cover nothing and stay away once answered; the tour and Faster analysis work.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
