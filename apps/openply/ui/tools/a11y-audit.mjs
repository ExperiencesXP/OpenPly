#!/usr/bin/env node
// Accessibility audit of the browser preview build (`npm run build` first).
//
// Serves `dist/` and audits top-level screens, Insights views, opening profile, review states,
// open coach answers, solved/missed exercises, board editor, engine setup, archive copy failure
// start screen, empty/loading/error states, every menu/popover, and every dialog's name, initial
// focus, focus trap, Escape handling, and focus return — in both themes, in `es` and `de`, at
// 1280x860, 390x750 and 360x560, and at 200% text size.
//
// Runs axe-core's WCAG 2.2 A/AA rules plus `landmark-main-is-top-level` and `aria-allowed-role`
// (no rules hidden, no exclusions), along with keyboard focus visibility and reduced-motion checks.
//
//   node tools/a11y-audit.mjs                      # run everything, fail on any violation
//   node tools/a11y-audit.mjs --report             # print everything, never fail
//   node tools/a11y-audit.mjs --suite dialogs      # run one suite (core|dialogs|states|responsive)
//
// Exits 1 when any check fails or cannot be opened, so CI can run it.

import { createServer } from 'node:http';
import { readFile, stat } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), 'dist');
const reportOnly = process.argv.includes('--report');
const suiteArgIndex = process.argv.indexOf('--suite');
const onlySuite = suiteArgIndex >= 0 ? process.argv[suiteArgIndex + 1] : null;
const axePath = require.resolve('axe-core/axe.min.js');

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
const SUMMARY = '#appRoot[data-state="ready"][data-screen="summary"] #summary [data-action="startSpoilerFree"]';

async function settle(page) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await page.waitForFunction(
    () => document.getAnimations().every((a) => a.playState !== 'running' || a.effect?.getTiming().iterations === Infinity),
    undefined,
    { timeout: READY_TIMEOUT },
  );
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

async function openReviewStep(page, ply = 3, gameIndex = 1) {
  await open(page, '#/library', '.lib-row');
  const href = await page.locator('.lib-row a.lr-main').nth(gameIndex).getAttribute('href', { timeout: READY_TIMEOUT });
  const gameId = href.replace(/^#\/review\//, '').split('?')[0];
  await open(page, `#/review/${gameId}?ply=${ply}`, '#appRoot[data-state="ready"]');
  const screen = await page.locator('#appRoot').getAttribute('data-screen');
  if (screen === 'summary') {
    await page.locator('#controls [data-action="startReview"]').click({ timeout: READY_TIMEOUT });
    await page.locator('#appRoot[data-screen="review"]').waitFor({ timeout: READY_TIMEOUT });
  }
  await page.evaluate((p) => window.openply.review.ctl.goto(p), ply);
  await page.waitForFunction((p) => window.openply.review.store.state.ply === p, ply, { timeout: READY_TIMEOUT });
  await page.mouse.move(0, 0);
}

/**
 * Inject axe-core once per page load and run WCAG 2.2 A/AA + explicit structural rules.
 *
 * `overlay` is an open menu. It covers part of the page behind it, and axe then measures only the
 * uncovered part of a button there. Closing the menu uncovers it, so `target-size` skips controls
 * outside the menu that the menu overlaps. The same screens are audited in full without the menu.
 */
async function axe(page, overlay = null) {
  const loaded = await page.evaluate(() => Boolean(window.axe));
  if (!loaded) await page.addScriptTag({ path: axePath });
  return page.evaluate(async (overlaySelector) => {
    const wcag = await window.axe.run(document, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'] },
      resultTypes: ['violations'],
    });
    const extra = await window.axe.run(document, {
      runOnly: { type: 'rule', values: ['landmark-main-is-top-level', 'aria-allowed-role'] },
      resultTypes: ['violations'],
    });
    const byId = new Map();
    for (const v of [...wcag.violations, ...extra.violations]) {
      if (!byId.has(v.id)) byId.set(v.id, v);
    }
    const menu = overlaySelector ? document.querySelector(overlaySelector) : null;
    const covered = (node) => {
      const el = document.querySelector(node.target[0]);
      if (!menu || !el || menu.contains(el)) return false;
      const a = el.getBoundingClientRect();
      const b = menu.getBoundingClientRect();
      return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
    };
    const sizes = byId.get('target-size');
    if (sizes) {
      sizes.nodes = sizes.nodes.filter((node) => !covered(node));
      if (sizes.nodes.length === 0) byId.delete('target-size');
    }
    return [...byId.values()].map((v) => ({
      id: v.id,
      impact: v.impact,
      help: v.help,
      nodes: v.nodes.slice(0, 5).map((n) => ({ target: n.target.join(' '), summary: n.failureSummary })),
      count: v.nodes.length,
    }));
  }, overlay);
}

/** Tabs through the screen; every stop must be a visible element with a visible focus style. */
async function keyboard(page, stops = TAB_STOPS) {
  const problems = [];
  await page.evaluate(() => document.activeElement?.blur());
  for (let i = 0; i < stops; i += 1) {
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

function recordResult(results, label, violations, problems) {
  const total = violations.length + problems.length;
  const lines = [`${total === 0 ? 'ok  ' : 'FAIL'} ${label}`];
  for (const v of violations) {
    lines.push(`     [${v.impact}] ${v.id}: ${v.help} (${v.count} node${v.count === 1 ? '' : 's'})`);
    for (const node of v.nodes) {
      const detail = node.summary ? ` — ${node.summary.replace(/\s+/g, ' ').slice(0, 140)}` : '';
      lines.push(`        ${node.target}${detail}`);
    }
  }
  for (const problem of problems) lines.push(`     ${problem}`);
  for (const line of lines) console.log(line);
  results.push({ ok: total === 0, count: total, lines });
}

async function auditCurrent(page, results, label, { theme, checkKeyboard = true, tabStops = TAB_STOPS, checkOverflow = false } = {}) {
  await settle(page);
  const problems = [];
  if (theme) {
    const shown = await page.evaluate(() => document.documentElement.dataset.theme);
    if (shown && shown !== theme) problems.push(`the app shows the ${shown} theme instead of ${theme}`);
  }
  const violations = await axe(page);
  if (checkKeyboard) problems.push(...(await keyboard(page, tabStops)));
  problems.push(...(await motion(page)));
  if (checkOverflow) {
    const overflow = await page.evaluate(() => {
      const issues = [];
      const diff = document.documentElement.scrollWidth - window.innerWidth;
      if (diff > 2) issues.push(`horizontal overflow (${document.documentElement.scrollWidth}px > ${window.innerWidth}px)`);
      // Check that single-word bottom navigation labels do not break inside a word.
      if (document.querySelector('#shell[data-nav="bar"]')) {
        for (const span of document.querySelectorAll('#nav .nav-item span')) {
          const text = (span.textContent || '').trim();
          if (!text || /\s/.test(text)) continue;
          const rect = span.getBoundingClientRect();
          if (rect.width === 0 || rect.height === 0) continue;
          const range = document.createRange();
          range.selectNodeContents(span);
          const lines = [...range.getClientRects()].filter((r) => r.width > 1 && r.height > 1);
          if (lines.length > 1) {
            issues.push(`bottom nav label breaks mid-word ("${text}" wrapped onto ${lines.length} lines)`);
          }
        }
      }
      return issues;
    });
    problems.push(...overflow);
  }
  recordResult(results, label, violations, problems);
}

/**
 * Audit an open dialog's full accessibility contract:
 * 1. axe-core + reduced motion while open
 * 2. accessible name (aria-label or non-empty aria-labelledby)
 * 3. initial focus lands on or inside the dialog
 * 4. Tab and Shift+Tab keep focus trapped inside the dialog
 * 5. Escape closes the dialog
 * 6. focus returns to the control that opened it (when `returnSelector` is given)
 */
async function auditDialog(page, results, label, {
  dialogSelector,
  returnSelector = null,
  extraWhileOpen = null,
  closeWithEscape = true,
}) {
  await settle(page);
  const problems = [];
  const info = await page.evaluate((sel) => {
    const d = document.querySelector(sel);
    if (!d) return { found: false };
    const visible = d.getBoundingClientRect().width > 0 && d.getBoundingClientRect().height > 0 && getComputedStyle(d).visibility !== 'hidden';
    let name = (d.getAttribute('aria-label') || '').trim();
    if (!name && d.getAttribute('aria-labelledby')) {
      name = d.getAttribute('aria-labelledby')
        .split(/\s+/)
        .map((id) => document.getElementById(id)?.textContent?.trim() || '')
        .filter(Boolean)
        .join(' ');
    }
    const active = document.activeElement;
    const focusInside = Boolean(active && (active === d || d.contains(active)));
    const activeDesc = active
      ? `${active.tagName.toLowerCase()}${active.id ? `#${active.id}` : ''}${active.className && typeof active.className === 'string' ? `.${active.className.split(' ')[0]}` : ''}`
      : 'none';
    const focusables = [...d.querySelectorAll('a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])')]
      .filter((el) => {
        const r = el.getBoundingClientRect();
        const s = getComputedStyle(el);
        return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none';
      }).length;
    return { found: true, visible, name, focusInside, activeDesc, focusables };
  }, dialogSelector);

  if (!info.found || !info.visible) {
    recordResult(results, label, [], [`dialog not visible (${dialogSelector})`]);
    return;
  }
  if (!info.name) problems.push(`dialog has no accessible name (${dialogSelector})`);
  if (!info.focusInside) problems.push(`initial focus did not move inside dialog (focused ${info.activeDesc})`);

  const violations = await axe(page);
  problems.push(...(await motion(page)));

  if (extraWhileOpen) {
    const extraViolations = await extraWhileOpen();
    if (extraViolations?.length) violations.push(...extraViolations);
  }

  // Test forward Tab and backward Shift+Tab focus trapping.
  const tabSteps = Math.min(Math.max(info.focusables + 2, 5), 20);
  const escaped = new Set();
  for (let i = 0; i < tabSteps; i += 1) {
    await page.keyboard.press('Tab');
    const state = await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const a = document.activeElement;
      if (!d || !a) return { inside: false, label: 'none' };
      const inside = a === d || d.contains(a);
      const rect = a.getBoundingClientRect();
      const style = getComputedStyle(a);
      const outline = style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0;
      const ring = style.boxShadow && style.boxShadow !== 'none';
      return {
        inside,
        visible: rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden',
        indicated: outline || ring || a.matches(':focus-visible') === false,
        label: `${a.tagName.toLowerCase()}${a.id ? `#${a.id}` : ''}${a.className && typeof a.className === 'string' ? `.${a.className.split(' ')[0]}` : ''}`,
      };
    }, dialogSelector);
    if (!state.inside) escaped.add(`Tab escaped dialog to ${state.label}`);
    else if (!state.visible) escaped.add(`Tab landed on invisible element (${state.label})`);
    else if (!state.indicated) escaped.add(`no visible focus indicator inside dialog on ${state.label}`);
  }
  for (let i = 0; i < Math.min(tabSteps, 8); i += 1) {
    await page.keyboard.press('Shift+Tab');
    const state = await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const a = document.activeElement;
      if (!d || !a) return { inside: false, label: 'none' };
      return {
        inside: a === d || d.contains(a),
        label: `${a.tagName.toLowerCase()}${a.id ? `#${a.id}` : ''}${a.className && typeof a.className === 'string' ? `.${a.className.split(' ')[0]}` : ''}`,
      };
    }, dialogSelector);
    if (!state.inside) escaped.add(`Shift+Tab escaped dialog to ${state.label}`);
  }
  // Also explicitly test wrapping from the last focusable (Tab) and first focusable (Shift+Tab),
  // even for large dialogs with more than 20 controls.
  if (info.focusables > 0) {
    await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const items = [...d.querySelectorAll('a[href], button:not(:disabled), input:not(:disabled):not([type="hidden"]), select:not(:disabled), textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])')]
        .filter((el) => {
          if (el.closest('[hidden], [inert]')) return false;
          const r = el.getBoundingClientRect();
          const s = getComputedStyle(el);
          return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none';
        });
      items[items.length - 1]?.focus();
    }, dialogSelector);
    await page.keyboard.press('Tab');
    const wrappedEnd = await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const a = document.activeElement;
      return { inside: Boolean(d && a && (a === d || d.contains(a))), label: a?.tagName.toLowerCase() || 'none' };
    }, dialogSelector);
    if (!wrappedEnd.inside) escaped.add(`Tab from last control escaped dialog to ${wrappedEnd.label}`);

    await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const items = [...d.querySelectorAll('a[href], button:not(:disabled), input:not(:disabled):not([type="hidden"]), select:not(:disabled), textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])')]
        .filter((el) => {
          if (el.closest('[hidden], [inert]')) return false;
          const r = el.getBoundingClientRect();
          const s = getComputedStyle(el);
          return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none';
        });
      items[0]?.focus();
    }, dialogSelector);
    await page.keyboard.press('Shift+Tab');
    const wrappedStart = await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      const a = document.activeElement;
      return { inside: Boolean(d && a && (a === d || d.contains(a))), label: a?.tagName.toLowerCase() || 'none' };
    }, dialogSelector);
    if (!wrappedStart.inside) escaped.add(`Shift+Tab from first control escaped dialog to ${wrappedStart.label}`);
  }
  problems.push(...escaped);

  if (closeWithEscape) {
    await page.keyboard.press('Escape');
    await settle(page);
    const closed = await page.evaluate((sel) => {
      const d = document.querySelector(sel);
      if (!d) return true;
      if (d instanceof HTMLDialogElement) return !d.open;
      return d.hidden || d.getBoundingClientRect().width === 0 || getComputedStyle(d).visibility === 'hidden';
    }, dialogSelector);
    if (!closed) {
      problems.push('Escape did not close dialog');
    } else if (returnSelector) {
      const returned = await page.evaluate((sel) => {
        const expected = document.querySelector(sel);
        const active = document.activeElement;
        return {
          ok: Boolean(expected && (active === expected || expected.contains(active))),
          activeDesc: active
            ? `${active.tagName.toLowerCase()}${active.id ? `#${active.id}` : ''}${active.className && typeof active.className === 'string' ? `.${active.className.split(' ')[0]}` : ''}`
            : 'none',
        };
      }, returnSelector);
      if (!returned.ok) problems.push(`focus did not return to opener ${returnSelector} (focused ${returned.activeDesc})`);
    }
  }

  recordResult(results, label, violations, problems);
}

/** Audit a menu or disclosure: axe while open, Escape closes, and focus returns to trigger. */
async function auditMenu(page, results, label, { openAction, menuSelector, triggerSelector }) {
  await openAction();
  await settle(page);
  const visible = await page.locator(menuSelector).first().isVisible().catch(() => false);
  if (!visible) {
    recordResult(results, label, [], [`menu not visible (${menuSelector})`]);
    return;
  }
  const violations = await axe(page, menuSelector);
  const problems = await motion(page);
  await page.keyboard.press('Escape');
  await settle(page);
  const stillOpen = await page.locator(menuSelector).first().isVisible().catch(() => false);
  if (stillOpen) problems.push('Escape did not close menu');
  else if (triggerSelector) {
    const ok = await page.evaluate((sel) => {
      const trigger = document.querySelector(sel);
      return Boolean(trigger && document.activeElement === trigger);
    }, triggerSelector);
    if (!ok) {
      const active = await page.evaluate(() => document.activeElement?.tagName.toLowerCase() || 'none');
      problems.push(`focus did not return to menu trigger ${triggerSelector} (focused ${active})`);
    }
  }
  recordResult(results, label, violations, problems);
}

async function createThemedPage(browser, base, theme, { query = '?games=40', hash = '#/library', viewport = { width: 1280, height: 860 }, locale } = {}) {
  const context = await browser.newContext({
    viewport,
    reducedMotion: 'reduce',
    colorScheme: theme,
    ...(locale ? { locale } : {}),
  });
  // Seed the preview's stored theme so pre-shell screens and single-route checks open in the target theme immediately.
  await context.addInitScript((t) => {
    try {
      const key = 'openply.preview.settings.v2';
      const cur = JSON.parse(localStorage.getItem(key) || '{}');
      localStorage.setItem(key, JSON.stringify({ ...cur, theme: t }));
    } catch {}
    document.addEventListener('DOMContentLoaded', () => {
      document.documentElement.dataset.theme = t;
    });
  }, theme);
  const page = await context.newPage();
  page.setDefaultTimeout(READY_TIMEOUT);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  const sep = query.includes('?') ? '&' : '?';
  const loc = locale ? `${sep}locale=${locale}` : '';
  const url = `${base}${query}${loc}${hash}`;
  await page.goto(url);
  return { context, page, errors };
}

async function initAppPage(browser, base, theme, opts = {}) {
  const { context, page, errors } = await createThemedPage(browser, base, theme, opts);
  await page.locator('html[data-ready="true"]').waitFor({ timeout: READY_TIMEOUT });
  if (opts.setTheme !== false) await selectTheme(page, theme);
  return { context, page, errors };
}

/* ------------------------------------------------------------------ Suite 1: Core + Interactive */

async function runCoreSuite(browser, base, theme) {
  const results = [];
  const { context, page, errors } = await initAppPage(browser, base, theme);
  try {
    const targets = [
      ...SCREENS.map((name) => ({ name, open: () => open(page, `#/${name}`, name === 'library' ? '.lib-row' : undefined) })),
      ...['openings', 'tactics', 'time', 'progress'].map((view) => ({
        name: `insights/${view}`,
        open: () => open(page, `#/insights/${view}`, `#insBody[data-view="${view}"] .ins-sec`),
      })),
      { name: 'review summary', open: () => openFromLibrary(page, 'a.lr-main', SUMMARY) },
      {
        name: 'hidden replay',
        open: async () => {
          await openFromLibrary(page, 'a.lr-main', SUMMARY);
          await page.locator(SUMMARY).click({ timeout: READY_TIMEOUT });
          await page.locator('#appRoot[data-screen="review"][data-spoiler="yes"]').waitFor({ timeout: READY_TIMEOUT });
        },
      },
      { name: 'review', open: () => openReviewStep(page, 3, 1) },
      { name: 'opening', open: () => openFromLibrary(page, 'a.lr-opening-link', '.opening-head ~ .view-body .player-panel') },
    ];

    for (const target of targets) {
      const label = `${target.name} (${theme})`;
      try {
        await target.open();
      } catch (error) {
        recordResult(results, label, [], [`could not open this screen: ${error.message}`]);
        continue;
      }
      await auditCurrent(page, results, label, { theme });
    }

    // Coach with an answer open (in Review on a mistake with built-in replies).
    try {
      await openReviewStep(page, 3, 1);
      const ply = await page.evaluate(() => {
        const notes = window.openply.review.store.state.bundle?.coach ?? [];
        const pick = notes.find((n) => n.replies?.length >= 2 && (n.class === 'mistake' || n.class === 'blunder'))
          ?? notes.find((n) => n.replies?.length > 0);
        return pick?.ply ?? null;
      });
      if (ply == null) throw new Error('no coach note with replies found');
      await page.evaluate((p) => window.openply.review.ctl.goto(p), ply);
      await page.locator('#coach [data-coach-menu="coachAskMenu"]').click({ timeout: READY_TIMEOUT });
      await page.locator('#coachAskMenu [data-cc-built]:visible').first().click({ timeout: READY_TIMEOUT });
      await page.locator('.cc-msg.is-coach:visible').first().waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `coach answer open (${theme})`, { theme });
    } catch (error) {
      recordResult(results, `coach answer open (${theme})`, [], [`could not open coach answer: ${error.message}`]);
    }

    // Solved and missed exercise in Train -> Puzzles.
    try {
      await open(page, '#/train/puzzles', '.puzzles-app .puzzle-entry input:enabled');
      const input = page.locator('.puzzles-app .puzzle-entry input:enabled');
      await input.fill('f5e7');
      await input.press('Enter');
      await input.waitFor({ timeout: READY_TIMEOUT });
      await input.fill('a2a3');
      await input.press('Enter');
      await page.locator('.puzzles-app .badge-blunder').first().waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `exercise missed (${theme})`, { theme });

      await page.locator('.puzzles-app [data-action="continue"]').click({ timeout: READY_TIMEOUT });
      await input.waitFor({ timeout: READY_TIMEOUT });
      await input.fill('Rxe7');
      await input.press('Enter');
      await input.waitFor({ timeout: READY_TIMEOUT });
      await input.fill('h3g4');
      await input.press('Enter');
      await page.locator('.puzzles-app [data-action="next"], .puzzles-app [data-action="retry"]').first().waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `exercise solved (${theme})`, { theme });
    } catch (error) {
      recordResult(results, `exercise missed/solved (${theme})`, [], [`could not complete puzzle states: ${error.message}`]);
    }

    // Today exercise in progress.
    try {
      await open(page, '#/train', '[data-today-action="start"]');
      await page.locator('[data-today-action="start"]').click({ timeout: READY_TIMEOUT });
      await page.locator('.training-today .practice-board').first().waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `today exercise in progress (${theme})`, { theme });
    } catch (error) {
      recordResult(results, `today exercise in progress (${theme})`, [], [`could not start Today exercise: ${error.message}`]);
    }

    // Icon tooltip popover (Tab onto an icon-only button, verify popover, Escape dismisses).
    try {
      await open(page, '#/analysis', '.an-tools [data-an="flip"]');
      const btn = page.locator('.an-tools [data-an="flip"]');
      await btn.focus();
      // Dispatch keyboard navigation so `:focus-visible` matches.
      await page.locator('.an-tools [data-an="compare"]').focus();
      await page.keyboard.press('Tab');
      await page.locator('.icon-tip:popover-open').waitFor({ timeout: READY_TIMEOUT });
      const violations = await axe(page);
      const problems = await motion(page);
      await page.keyboard.press('Escape');
      await settle(page);
      const stillOpen = await page.locator('.icon-tip:popover-open').count();
      if (stillOpen > 0) problems.push('Escape did not dismiss icon tooltip popover');
      recordResult(results, `popover: icon tooltip (${theme})`, violations, problems);
    } catch (error) {
      recordResult(results, `popover: icon tooltip (${theme})`, [], [`could not verify icon tooltip: ${error.message}`]);
    }

    for (const error of errors) recordResult(results, `page error core (${theme})`, [], [error]);
  } finally {
    await context.close();
  }
  return results;
}

/* ------------------------------------------------------------------ Suite 2: Dialogs & Menus */

async function runDialogsSuite(browser, base, theme) {
  const results = [];
  const { context, page, errors } = await initAppPage(browser, base, theme);
  try {
    // 1. Engine popover dialog (ready).
    try {
      await open(page, '#/library', '#navEngine');
      await page.locator('#navEngine').focus();
      await page.locator('#navEngine').click();
      await page.locator('#engPop:not([hidden])').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: engine popover (${theme})`, {
        dialogSelector: '#engPop',
        returnSelector: '#navEngine',
      });
    } catch (error) {
      recordResult(results, `dialog: engine popover (${theme})`, [], [error.message]);
    }

    // 2. Library "More filters" disclosure + Save filters dialog + PGN edit + Tags + Confirm modal.
    try {
      await open(page, '#/library', '.lib-row');
      await auditMenu(page, results, `menu: library more filters (${theme})`, {
        openAction: async () => {
          await page.locator('[data-action="toggleFilters"]').focus();
          await page.locator('[data-action="toggleFilters"]').click();
        },
        menuSelector: '#libFilters',
        triggerSelector: '[data-action="toggleFilters"]',
      });

      // Save filters dialog.
      await page.locator('[data-action="toggleFilters"]').click();
      await page.locator('[data-action="openSaveCollection"]').focus();
      await page.locator('[data-action="openSaveCollection"]').click();
      await page.locator('#libCollectionDialog[open]').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: library save filters (${theme})`, {
        dialogSelector: '#libCollectionDialog',
        returnSelector: '[data-action="openSaveCollection"]',
      });
      await page.keyboard.press('Escape');

      // PGN edit dialog.
      const editBtn = '.lib-row[data-index="0"] [data-action="editPgn"]';
      await page.locator(editBtn).focus();
      await page.locator(editBtn).click();
      await page.locator('dialog.lib-pgn-dialog:not(.lib-organization-dialog)[open] textarea:not([readonly])').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: library PGN edit (${theme})`, {
        dialogSelector: 'dialog.lib-pgn-dialog:not(.lib-organization-dialog)[open]',
        returnSelector: editBtn,
      });

      // Tags dialog.
      const tagBtn = '.lib-row[data-index="0"] [data-action="editTags"]';
      await page.locator(tagBtn).focus();
      await page.locator(tagBtn).click();
      await page.locator('dialog.lib-organization-dialog[open] #libraryTagName:enabled').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: library tags (${theme})`, {
        dialogSelector: 'dialog.lib-organization-dialog[open]',
        returnSelector: tagBtn,
      });

      // Confirm modal (batch delete).
      await page.locator('.lib-row[data-index="0"] .lr-selbox').click();
      await page.locator('[data-action="batchDelete"]').focus();
      await page.locator('[data-action="batchDelete"]').click();
      await page.locator('.modal-scrim .modal').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: confirm delete modal (${theme})`, {
        dialogSelector: '.modal-scrim .modal',
        returnSelector: '[data-action="batchDelete"]',
      });
      await page.locator('[data-action="clearSelection"]').click().catch(() => {});
    } catch (error) {
      recordResult(results, `dialogs: library (${theme})`, [], [error.message]);
    }

    // 3. During-game warning modal (Settings > Live).
    try {
      await open(page, '#/settings?section=live', '[data-action="toggleLive"]');
      await page.locator('[data-action="toggleLive"]').focus();
      await page.locator('[data-action="toggleLive"]').click();
      await page.locator('.modal-scrim .modal').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: during-game warning modal (${theme})`, {
        dialogSelector: '.modal-scrim .modal',
        returnSelector: '[data-action="toggleLive"]',
      });
    } catch (error) {
      recordResult(results, `dialog: during-game warning modal (${theme})`, [], [error.message]);
    }

    // 4. Insights share recap dialog.
    try {
      await open(page, '#/insights', '#insShare:enabled');
      await page.locator('#insShare').focus();
      await page.locator('#insShare').click();
      await page.locator('#insRecap[open] .share-preview').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: insights share recap (${theme})`, {
        dialogSelector: '#insRecap[open]',
        returnSelector: '#insShare',
      });
    } catch (error) {
      recordResult(results, `dialog: insights share recap (${theme})`, [], [error.message]);
    }

    // 5. Analysis: Board editor dialog (valid + invalid/alert) & Promotion dialog.
    try {
      await open(page, '#/analysis', '[data-an="editBoard"]');
      await page.locator('[data-an="editBoard"]').focus();
      await page.locator('[data-an="editBoard"]').click();
      await page.locator('dialog.be-dialog[open]').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: board editor (${theme})`, {
        dialogSelector: 'dialog.be-dialog[open]',
        returnSelector: '[data-an="editBoard"]',
        extraWhileOpen: async () => {
          await page.locator('dialog.be-dialog [data-be="clear"]').click();
          await page.locator('#beValid[role="alert"]').waitFor({ timeout: READY_TIMEOUT });
          return axe(page);
        },
      });

      // The paste panel, and the line about the pasted game.
      await page.locator('.an-tools [data-an="load"]').click();
      recordResult(results, `analysis paste panel (${theme})`, await axe(page), []);
      await page.locator('#anLoadText').fill('[White "Quiet_Otter"]\n[Black "MapleRook"]\n\n1. e4 e5 1-0');
      await page.locator('[data-an="loadApply"]').click();
      await page.locator('#anGame').waitFor({ timeout: READY_TIMEOUT });
      const focused = await page.evaluate(() => document.activeElement?.id);
      recordResult(results, `analysis pasted game (${theme})`, await axe(page), focused === 'analysisTitle' ? [] : [`focus went to "${focused}" after loading`]);

      // Promotion chooser dialog on Analysis board.
      await page.locator('.an-tools [data-an="load"]').click();
      await page.locator('#anLoadText').fill('4k3/P7/8/8/8/8/8/4K3 w - - 0 1');
      await page.locator('[data-an="loadApply"]').click();
      await settle(page);
      const board = page.locator('#anBoard cg-board');
      const box = await board.boundingBox();
      if (!box) throw new Error('analysis board missing');
      await board.click({ position: { x: box.width * 0.5 / 8, y: box.height * 1.5 / 8 } });
      await board.click({ position: { x: box.width * 0.5 / 8, y: box.height * 0.5 / 8 } });
      await page.locator('#anBoard .puzzle-promo-card[role="dialog"]').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: promotion chooser (${theme})`, {
        dialogSelector: '#anBoard .puzzle-promo-card[role="dialog"]',
      });
    } catch (error) {
      recordResult(results, `dialogs: analysis (${theme})`, [], [error.message]);
    }

    // 6. Review menus & dialogs: tools More menu, Settings drawer, Bookmarks, Export PGN, Share image, Line study.
    try {
      await openReviewStep(page, 3, 1);

      // Review tools "More" menu.
      await auditMenu(page, results, `menu: review tools More (${theme})`, {
        openAction: async () => {
          await page.locator('#reviewTools details.tools-more > summary').focus();
          await page.locator('#reviewTools details.tools-more > summary').click();
        },
        menuSelector: '#reviewTools details.tools-more[open] .tm-menu',
        triggerSelector: '#reviewTools details.tools-more > summary',
      });

      // Coach card Ask & More popover menus.
      await auditMenu(page, results, `menu: coach Ask (${theme})`, {
        openAction: async () => {
          await page.locator('#coach [data-coach-menu="coachAskMenu"]').focus();
          await page.locator('#coach [data-coach-menu="coachAskMenu"]').click();
        },
        menuSelector: '#coachAskMenu:popover-open',
        triggerSelector: '#coach [data-coach-menu="coachAskMenu"]',
      });
      await auditMenu(page, results, `menu: coach More (${theme})`, {
        openAction: async () => {
          await page.locator('#coach [data-coach-menu="coachMoreMenu"]').focus();
          await page.locator('#coach [data-coach-menu="coachMoreMenu"]').click();
        },
        menuSelector: '#coachMoreMenu:popover-open',
        triggerSelector: '#coach [data-coach-menu="coachMoreMenu"]',
      });

      // Review settings drawer.
      await page.locator('#topbar [data-action="openSettings"]').focus();
      await page.locator('#topbar [data-action="openSettings"]').click();
      await page.locator('#settings .drawer').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: review settings drawer (${theme})`, {
        dialogSelector: '#settings .drawer',
        returnSelector: '#topbar [data-action="openSettings"]',
      });

      // Review bookmarks dialog.
      await page.locator('#topbar .tb-secondary [data-action="openBookmarks"]').focus();
      await page.locator('#topbar .tb-secondary [data-action="openBookmarks"]').click();
      await page.locator('#reviewBookmarks[open]').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: review bookmarks (${theme})`, {
        dialogSelector: '#reviewBookmarks[open]',
        returnSelector: '#topbar .tb-secondary [data-action="openBookmarks"]',
      });

      // Export PGN dialog.
      await page.locator('#topbar .tb-secondary [data-action="openExportPgn"]').focus();
      await page.locator('#topbar .tb-secondary [data-action="openExportPgn"]').click();
      await page.locator('#exportPgn[open]').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: export PGN (${theme})`, {
        dialogSelector: '#exportPgn[open]',
        returnSelector: '#topbar .tb-secondary [data-action="openExportPgn"]',
      });

      // Share image dialog (opened from More menu).
      const sharePly = await page.evaluate(() => {
        const notes = window.openply.review.store.state.bundle?.coach ?? [];
        return notes.find((n) => n.ply >= 1)?.ply ?? 3;
      });
      await page.evaluate((p) => window.openply.review.ctl.goto(p), sharePly);
      await settle(page);
      await page.locator('#reviewTools details.tools-more > summary').click();
      await page.locator('#reviewTools [data-action="shareImage"]:enabled').click();
      await page.locator('#shareImage[open] .share-preview').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `dialog: share image (${theme})`, {
        dialogSelector: '#shareImage[open]',
        returnSelector: '#reviewTools details.tools-more > summary',
      });

      // Line study dialog.
      const studyPly = await page.evaluate(() => {
        const plies = window.openply.review.store.state.bundle?.analysis.plies ?? [];
        const pick = plies.find((p) => p.best_pv?.length >= 2 && (p.class === 'mistake' || p.class === 'blunder' || p.class === 'inaccuracy'))
          ?? plies.find((p) => p.best_pv?.length >= 2);
        return pick?.ply ?? null;
      });
      if (studyPly != null) {
        await page.evaluate((p) => window.openply.review.ctl.goto(p), studyPly);
        await settle(page);
        const moreBtn = page.locator('#coach [data-coach-menu="coachMoreMenu"]');
        if (await moreBtn.count()) {
          await moreBtn.focus();
          await moreBtn.click();
          const studyBtn = page.locator('#coachMoreMenu [data-action="studyLines"]');
          if (await studyBtn.count()) {
            await studyBtn.first().click();
            await page.locator('dialog.line-study[open]').waitFor({ timeout: READY_TIMEOUT });
            await auditDialog(page, results, `dialog: line study (${theme})`, {
              dialogSelector: 'dialog.line-study[open]',
              returnSelector: '#coach [data-coach-menu="coachMoreMenu"]',
            });
          } else {
            await page.keyboard.press('Escape');
          }
        }
      }

      // Narrow topbar "More" menu at 390x750.
      await page.setViewportSize({ width: 390, height: 750 });
      await page.waitForFunction(([w, h]) => window.innerWidth === w && window.innerHeight === h, [390, 750], { timeout: READY_TIMEOUT });
      await page.locator('#topbar details.tb-more > summary').waitFor({ state: 'visible', timeout: READY_TIMEOUT });
      await settle(page);
      await auditMenu(page, results, `menu: review narrow topbar More (${theme})`, {
        openAction: async () => {
          await page.locator('#topbar details.tb-more > summary').focus();
          await page.locator('#topbar details.tb-more > summary').click();
        },
        menuSelector: '#topbar details.tb-more[open] .tm-menu',
        triggerSelector: '#topbar details.tb-more > summary',
      });
      await page.setViewportSize({ width: 1280, height: 860 });
    } catch (error) {
      recordResult(results, `dialogs: review (${theme})`, [], [error.message]);
    }

    for (const error of errors) recordResult(results, `page error dialogs (${theme})`, [], [error]);
  } finally {
    await context.close();
  }
  return results;
}

/* ------------------------------------------------------------------ Suite 3: Start gate, Engine setup, Startup notices, Empty/Loading/Error */

async function runStatesSuite(browser, base, theme) {
  const results = [];

  // A. Start screen when archive copy fails: disk_full, not_writable, open_error.
  for (const mode of ['disk_full', 'not_writable', 'open_error']) {
    const { context, page, errors } = await createThemedPage(browser, base, theme, {
      query: `?games=10&start=${mode}`,
      hash: '#/library',
    });
    try {
      // Apply theme attribute so both themes are audited on the pre-shell start gate.
      await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
      await page.locator('#sgTitle').waitFor({ timeout: READY_TIMEOUT });
      if (mode === 'open_error') {
        await page.locator('[data-start="try_again"]').click();
        await page.locator('#sgText [role="alert"]').waitFor({ timeout: READY_TIMEOUT });
      }
      await auditCurrent(page, results, `start gate: ${mode} (${theme})`, { theme, tabStops: 10 });
      for (const error of errors) recordResult(results, `page error start gate ${mode} (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `start gate: ${mode} (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  // B. Startup notices: Upgrade notice modal & Grading update modal.
  for (const [name, param, titleSel] of [
    ['upgrade notice modal', 'upgrade_notice=1', '#unTitle'],
    ['grading update modal', 'grading_notice=1', '#guTitle'],
  ]) {
    const { context, page, errors } = await createThemedPage(browser, base, theme, {
      query: `?games=10&${param}`,
      hash: '#/library',
    });
    try {
      await page.locator(titleSel).waitFor({ timeout: READY_TIMEOUT });
      await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
      await auditDialog(page, results, `dialog: ${name} (${theme})`, {
        dialogSelector: '.modal-scrim .modal',
      });
      for (const error of errors) recordResult(results, `page error ${name} (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `dialog: ${name} (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  // C. Engine setup (Library card, Settings > Engine, Engine popover with Other versions).
  {
    const { context, page, errors } = await initAppPage(browser, base, theme, { query: '?games=10&engine=missing' });
    try {
      await open(page, '#/library', '.lib-engine-setup:not([hidden]) [data-install-stockfish]');
      await auditCurrent(page, results, `engine setup: library (${theme})`, { theme });

      await open(page, '#/settings?section=engine', '#set-engine .engine-install');
      await auditCurrent(page, results, `engine setup: settings (${theme})`, { theme });

      await page.locator('#navEngine').focus();
      await page.locator('#navEngine').click();
      await page.locator('#engPop:not([hidden]) .engine-install').waitFor({ timeout: READY_TIMEOUT });
      await auditDialog(page, results, `engine setup: popover dialog (${theme})`, {
        dialogSelector: '#engPop',
        returnSelector: '#navEngine',
        extraWhileOpen: async () => {
          const other = page.locator('#engPop .engine-other-versions > summary');
          if (await other.count()) {
            await other.click();
            return axe(page);
          }
          return [];
        },
      });
      for (const error of errors) recordResult(results, `page error engine setup (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `engine setup (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  // D. Empty archive (`?games=0`) + Insights empty/few/unanalysed/error/slow + Library error/slow.
  {
    const { context, page, errors } = await initAppPage(browser, base, theme, { query: '?games=0' });
    try {
      await open(page, '#/library', '#libOverlay:not(:empty)');
      await auditCurrent(page, results, `empty: library archive (${theme})`, { theme });
      for (const error of errors) recordResult(results, `page error empty library (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `empty: library archive (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  for (const mode of ['empty', 'few', 'unanalysed', 'error', 'slow']) {
    const { context, page, errors } = await createThemedPage(browser, base, theme, {
      query: `?games=10&insights=${mode}`,
      hash: '#/insights',
    });
    try {
      await page.locator('html[data-ready="true"]').waitFor({ timeout: READY_TIMEOUT });
      await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
      if (mode === 'slow') {
        await page.locator('#insBody[data-state="loading"]').waitFor({ timeout: READY_TIMEOUT });
      } else {
        await page.locator(`#insBody[data-state]:not([data-state="loading"])`).waitFor({ timeout: READY_TIMEOUT });
      }
      await auditCurrent(page, results, `insights ${mode} (${theme})`, { theme, checkKeyboard: mode !== 'slow' });
      for (const error of errors) recordResult(results, `page error insights ${mode} (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `insights ${mode} (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  // Library loading & error states.
  for (const mode of ['slow', 'error']) {
    const { context, page, errors } = await createThemedPage(browser, base, theme, {
      query: `?games=10&library=${mode}`,
      hash: '#/library',
    });
    try {
      await page.locator('html[data-ready="true"]').waitFor({ timeout: READY_TIMEOUT });
      await page.evaluate((t) => { document.documentElement.dataset.theme = t; }, theme);
      await page.locator('#libOverlay:not(:empty)').waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `library ${mode} (${theme})`, { theme, checkKeyboard: mode !== 'slow' });
      for (const error of errors) recordResult(results, `page error library ${mode} (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `library ${mode} (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  // Library filtered empty + Review loading/running/failed/loadError + Import invalid PGN error.
  {
    const { context, page, errors } = await initAppPage(browser, base, theme, { query: '?games=10' });
    try {
      // Filtered empty library.
      await open(page, '#/library', '.lib-row');
      await page.locator('#libSearch').fill('zzzznomatchplayer');
      await page.locator('#libOverlay:not(:empty)').waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `empty: library filtered (${theme})`, { theme });
      await page.locator('#libSearch').fill('');

      // Import invalid PGN error.
      await open(page, '#/import', '#impText');
      await page.locator('#impText').fill('[Event "Invalid"]\n[White "A"]\n[Black "B"]\n\n1. Zz9 *');
      await page.locator('#impGo').click();
      await page.locator('#impResult:not(:empty)').waitFor({ timeout: READY_TIMEOUT });
      await auditCurrent(page, results, `error: import invalid PGN (${theme})`, { theme });

      // Review pending states: loading, running, failed, loadError.
      await openFromLibrary(page, 'a.lr-main', SUMMARY);
      for (const [name, patch] of [
        ['loading: review pending', { bundle: null, loadError: null, pending: { phase: 'loading', game: null, progress: null, message: null } }],
        ['loading: review analysing', { bundle: null, loadError: null, pending: { phase: 'running', game: null, progress: { gameId: 'game-1', status: 'running', pass: 1, depth: 12, index: 12, total: 40 }, message: null } }],
        ['error: review analysis failed', { bundle: null, loadError: null, pending: { phase: 'failed', game: null, progress: null, message: 'Engine stopped unexpectedly (preview).' } }],
        ['error: review load failed', { bundle: null, pending: null, loadError: 'Could not read game from archive (preview).' }],
      ]) {
        await page.evaluate((p) => window.openply.review.store.set(p), patch);
        await page.locator('#statePanel .pn-card').waitFor({ timeout: READY_TIMEOUT });
        await auditCurrent(page, results, `${name} (${theme})`, { theme });
      }
      for (const error of errors) recordResult(results, `page error edge states (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `edge states (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  }

  return results;
}

/* ------------------------------------------------------------------ Suite 4: Locales (es/de), Viewports (1280/390/360), 200% Text */

/** The analysis count on Library: one line inside its pill, clear of the label and the window edges. */
function queueBadge(page) {
  return page.evaluate(() => {
    const shell = window.openply;
    const badge = document.querySelector('#navQueue');
    const box = (el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const { left, right, top, bottom, height } = range.getBoundingClientRect();
      // One line of glyphs fills the em square, not the taller box the font reserves around it.
      const spare = Math.max(0, height - parseFloat(getComputedStyle(el).fontSize)) / 2;
      return { left, right, top: top + spare, bottom: bottom - spare, height };
    };
    const problems = [];
    for (const [count, text] of [[5, '5'], [42, '42'], [100, '99+']]) {
      Object.defineProperty(shell.queue, 'count', { configurable: true, get: () => count });
      shell.updateQueueBadge();
      // The bar may have scrolled to the active tab.
      badge.closest('.nav-item').scrollIntoView();
      const pill = badge.getBoundingClientRect();
      const inner = box(badge);
      const label = box(badge.parentElement.querySelector('span'));
      const nav = badge.closest('.nav').getBoundingClientRect();
      const fontSize = parseFloat(getComputedStyle(badge).fontSize);
      if (badge.textContent !== text) problems.push(`queue badge says "${badge.textContent}", not "${text}"`);
      if (inner.height > fontSize * 1.8) problems.push(`queue badge "${text}" wraps (${inner.height}px high)`);
      if (inner.left < pill.left || inner.right > pill.right || inner.top < pill.top - 1 || inner.bottom > pill.bottom + 1) problems.push(`queue badge "${text}" runs out of its pill`);
      if (pill.bottom > label.top) problems.push(`queue badge "${text}" covers the label`);
      if (pill.left < nav.left || pill.right > nav.right) problems.push(`queue badge "${text}" is cut off`);
    }
    delete shell.queue.count;
    shell.updateQueueBadge();
    return problems;
  });
}

/** An open dialog stays in the window, and each of its footer buttons can be brought into view. */
function dialogFits(page, selector) {
  return page.evaluate(async (sel) => {
    const dialog = [...document.querySelectorAll(sel)].at(-1);
    if (!dialog) return [`dialog not found (${sel})`];
    const inside = (el) => {
      const r = el.getBoundingClientRect();
      return r.left >= -1 && r.top >= -1 && r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1;
    };
    const problems = [];
    if (!inside(dialog)) problems.push('dialog leaves the window');
    if (dialog.scrollWidth > dialog.clientWidth + 1) problems.push('dialog scrolls sideways');
    for (const button of dialog.querySelectorAll('footer button')) {
      if (!button.getClientRects().length) continue;
      button.scrollIntoView({ block: 'nearest' });
      if (!inside(button)) problems.push(`footer button "${button.textContent.trim()}" cannot be reached`);
    }
    return problems;
  }, selector);
}

/** Elements that leave `boxSelector`, collide with a sibling, or whose text runs out of them. */
function controlsFit(page, selector, boxSelector) {
  return page.evaluate(([sel, boxSel]) => {
    const items = [...document.querySelectorAll(sel)].filter((el) => el.getClientRects().length);
    if (!items.length) return [`nothing to check (${sel})`];
    const problems = [];
    const rects = items.map((el) => {
      const name = el.textContent.trim().slice(0, 30);
      const r = el.getBoundingClientRect();
      const box = el.closest(boxSel).getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(el);
      const text = range.getBoundingClientRect();
      if (r.left < box.left - 1 || r.right > box.right + 1) problems.push(`"${name}" leaves ${boxSel}`);
      if (text.left < r.left - 1 || text.right > r.right + 1 || text.top < r.top - 1 || text.bottom > r.bottom + 1) problems.push(`"${name}" runs out of its button`);
      return { name, r };
    });
    rects.forEach((a, i) => rects.slice(i + 1).forEach((b) => {
      if (a.r.left < b.r.right - 1 && a.r.right > b.r.left + 1 && a.r.top < b.r.bottom - 1 && a.r.bottom > b.r.top + 1) problems.push(`"${a.name}" collides with "${b.name}"`);
    }));
    return problems;
  }, [selector, boxSelector]);
}

/** The bottom bar: the active tab is whole and in sight, its marker is on the bar, and the bar shows that it scrolls. */
function bottomBar(page) {
  return page.evaluate(() => {
    const problems = [];
    const nav = document.querySelector('#nav');
    const list = nav.querySelector('.nav-list');
    const active = list.querySelector('[aria-current="page"]');
    const a = active.getBoundingClientRect();
    if (a.left < -1 || a.right > innerWidth + 1) problems.push(`active tab "${active.textContent.trim()}" is out of sight`);
    const marker = a.top + parseFloat(getComputedStyle(active, '::before').top);
    if (marker < nav.getBoundingClientRect().top) problems.push('active marker floats over the page');
    const more = [list.scrollLeft > 2, list.scrollLeft + list.clientWidth < list.scrollWidth - 2];
    const shown = ['::before', '::after'].map((part) => getComputedStyle(nav, part).content !== 'none');
    if (String(more) !== String(shown)) problems.push(`scroll hints ${shown}, but the bar scrolls ${more}`);
    const close = nav.querySelector('.nav-close');
    if (close?.getClientRects().length) {
      const x = close.getBoundingClientRect();
      const icon = close.parentElement.querySelector('.nav-item svg').getBoundingClientRect();
      if (x.left < icon.right && x.right > icon.left && x.top < icon.bottom && x.bottom > icon.top) problems.push('the close button covers the Review icon');
    }
    return problems;
  });
}

/** Review in the smallest window: a board one can play on, whole coach lines, and the tools in the first view. */
function smallReview(page) {
  return page.evaluate(() => {
    const problems = [];
    const box = (sel) => document.querySelector(sel).getBoundingClientRect();
    const board = box('#boardwrap cg-container');
    if (board.width < 192) problems.push(`the board is ${board.width}px wide`);
    if (box('#reviewTools').bottom > box('#mstrip').top + 1) problems.push('the tools are under the move strip');
    const body = document.querySelector('#coach .coach-body');
    const { top, bottom } = body.getBoundingClientRect();
    for (const p of body.querySelectorAll('p')) {
      const range = document.createRange();
      range.selectNodeContents(p);
      for (const line of range.getClientRects()) {
        // The font's box is taller than its letters.
        const middle = line.height * 0.25;
        if (line.top + middle < bottom && line.bottom - middle > bottom && line.top >= top) problems.push('the coach text is cut through a line');
      }
    }
    return [...new Set(problems)];
  });
}

/** Dialogs and controls that once left the smallest window, in three languages and at 200% text. */
async function runSmallWindowChecks(browser, base, theme, results) {
  const setText = (page, size) => page.evaluate((s) => { document.documentElement.style.fontSize = s; }, size);
  const windows = [['360x560', 360, 560, '100%'], ['360x560 200% text', 360, 560, '200%'], ['1366x768 200% text', 1366, 768, '200%'], ['1366x768', 1366, 768, '100%']];
  const eachWindow = async (page, name, selector) => {
    for (const [label, width, height, size] of windows) {
      await page.setViewportSize({ width, height });
      await setText(page, size);
      await settle(page);
      recordResult(results, `${name} fits [${label}] (${theme})`, [], await dialogFits(page, selector));
    }
    await setText(page, '100%');
  };
  const session = async (name, opts, run) => {
    const { context, page, errors } = await createThemedPage(browser, base, theme, opts);
    try {
      await run(page);
      for (const error of errors) recordResult(results, `page error ${name} (${theme})`, [], [error]);
    } catch (error) {
      recordResult(results, `${name} (${theme})`, [], [error.message]);
    } finally {
      await context.close();
    }
  };
  const ready = (page) => page.locator('html[data-ready="true"]').waitFor({ timeout: READY_TIMEOUT });
  const small = { width: 360, height: 560 };

  const dialogs = async () => {
    for (const [name, query, title] of [['start gate', '?games=10&start=disk_full', '#sgTitle'], ['upgrade notice', '?games=10&upgrade_notice=1', '#unTitle'], ['grading update', '?games=10&grading_notice=1', '#guTitle']]) {
      await session(name, { query }, async (page) => {
        await page.locator(title).waitFor({ timeout: READY_TIMEOUT });
        await eachWindow(page, name, '.modal');
      });
    }
    await session('dialogs', {}, async (page) => {
      await ready(page);
      for (const [name, hash, act, selector] of [
        ['shortcuts', '#/library', () => page.keyboard.press('?'), '.modal'],
        ['faster analysis', '#/library', () => page.evaluate(() => window.openply.tips.openSpeed()), '.modal'],
        ['during-game warning', '#/settings?section=live', () => page.locator('[data-action="toggleLive"]').click(), '.modal'],
        ['board editor', '#/analysis', () => page.locator('[data-an="editBoard"]').click(), 'dialog.be-dialog[open]'],
        ['share recap', '#/insights', () => page.locator('#insShare:enabled').click(), '#insRecap[open]'],
        ['delete', '#/library', async () => {
          await page.locator('.lib-row[data-index="0"] .lr-selbox').click();
          await page.locator('[data-action="batchDelete"]').click();
        }, '.modal'],
      ]) {
        await page.setViewportSize({ width: 1366, height: 768 });
        await open(page, hash, name === 'delete' ? '.lib-row' : undefined);
        await settle(page);
        await act();
        await page.locator(selector).waitFor({ timeout: READY_TIMEOUT });
        await eachWindow(page, name, selector);
        await page.keyboard.press('Escape');
      }
    });
  };

  const locale = async (lang) => session(`small window ${lang}`, { locale: lang, viewport: small, query: '?games=20' }, async (page) => {
    await ready(page);
    const check = async (name, problems) => recordResult(results, `${name} [${lang}] (${theme})`, [], await problems);
    await open(page, '#/settings?section=analysis', '#set-analysis');
    await settle(page);
    await check('bottom bar 360x560', bottomBar(page));
    await check('settings choices 360x560', controlsFit(page, '#set-analysis .seg button', '#set-analysis'));
    await open(page, '#/train/practice', '.practice-home [data-tab="conversions"]');
    await page.locator('[data-tab="conversions"]').click();
    await page.locator('.practice-conversion-card').first().waitFor({ timeout: READY_TIMEOUT });
    await check('conversion cards 360x560', controlsFit(page, '.practice-conversion-card .btn', '.practice-conversion-card'));
    await page.locator('[data-action="conversion-challenge"]').first().click();
    await page.locator('.practice-controls').waitFor({ timeout: READY_TIMEOUT });
    await check('conversion play 360x560', controlsFit(page, '.practice-controls .btn', '.practice-controls'));
    await openReviewStep(page, 7, 1);
    await settle(page);
    await check('review 360x560', smallReview(page));
    await open(page, '#/settings', '#setTitle');
    await settle(page);
    await check('bottom bar with a review open 360x560', bottomBar(page));
    // A pasted game without an own side, in every state a row can show.
    await open(page, '#/import', '#impText');
    await page.locator('#impText').fill('[Event "Club"]\n[White "Alpha"]\n[Black "Beta"]\n[Date "2030.01.02"]\n[Result "1-0"]\n\n1. e4 e5 2. Nf3 Nc6 1-0');
    await page.locator('#impGo').click();
    await page.locator('#impResult:not(:empty)').waitFor({ timeout: READY_TIMEOUT });
    await open(page, '#/library', '.lr-player-link[title*="Alpha"]');
    await settle(page);
    await check('library rows 360x560', page.evaluate(() => {
      const library = window.openply.library;
      const base = library.items[0];
      const problems = [];
      const look = (state) => {
        const row = document.querySelector('.lib-row[data-index="0"]');
        const { top, bottom } = row.getBoundingClientRect();
        for (const el of row.querySelectorAll('.lr-res, .lr-who, .lr-meta, .lr-status, .lr-status > *, .lr-actions')) {
          const r = el.getBoundingClientRect();
          if (r.top < top || r.bottom > bottom) problems.push(`${state}: .${el.className.split(' ')[0]} leaves the row`);
        }
        const status = row.querySelector('.lr-status').getBoundingClientRect();
        for (const el of row.querySelectorAll('.lr-status > *')) {
          if (el.getBoundingClientRect().right > status.right + 1) problems.push(`${state}: "${el.textContent.trim() || el.title}" leaves the status line`);
        }
      };
      look('pasted');
      for (const review of [{}, { review_status: 'in_review', review_examined_count: 12, review_total_count: 24 }, { review_status: 'reviewed' }]) {
        for (const depth of [{}, { analysed: true, analysis_depth: 12 }, { analysed: true, analysis_depth: 24 }]) {
          library.items[0] = { ...base, ...review, ...depth };
          library.sigs.clear();
          library.paintRows();
          look(JSON.stringify({ ...review, ...depth }));
        }
      }
      library.items[0] = base;
      library.refreshVisible();
      return [...new Set(problems)];
    }));
    await setText(page, '200%');
    await open(page, '#/library', '.lib-row');
    const libraryRows = () => page.evaluate(() => {
      const list = document.querySelector('.lib-list');
      list.scrollIntoView({ block: 'end' });
      const { top, bottom } = list.getBoundingClientRect();
      const result = document.querySelector('.lib-row[data-index="0"] .lr-res');
      const row = result.closest('.lib-row').getBoundingClientRect();
      const label = result.getBoundingClientRect();
      const problems = [];
      if (Math.min(bottom, list.closest('.view').getBoundingClientRect().bottom) - Math.max(top, 0) < 150) problems.push('the games cannot be reached');
      if (label.top < row.top || label.bottom > row.bottom) problems.push('the result label is cut off');
      return problems;
    });
    await settle(page);
    await check('library rows 360x560 200% text', libraryRows());
    await page.setViewportSize({ width: 1100, height: 700 });
    await settle(page);
    await check('library rows 1100x700 200% text', libraryRows());
    await setText(page, '100%');
    await open(page, '#/train/puzzles', '.puzzle-controls button');
    await settle(page);
    await check('puzzle controls 1100x700', controlsFit(page, '.puzzle-controls button', '.puzzle-controls'));
    await page.setViewportSize({ width: 1280, height: 860 });
    await setText(page, '200%');
    await open(page, '#/settings?section=review', '.look-picks');
    await settle(page);
    await check('piece sets 200% text', controlsFit(page, '.look-picks label', '.look-picks'));
    await check('left menu 200% text', page.evaluate(() => {
      const problems = [];
      const list = document.querySelector('.nav-list');
      for (const span of document.querySelectorAll('#nav .nav-item > span:not(.nav-badge)')) {
        const text = span.textContent.trim();
        const range = document.createRange();
        range.selectNodeContents(span);
        const lines = new Set([...range.getClientRects()].filter((r) => r.width > 1).map((r) => Math.round(r.top)));
        if (text && !/\s/.test(text) && lines.size > 1) problems.push(`menu word "${text}" breaks`);
      }
      list.lastElementChild.scrollIntoView();
      if (list.lastElementChild.getBoundingClientRect().bottom > innerHeight) problems.push('the last menu entry cannot be reached');
      if (document.querySelector('#navEngine').getBoundingClientRect().bottom > innerHeight) problems.push('the engine button cannot be reached');
      return problems;
    }));
  });

  // A paused queue keeps its count readable, and "99+" beside the icon.
  const badge = () => session('paused queue badge', { viewport: small }, async (page) => {
    await ready(page);
    const covered = await page.evaluate(() => {
      const shell = window.openply;
      Object.defineProperty(shell.queue, 'count', { configurable: true, get: () => 100 });
      shell.updateQueueBadge();
      const badge = document.querySelector('#navQueue');
      badge.dataset.paused = 'true';
      const icon = badge.closest('.nav-item').querySelector('svg').getBoundingClientRect();
      return badge.getBoundingClientRect().left < icon.right ? ['"99+" covers the Library icon'] : [];
    });
    recordResult(results, `paused queue badge 360x560 (${theme})`, (await axe(page)).filter((v) => v.id === 'color-contrast'), covered);
  });

  await Promise.all([dialogs(), badge(), ...['en', 'de', 'es'].map(locale)]);
}

async function runResponsiveAndLocaleSuite(browser, base, theme) {
  const results = [];
  await runSmallWindowChecks(browser, base, theme, results);
  const REP_SCREENS = [
    { name: 'library', open: (p) => open(p, '#/library', '.lib-row') },
    { name: 'insights', open: (p) => open(p, '#/insights', '#insBody .ins-sec') },
    { name: 'train/puzzles', open: (p) => open(p, '#/train/puzzles', '.puzzles-app .puzzle-coach') },
    { name: 'analysis', open: (p) => open(p, '#/analysis', '#analysisTitle') },
    { name: 'review', open: (p) => openReviewStep(p, 3, 1) },
    { name: 'settings', open: (p) => open(p, '#/settings', '#setTitle') },
  ];

  // Locales (es and de) across 1280x860, 390x750, and 360x560.
  for (const locale of ['es', 'de']) {
    const { context, page, errors } = await initAppPage(browser, base, theme, {
      query: '?games=20',
      locale,
    });
    try {
      const lang = await page.evaluate(() => document.documentElement.lang);
      if (lang !== locale) {
        recordResult(results, `locale ${locale} lang (${theme})`, [], [`expected html[lang="${locale}"], got "${lang}"`]);
      }
      for (const [width, height] of [[1280, 860], [390, 750], [360, 560]]) {
        await page.setViewportSize({ width, height });
        await page.waitForFunction(([w, h]) => window.innerWidth === w && window.innerHeight === h, [width, height], { timeout: READY_TIMEOUT });
        await settle(page);
        recordResult(results, `queue badge [${locale} ${width}x${height}] (${theme})`, [], await queueBadge(page));
        // Audit representative screens at each viewport (full set on 1280 & 390, core compact set on 360).
        const screens = width === 360 ? REP_SCREENS.filter((s) => ['library', 'review', 'train/puzzles', 'settings'].includes(s.name)) : REP_SCREENS;
        for (const s of screens) {
          const label = `${s.name} [${locale} ${width}x${height}] (${theme})`;
          try {
            await s.open(page);
            await auditCurrent(page, results, label, { theme, tabStops: 12, checkOverflow: true });
          } catch (error) {
            recordResult(results, label, [], [error.message]);
          }
        }
      }
      for (const error of errors) recordResult(results, `page error ${locale} (${theme})`, [], [error]);
    } finally {
      await context.close();
    }
  }

  // 200% text size check (WCAG 1.4.4) on representative screens at 1280x860 and 390x750.
  for (const [width, height] of [[1280, 860], [390, 750]]) {
    const { context, page, errors } = await initAppPage(browser, base, theme, {
      query: '?games=20',
      viewport: { width, height },
    });
    try {
      recordResult(results, `queue badge [en ${width}x${height}] (${theme})`, [], await queueBadge(page));
      const basePx = await page.evaluate(() => parseFloat(getComputedStyle(document.body).fontSize));
      await page.evaluate(() => {
        document.documentElement.style.fontSize = '200%';
      });
      await settle(page);
      const scaledPx = await page.evaluate(() => parseFloat(getComputedStyle(document.body).fontSize));
      const scaleRatio = basePx > 0 ? scaledPx / basePx : 0;
      recordResult(results, `queue badge [200% text ${width}x${height}] (${theme})`, [], await queueBadge(page));

      const screens = width === 1280
        ? REP_SCREENS
        : REP_SCREENS.filter((s) => ['library', 'review', 'settings'].includes(s.name));
      for (const s of screens) {
        const label = `${s.name} [200% text ${width}x${height}] (${theme})`;
        try {
          await s.open(page);
          await settle(page);
          const violations = await axe(page);
          const problems = await motion(page);
          if (scaleRatio < 1.8) {
            problems.push(`text did not resize to 200% (body font-size stayed ${scaledPx.toFixed(1)}px vs ${basePx.toFixed(1)}px baseline)`);
          }
          const overflow = await page.evaluate(() => {
            const diff = document.documentElement.scrollWidth - window.innerWidth;
            return diff > 2 ? `horizontal overflow at 200% text (${document.documentElement.scrollWidth}px > ${window.innerWidth}px)` : null;
          });
          if (overflow) problems.push(overflow);
          recordResult(results, label, violations, problems);
        } catch (error) {
          recordResult(results, label, [], [error.message]);
        }
      }
      for (const error of errors) recordResult(results, `page error 200% ${width}x${height} (${theme})`, [], [error]);
    } finally {
      await context.close();
    }
  }

  return results;
}

/* ------------------------------------------------------------------ Main */

async function main() {
  const started = Date.now();
  const { chromium } = require('playwright');
  const server = await serve();
  const base = `http://127.0.0.1:${server.address().port}/`;
  const browser = await chromium.launch();

  const suites = {
    core: (t) => runCoreSuite(browser, base, t),
    dialogs: (t) => runDialogsSuite(browser, base, t),
    states: (t) => runStatesSuite(browser, base, t),
    responsive: (t) => runResponsiveAndLocaleSuite(browser, base, t),
  };
  const selected = onlySuite ? [onlySuite] : Object.keys(suites);
  for (const name of selected) {
    if (!suites[name]) {
      console.error(`Unknown suite: ${name}. Expected one of: ${Object.keys(suites).join(', ')}`);
      process.exit(2);
    }
  }

  // Run up to 4 workers concurrently so the full audit finishes well within CI's ~2 minute budget.
  const queue = [];
  for (const theme of THEMES) {
    for (const name of selected) queue.push({ name, theme, run: () => suites[name](theme) });
  }
  const allResults = [];
  let cursor = 0;
  async function worker() {
    while (cursor < queue.length) {
      const task = queue[cursor++];
      const res = await task.run();
      allResults.push(...res);
    }
  }

  try {
    await Promise.all(Array.from({ length: Math.min(4, queue.length) }, () => worker()));
  } finally {
    await browser.close();
    server.close();
  }

  let failures = 0;
  let passed = 0;
  for (const r of allResults) {
    if (r.ok) passed += 1;
    else failures += r.count;
  }
  const elapsed = ((Date.now() - started) / 1000).toFixed(1);
  console.log(`\n${passed}/${allResults.length} checks passed in ${elapsed}s.`);
  if (failures > 0 && !reportOnly) {
    console.log(`${failures} accessibility problem(s).`);
    process.exit(1);
  }
}

await main();
