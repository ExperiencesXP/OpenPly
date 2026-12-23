#!/usr/bin/env node
// Accessibility audit of the browser preview build (`npm run build` first).
//
// Serves `dist/`, opens every top-level screen plus a game review (its summary, the step-through on
// a selected move and the spoiler-free replay), each view of Insights and an opening profile in
// Chromium, in both themes (chosen in Settings > Appearance, as a user would), and runs axe-core's
// WCAG 2.2 A/AA rules (colour contrast included). It also checks two things axe cannot see: that
// keyboard focus lands on something visible as you Tab through each screen, and that nothing keeps
// animating when the OS asks for reduced motion.
//
//   node tools/a11y-audit.mjs            # fail on any violation
//   node tools/a11y-audit.mjs --report   # print everything, never fail
//
// Exits 1 when a screen has violations or cannot be opened, so CI can run it.

import { createServer } from 'node:http';
import { readFile, stat } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), 'dist');
const reportOnly = process.argv.includes('--report');

const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.wasm': 'application/wasm',
  '.json': 'application/json',
  '.woff2': 'font/woff2',
  '.onnx': 'application/octet-stream',
};

function serve() {
  const server = createServer(async (req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname));
    let file = join(root, path);
    if (!file.startsWith(root)) {
      res.writeHead(403).end();
      return;
    }
    try {
      if ((await stat(file)).isDirectory()) file = join(file, 'index.html');
      const body = await readFile(file);
      res.writeHead(200, {
        'content-type': TYPES[extname(file)] ?? 'application/octet-stream',
        'cross-origin-opener-policy': 'same-origin',
        'cross-origin-embedder-policy': 'credentialless',
      });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((done) => server.listen(0, '127.0.0.1', () => done(server)));
}

const SCREENS = ['library', 'insights', 'train', 'train/puzzles', 'analysis', 'import', 'settings'];
const THEMES = ['dark', 'light'];
const TAB_STOPS = 25;
/** How long a screen may take to show its content. Generous, because CI machines can be busy. */
const READY_TIMEOUT = 30_000;

async function settle(page) {
  await page.waitForLoadState('networkidle').catch(() => {});
  await page.waitForTimeout(400);
}

/** Opens a route and waits until the shell shows it, and until `ready` (a selector) is visible. */
async function open(page, hash, ready) {
  await page.evaluate((next) => {
    location.hash = next;
  }, hash);
  const route = hash.slice(2).split(/[/?]/)[0];
  await page.locator(`[data-route="${route}"]`).waitFor({ timeout: READY_TIMEOUT });
  if (ready) await page.locator(ready).first().waitFor({ timeout: READY_TIMEOUT });
}

/** Picks the theme in Settings > Appearance: the app writes its stored theme back on every render. */
async function selectTheme(page, theme) {
  await open(page, '#/settings?section=appearance');
  const choice = `#set-appearance [data-key="theme"][data-value="${theme}"]`;
  await page.locator(choice).click({ timeout: READY_TIMEOUT });
  await page.locator(`html[data-theme="${theme}"] ${choice}[aria-pressed="true"]`).waitFor({ timeout: READY_TIMEOUT });
}

/** Opens the page of a library row's link that matches `selector`: the first one, or the one at `index`. */
async function openFromLibrary(page, selector, ready, index = 0) {
  await open(page, '#/library', '.lib-row');
  const link = page.locator(`.lib-row ${selector}`).nth(index);
  await open(page, await link.getAttribute('href', { timeout: READY_TIMEOUT }), ready);
}

const SUMMARY = '#appRoot[data-state="ready"][data-screen="summary"] #summary [data-action="startSpoilerFree"]';

/** Every audited screen, in order. Each one opens itself, and throws when it cannot. */
const TARGETS = [
  ...SCREENS.map((name) => ({ name, open: (page) => open(page, `#/${name}`, name === 'library' ? '.lib-row' : undefined) })),
  ...['openings', 'tactics', 'time', 'progress'].map((view) => ({
    name: `insights/${view}`,
    open: (page) => open(page, `#/insights/${view}`, `#insBody[data-view="${view}"] .ins-sec`),
  })),
  { name: 'review summary', open: (page) => openFromLibrary(page, 'a.lr-main', SUMMARY) },
  {
    name: 'hidden replay',
    open: async (page) => {
      await openFromLibrary(page, 'a.lr-main', SUMMARY);
      await page.locator(SUMMARY).click({ timeout: READY_TIMEOUT });
      await page.locator('#appRoot[data-screen="review"][data-spoiler="yes"]').waitFor({ timeout: READY_TIMEOUT });
    },
  },
  {
    name: 'review',
    open: async (page) => {
      // Not the game replayed above: one with a review in progress skips its summary.
      await openFromLibrary(page, 'a.lr-main', SUMMARY, 1);
      await page.locator('#controls [data-action="startReview"]').click({ timeout: READY_TIMEOUT });
      // The review opens before the first move. Select one on a striped row: the current row has its own colours.
      const move = '#appRoot[data-screen="review"] .ml-cell[data-ply="3"]';
      await page.locator(move).click({ timeout: READY_TIMEOUT });
      await page.locator(`${move}.is-current`).waitFor({ timeout: READY_TIMEOUT });
      await page.mouse.move(0, 0); // a hovered row is painted differently
    },
  },
  { name: 'opening', open: (page) => openFromLibrary(page, 'a.lr-opening-link', '.opening-head ~ .view-body .player-panel') },
];

async function axe(page) {
  await page.addScriptTag({ path: require.resolve('axe-core/axe.min.js') });
  return page.evaluate(async () => {
    const result = await window.axe.run(document, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'] },
      resultTypes: ['violations'],
    });
    return result.violations.map((v) => ({
      id: v.id,
      impact: v.impact,
      help: v.help,
      nodes: v.nodes.slice(0, 5).map((n) => ({ target: n.target.join(' '), summary: n.failureSummary })),
      count: v.nodes.length,
    }));
  });
}

/** Tabs through the screen; every stop must be a visible element with a visible focus style. */
async function keyboard(page) {
  const problems = [];
  await page.evaluate(() => document.activeElement?.blur());
  for (let i = 0; i < TAB_STOPS; i += 1) {
    await page.keyboard.press('Tab');
    const stop = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      const rect = el.getBoundingClientRect();
      const style = getComputedStyle(el);
      const outline = style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0;
      const ring = style.boxShadow && style.boxShadow !== 'none';
      return {
        label: `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ''}${el.className && typeof el.className === 'string' ? `.${el.className.split(' ')[0]}` : ''}`,
        visible: rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden',
        indicated: outline || ring || el.matches(':focus-visible') === false,
      };
    });
    if (stop === null) break;
    if (!stop.visible) problems.push(`focus moved to an invisible element (${stop.label})`);
    else if (!stop.indicated) problems.push(`no visible focus indicator on ${stop.label}`);
  }
  return [...new Set(problems)];
}

/** With reduced motion requested, no CSS animation or transition may run longer than 0.01s. */
async function motion(page) {
  return page.evaluate(() => {
    const long = (value) =>
      value.split(',').some((part) => {
        const s = part.trim();
        const n = parseFloat(s);
        return s.endsWith('ms') ? n > 10 : n > 0.01;
      });
    const found = new Set();
    for (const el of document.querySelectorAll('body *')) {
      const style = getComputedStyle(el);
      const animated = style.animationName !== 'none' && long(style.animationDuration);
      const moving = style.transitionProperty !== 'none' && long(style.transitionDuration);
      if (animated || moving) found.add(`${el.tagName.toLowerCase()}.${String(el.className).split(' ')[0]}`);
      if (found.size >= 10) break;
    }
    return [...found].map((what) => `still animates under reduced motion: ${what}`);
  });
}

async function main() {
  const { chromium } = require('playwright');
  const server = await serve();
  const base = `http://127.0.0.1:${server.address().port}/`;
  const browser = await chromium.launch();
  let failures = 0;
  try {
    for (const theme of THEMES) {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 860 },
        reducedMotion: 'reduce',
        colorScheme: theme,
      });
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      await page.goto(`${base}?games=40#/library`);
      await page.locator('html[data-ready="true"]').waitFor({ timeout: READY_TIMEOUT });
      await selectTheme(page, theme);

      for (const target of TARGETS) {
        const label = `${target.name} (${theme})`;
        try {
          await target.open(page);
        } catch (error) {
          console.log(`FAIL ${label}`);
          console.log(`     could not open this screen: ${error.message}`);
          failures += 1;
          continue;
        }
        await settle(page);
        const shown = await page.evaluate(() => document.documentElement.dataset.theme);
        if (shown !== theme) {
          console.log(`FAIL ${label}`);
          console.log(`     the app shows the ${shown} theme`);
          failures += 1;
          continue;
        }
        const violations = await axe(page);
        const keys = await keyboard(page);
        const moving = await motion(page);
        const total = violations.length + keys.length + moving.length;
        console.log(`${total === 0 ? 'ok  ' : 'FAIL'} ${label}`);
        for (const v of violations) {
          console.log(`     [${v.impact}] ${v.id}: ${v.help} (${v.count} node${v.count === 1 ? '' : 's'})`);
          for (const node of v.nodes) console.log(`        ${node.target}`);
        }
        for (const problem of [...keys, ...moving]) console.log(`     ${problem}`);
        failures += total;
      }
      for (const error of errors) {
        console.log(`FAIL page error (${theme}): ${error}`);
        failures += 1;
      }
      await context.close();
    }
  } finally {
    await browser.close();
    server.close();
  }
  if (failures > 0 && !reportOnly) {
    console.log(`\n${failures} accessibility problem(s).`);
    process.exit(1);
  }
}

await main();
