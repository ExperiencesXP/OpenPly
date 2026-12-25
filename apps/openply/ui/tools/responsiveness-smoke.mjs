// Run after npm run build. Optionally pass a second build directory to measure it first.
// Timings include synchronous layout. Only behaviour determines whether the check passes.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

function report(name, samples) {
  samples.sort((a, b) => a - b);
  const ms = p => samples[Math.ceil(samples.length * p) - 1].toFixed(2);
  console.log(`${name} (${samples.length} samples)  median ${ms(0.5)} ms  p95 ${ms(0.95)} ms`);
}

async function review(page, url, baseline) {
  await page.goto(`${url}?games=3#/review/game-3?ply=1`);
  await page.locator('#graph .g-cursor').waitFor({ state: 'attached' });
  const result = await page.evaluate(async () => {
    const { ctl, store } = window.openply.review;
    const { gameId, bundle } = store.state;
    const n = bundle.game.moves.length;
    const moves = [], ticks = [];
    // Bracket goto's frame callback and the store notification, excluding the wait for vsync.
    for (let i = 1; i < 2 * n; i++) {
      const ply = i < n ? i + 1 : 2 * n - i - 1;
      let start;
      requestAnimationFrame(() => { start = performance.now(); });
      ctl.goto(ply);
      await new Promise(requestAnimationFrame);
      void document.body.offsetHeight;
      moves.push(performance.now() - start);
      if (store.state.ply !== ply) throw new Error(`Missed ply ${ply}`);
    }
    const progress = index => ctl.onProgress({ gameId, status: 'running', pass: 2, depth: 24, index, total: 100 });
    progress(0);
    await new Promise(requestAnimationFrame);
    const stop = document.querySelector('#topbar .an-stop');
    stop.focus();
    for (let i = 1; i <= 60; i++) {
      await new Promise(requestAnimationFrame);
      const start = performance.now();
      progress(i);
      await Promise.resolve();
      void document.body.offsetHeight;
      ticks.push(performance.now() - start);
    }
    const focused = document.activeElement === stop;
    // Both changes reach the store in the same turn.
    progress(74);
    ctl.startReview(null, 9);
    await new Promise(requestAnimationFrame);
    return { moves, ticks, focused };
  });
  report('Review navigation', result.moves);
  report('Engine progress', result.ticks);
  if (!baseline) assert.ok(result.focused, 'progress replaced the focused stop button');
  assert.match(await page.locator('#topbar .an-text').textContent(), /75%/);
  assert.equal(await page.locator('#moves [aria-current]').getAttribute('data-ply'), '9');
  const width = await page.locator('#graph .chart-svg').evaluate(el => el.clientWidth);
  await page.setViewportSize({ width: 1080, height: 680 });
  await page.waitForFunction(previous => ['graph', 'strip'].every(id => {
    const host = document.querySelector(`#${id} .chart-svg`);
    const svg = host.querySelector('svg');
    return svg && host.clientWidth > 0 && host.clientWidth !== previous && +svg.getAttribute('width') === host.clientWidth &&
      +svg.getAttribute('height') === host.clientHeight;
  }), width);
}

async function library(page, url) {
  await page.goto(`${url}?games=20000#/library`);
  await page.waitForFunction(() => window.openply?.library.viewRows.length === 20000);
  await page.locator('.lb-all').click();
  await page.locator('.lib-row.is-picked').first().waitFor();
  const times = await page.evaluate(async () => {
    const el = document.getElementById('libScroll');
    const samples = [];
    const height = document.querySelector('.lib-row').offsetHeight;
    // Capture before the app's scroll listener, then measure after it updates the rows.
    await new Promise(requestAnimationFrame);
    const listeners = new AbortController();
    const { signal } = listeners;
    let start;
    el.addEventListener('scroll', () => { start = performance.now(); }, { capture: true, signal });
    el.addEventListener('scroll', () => {
      void el.offsetHeight;
      samples.push(performance.now() - start);
    }, { signal });
    for (let i = 1; i <= 48; i++) {
      el.scrollTop = i * height;
      await new Promise(requestAnimationFrame);
    }
    listeners.abort();
    return samples;
  });
  assert.equal(times.length, 48);
  report('Library scroll with all 20,000 games selected', times);
  // Cross a page boundary. Newly loaded rows must keep selection and keyboard navigation.
  await page.locator('#libScroll').evaluate(el => { el.scrollTop = el.scrollHeight; });
  await page.waitForFunction(() => window.openply.library.items.length > 100);
  await page.locator('.lib-row[data-index="99"] .lr-main').focus();
  await page.keyboard.press('ArrowDown');
  await page.locator('.lib-row[data-index="100"].is-picked .lr-main:focus').waitFor();
  assert.equal(await page.locator('.lr-main').evaluateAll(nodes => nodes.filter(n => n.tabIndex === 0).length), 1);
}

let browser;
try {
  browser = await launch();
  console.log(`Chromium ${browser.version()}`);
  for (const outDir of [...process.argv.slice(2), 'dist']) {
    console.log(outDir);
    const server = await preview({ build: { outDir }, preview: { host: '127.0.0.1', port: 0 } });
    try {
      for (const check of [review, library]) {
        const page = await browser.newPage({ viewport: { width: 1366, height: 840 }, reducedMotion: 'reduce' });
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await check(page, server.resolvedUrls.local[0], outDir !== 'dist');
        assert.deepEqual(errors, []);
        await page.close();
      }
    } finally {
      await server.close();
    }
  }
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
}
