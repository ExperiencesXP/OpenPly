#!/usr/bin/env node
// Accessibility audit of the browser preview build (`npm run build` first).
//
// Serves `dist/`, opens every top-level screen plus a game review in Chromium, in both themes,
// and runs axe-core's WCAG 2.2 A/AA rules (colour contrast included). It also checks two things
// axe cannot see: that keyboard focus lands on something visible as you Tab through each screen,
// and that nothing keeps animating when the OS asks for reduced motion.
//
//   node tools/a11y-audit.mjs            # fail on any violation
//   node tools/a11y-audit.mjs --report   # print everything, never fail
//
// Exits 1 when a screen has violations, so CI can run it.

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

async function settle(page) {
  await page.waitForLoadState('networkidle').catch(() => {});
  await page.waitForTimeout(400);
}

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
      await settle(page);
      await page.evaluate((t) => {
        document.documentElement.dataset.theme = t;
      }, theme);

      const targets = [...SCREENS.map((name) => ({ name, hash: `#/${name}` }))];
      const firstGame = await page.evaluate(() => {
        const link = document.querySelector('a[href^="#/review/"]');
        return link ? link.getAttribute('href') : null;
      });
      if (firstGame) targets.push({ name: 'review', hash: firstGame });
      const firstOpening = await page.evaluate(() => document.querySelector('a.lr-opening-link')?.getAttribute('href') ?? null);
      if (firstOpening) targets.push({ name: 'opening', hash: firstOpening });

      for (const target of targets) {
        await page.evaluate((hash) => {
          location.hash = hash;
        }, target.hash);
        await settle(page);
        await page.evaluate((t) => {
          document.documentElement.dataset.theme = t;
        }, theme);
        const violations = await axe(page);
        const keys = await keyboard(page);
        const moving = await motion(page);
        const label = `${target.name} (${theme})`;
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
