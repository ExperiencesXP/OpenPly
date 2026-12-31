// Key-moments guide: keyboard flow, focus, and reachable controls at small and tall windows.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

// 560 px is the desktop app's least window height (tauri.conf.json).
const SIZES = [[1024, 560], [1024, 640], [1180, 780], [1280, 800], [900, 1500], [390, 750], [360, 560]];

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;

/** The focused element: which one, and whether all of it shows with nothing over it. */
const focused = () => {
  const el = document.activeElement;
  if (!el || el === document.body) return null;
  const r = el.getBoundingClientRect();
  let top = 0;
  let bottom = innerHeight;
  let left = 0;
  let right = innerWidth;
  // An absolutely placed panel is only clipped from its containing block up.
  const up = p => (getComputedStyle(p).position === 'absolute' ? p.offsetParent : p.parentElement);
  for (let p = up(el); p; p = up(p)) {
    if (getComputedStyle(p).overflowY === 'visible') continue; // Never visible on one axis only.
    const clip = p.getBoundingClientRect();
    top = Math.max(top, clip.top);
    bottom = Math.min(bottom, clip.bottom);
    left = Math.max(left, clip.left);
    right = Math.min(right, clip.right);
  }
  const uncovered = [r.top + 3, r.bottom - 3].every(y => {
    const hit = document.elementFromPoint((r.left + r.right) / 2, y);
    return !!hit && (el.contains(hit) || hit.contains(el));
  });
  const zone = el.closest('.guide-host, .moves, .controls')?.classList[0] ?? '';
  return {
    index: [...document.querySelectorAll('*')].indexOf(el),
    name: `${zone} ${el.dataset.gk ?? el.dataset.action ?? el.id} ${el.dataset.ply ?? ''}`.trim(),
    zone,
    shown: r.top >= top - 1.5 && r.bottom <= bottom + 1.5 && r.left >= left - 1.5 && r.right <= right + 1.5 && uncovered,
  };
};

const currentMoveShown = () => {
  const area = document.querySelector('.ml-body').getBoundingClientRect();
  const move = document.querySelector('.ml-body [aria-current]').getBoundingClientRect();
  return move.top >= area.top - 1 && move.bottom <= area.bottom + 1;
};

async function open(width, height) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', error => page.errors.push(error.message));
  // The tour button is the readiness signal. Waiting for the full load event also
  // charges unrelated resources to the navigation timeout on a busy machine.
  await page.goto(`${server.resolvedUrls.local[0]}?games=3#/review/game-3`, { waitUntil: 'commit' });
  await page.locator('[data-action=tour]').first().click();
  await page.locator('.guide-host [aria-current]').waitFor({ state: 'attached' });
  return page;
}

const settle = page => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));

const inPageOrder = stops => stops.sort((a, b) => a.index - b.index);

/**
 * Tab once around the whole page, never hiding what has focus; the stops, in page order. Tabbing
 * starts wherever focus last was, and passes the page's ends either through the body or directly.
 */
async function walk(page, key, name) {
  await page.evaluate(() => document.activeElement?.blur());
  let stops = [];
  for (let lap = 0, i = 0; i < 400; i++) {
    await page.keyboard.press(key);
    await settle(page);
    const at = await page.evaluate(focused);
    if (!at) {
      if (lap++ && stops.length) return inPageOrder(stops);
      stops = [];
      continue;
    }
    if (at.index === stops[0]?.index) return inPageOrder(stops);
    assert.ok(!stops.some(stop => stop.index === at.index), `${name}: ${key} is trapped at ${at.name}`);
    if (at.zone) assert.ok(at.shown, `${name}: ${at.name} is hidden while focused (${key})`);
    stops.push(at);
  }
  assert.fail(`${name}: ${key} never left the page`);
}

async function layout([width, height]) {
  const name = `${width}x${height}`;
  const page = await open(width, height);
  await page.keyboard.press('ArrowDown');
  await settle(page);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name}: sideways overflow`);

  // The controls stay in the window without scrolling.
  for (const button of await page.locator('.controls button:visible').all()) {
    const box = await button.boundingBox();
    assert.ok(box.y >= 0 && box.y + box.height <= height + 0.5, `${name}: a control is cut off`);
  }

  const back = await walk(page, 'Shift+Tab', name);
  const forward = await walk(page, 'Tab', name);
  assert.deepEqual(forward.map(stop => stop.name), back.map(stop => stop.name), `${name}: Tab and Shift+Tab differ`);
  assert.ok(back.some(stop => stop.zone === 'guide-host'), `${name}: the guide is not in the Tab order`);
  assert.ok(back.some(stop => stop.zone === 'controls'), `${name}: the controls are not in the Tab order`);

  const moves = page.locator('.ml-body');
  if (await moves.isVisible()) {
    const all = await moves.locator('button').count();
    assert.equal(back.filter(stop => stop.zone === 'moves').length, all, `${name}: moves missing from the Tab order`);
    // By wheel: the list shows at least two rows, and scrolls to both ends.
    await moves.scrollIntoViewIfNeeded();
    const box = await moves.boundingBox();
    assert.ok(box.height >= 64, `${name}: move list is ${box.height}px high`);
    await page.mouse.move(box.x + box.width / 2, box.y + 10);
    for (const [delta, end] of [[99999, true], [-99999, false]]) {
      await page.mouse.wheel(0, delta);
      await page.waitForFunction(down => {
        const list = document.querySelector('.ml-body');
        return down ? list.scrollTop + list.clientHeight >= list.scrollHeight - 1 : list.scrollTop === 0;
      }, end);
    }
    // By keyboard: a move can be chosen, and stays in view although the guide changes height.
    await moves.locator('button').last().focus();
    await page.keyboard.press('Enter');
    await settle(page);
    assert.equal(await moves.locator('button').last().getAttribute('aria-current'), 'true');
    assert.ok(await page.evaluate(currentMoveShown), `${name}: the chosen move is out of view`);
  }

  // The last entry of the More menu can be scrolled into reach.
  const more = page.locator('#reviewTools details.tools-more');
  await more.locator('summary').click();
  const menu = more.locator('.tm-menu');
  await menu.hover();
  await page.mouse.wheel(0, 9999);
  await settle(page);
  const last = await more.locator('.tm-item').last().evaluate(el => {
    const r = el.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.bottom - 4);
    return r.bottom <= innerHeight && !!hit && el.contains(hit);
  });
  assert.ok(last, `${name}: the last entry of the More menu is out of reach`);
  await more.locator('summary').click();

  // The move list's own column keeps its full height, and an open tool never pushes the controls out.
  if (await page.locator('.app[data-moves-col=yes]').count()) {
    const full = await page.locator('#moves').boundingBox();
    assert.ok(full.height > height - 100, `${name}: the move list column is ${full.height}px high`);
    const compare = page.locator('#reviewTools button').first();
    await compare.click();
    await page.locator('#reviewDrawer > *').first().waitFor();
    await settle(page);
    assert.deepEqual(await page.locator('#moves').boundingBox(), full, `${name}: a tool moved the move list`);
    for (const button of await page.locator('.controls button:visible').all()) {
      const box = await button.boundingBox();
      assert.ok(box.y >= 0 && box.y + box.height <= height + 0.5, `${name}: a tool pushed a control out`);
    }
    // Nor does it squeeze the coach card down to its title.
    const coach = await page.locator('#coach').boundingBox();
    assert.ok(coach.height >= 180, `${name}: an open tool leaves the coach ${coach.height}px`);
    await compare.click();
    // "Why this grade?" starts open here. The classic layout has neither, and switching back restores both.
    const looks = () => page.evaluate(() => [
      document.querySelector('.app[data-moves-col]').dataset.movesCol,
      document.querySelector('.coach-disclosures [data-action=toggleGradeExplain]').getAttribute('aria-expanded'),
    ]);
    const choose = async value => {
      await page.evaluate(v => window.openply.review.ctl.updateSettings({ review_layout: v }), value);
      await settle(page);
    };
    assert.deepEqual(await looks(), ['yes', 'true'], `${name}: wide layout`);
    await choose('classic');
    assert.deepEqual(await looks(), ['no', 'false'], `${name}: classic layout`);
    await choose('wide');
    assert.deepEqual(await looks(), ['yes', 'true'], `${name}: wide layout again`);
  } else {
    assert.ok(width !== 1280, `${name}: the move list has no column of its own`);
  }

  // Closing from the keyboard hands focus to a visible control.
  await page.locator('[data-gk=closeGuide]').focus();
  await page.keyboard.press('Enter');
  await settle(page);
  assert.ok(await page.locator('.guide-host').isHidden());
  const after = await page.evaluate(focused);
  assert.ok(after?.zone === 'controls' && after.shown, `${name}: focus is lost after closing`);
  assert.deepEqual(page.errors, []);
  await page.close();
  return `${name}: ${back.length} Tab stops`;
}

async function flow() {
  const page = await open(1280, 860);
  const gk = () => page.evaluate(() => document.activeElement?.dataset.gk);
  const ply = () => page.locator('.guide-host [aria-current]').getAttribute('data-ply').then(Number);
  const plies = () => page.locator('.gd-chip').evaluateAll(chips => chips.map(chip => Number(chip.dataset.ply)));
  const stops = await plies();
  assert.ok(stops.length > 2);
  assert.equal(await ply(), stops[0]);

  // Enter on Next keeps focus there through every re-render, then on the last stop.
  await page.locator('[data-gk=nextKey]').focus();
  for (const stop of stops.slice(1)) {
    await page.keyboard.press('Enter');
    await settle(page);
    assert.equal(await ply(), stop);
  }
  assert.equal(await gk(), `ply:${stops.at(-1)}`);
  assert.ok(await page.locator('[data-gk=nextKey]').isDisabled());
  assert.ok(await page.locator('.gd-finish').isVisible());
  assert.match(await page.locator('.guide-host [role=status]').innerText(), new RegExp(`${stops.length}`));

  // The side buttons change the list, not the board, and keep focus. ↑ then follows the new list.
  const side = async (value) => {
    const before = page.url();
    await page.locator(`[data-gk="side:${value}"]`).focus();
    await page.keyboard.press('Space');
    await settle(page);
    assert.equal(await gk(), `side:${value}`);
    assert.equal(page.url(), before);
    return plies();
  };
  const both = await side('');
  const black = await side('b');
  const white = await side('w');
  assert.ok(black.length && black.every(p => p % 2 === 0));
  assert.ok(white.length && white.every(p => p % 2 === 1));
  assert.deepEqual([...black, ...white].sort((a, b) => a - b), both);
  await page.keyboard.press('ArrowUp');
  await settle(page);
  assert.ok(white.includes(await ply()));
  assert.deepEqual(page.errors, []);
  await page.close();
}

try {
  browser = await launch();
  // Each walk drives hundreds of real key events and animation frames. Avoid competing
  // with six other renderers for navigation, focus and wheel processing on busy runners.
  await flow();
  const sizes = [];
  for (const size of SIZES) sizes.push(await layout(size));
  console.log(`Key-moments guide passed on Chromium ${browser.version()}.\n${sizes.join('\n')}`);
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
