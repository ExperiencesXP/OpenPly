// "Why this grade?" in the wide review layout: one compact strip fixed above the coach's buttons.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const SIZES = [[1280, 800], [1366, 768], [1600, 900], [1920, 1080], [2560, 1440]];
const LANGUAGES = ['en', 'de', 'es'];

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();
const settle = page => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
/** Where every panel beside the board sits, and what the strip and the coach's text show. */
const measure = () => {
  const box = selector => {
    const r = document.querySelector(selector)?.getBoundingClientRect();
    return r ? [r.left, r.top, r.right, r.bottom].map(Math.round).join(' ') : 'none';
  };
  const dock = document.querySelector('#coach .ge-dock-body');
  const text = document.querySelector('#coach .coach-body');
  const lesson = text.querySelector('.pr-card');
  return {
    places: Object.fromEntries(['#openingHeader', '#reviewTools', '#coach', '#coach .coach-head', '#coach .ge-dock', '#coach .coach-actions', '.controls', '#moves', '.under'].map(s => [s, box(s)])),
    hidden: dock ? dock.scrollHeight - dock.clientHeight : 0,
    sideways: dock ? dock.scrollWidth - dock.clientWidth : 0,
    body: text.clientHeight,
    // Where a broken principle's card starts and ends above the edge of the visible text.
    lesson: lesson ? [lesson.getBoundingClientRect().top, lesson.getBoundingClientRect().bottom].map(y => Math.round(text.getBoundingClientRect().bottom - y)) : null,
    folded: !!document.querySelector('#coach [data-action=deeper], .coach-body .ge-card'),
  };
};

async function size([width, height], language) {
  const name = `${width}x${height} ${language}`;
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.addInitScript(v => localStorage.setItem('openply.language', v), language);
    await page.goto(`${server.resolvedUrls.local[0]}?games=3#/review/game-3`, { waitUntil: 'commit' });
    // The game opens on its summary; the tour leads into the review.
    await page.locator('[data-action=tour]').first().click();
    await page.locator('[data-gk=closeGuide]').click();
    await page.locator('#moves .ml-body button').first().waitFor();
    await settle(page);
    if (!await page.locator('.app[data-moves-col=yes]').count()) return `${name}: no column for the moves`;
    const moves = page.locator('#moves .ml-body button[data-ply]');
    const count = await moves.count();
    assert.ok(count > 10);
    let first = null;
    let least = Infinity;
    let lessons = 0;
    for (let i = 0; i < count; i++) {
      await moves.nth(i).click();
      await settle(page);
      const at = await page.evaluate(measure);
      first ??= at;
      assert.notEqual(at.places['#coach .ge-dock'], 'none', `${name}: move ${i + 1} has no grade strip`);
      assert.deepEqual(at.places, first.places, `${name}: move ${i + 1} shifts a panel`);
      assert.ok(at.sideways <= 0 && at.hidden <= 1, `${name}: move ${i + 1}: the strip hides ${at.hidden}px`);
      assert.ok(!at.folded, `${name}: move ${i + 1}: something is still folded`);
      assert.ok(at.body >= 70, `${name}: move ${i + 1}: the coach's words keep only ${at.body}px`);
      if (at.lesson !== null) {
        lessons++;
        // It scrolls with the text. How much shows depends on the font, and in small windows longer
        // sentences can push its start below the edge.
        if (width >= 1600) assert.ok(at.lesson[0] >= 90, `${name}: move ${i + 1}: too little of the principle card shows (${at.lesson})`);
        else if (language === 'en') assert.ok(at.lesson[0] > 0, `${name}: move ${i + 1}: the principle card starts out of sight (${at.lesson})`);
      }
      least = Math.min(least, at.body);
    }
    assert.ok(lessons > 0, `${name}: no move has a principle card`);
    // Playing a line on the board keeps the panels too.
    await moves.nth(20).click();
    await settle(page);
    await page.locator('#coach [data-action=toggleShow]').click();
    await page.locator('#coach .variation-label').waitFor();
    await settle(page);
    assert.deepEqual((await page.evaluate(measure)).places, first.places, `${name}: a played line shifts a panel`);
    await page.locator('#coach [data-action=toggleShow]').click();
    await page.locator('#coach .variation-label').waitFor({ state: 'detached' });
    // An open tool takes room from the strip first, never the coach's words or the buttons.
    const compare = page.locator('#reviewTools button').first();
    await compare.click();
    await page.locator('#reviewDrawer > *').first().waitFor();
    await settle(page);
    const tight = await page.evaluate(() => {
      const r = s => document.querySelector(s).getBoundingClientRect();
      return { text: r('#coach .coach-body').height, over: r('#coach .coach-actions').bottom - r('#coach').bottom };
    });
    assert.ok(tight.text >= 60 && tight.over <= 1, `${name}: an open tool leaves ${JSON.stringify(tight)}`);
    await compare.click();
    // Folding leaves the heading in place, and the Classic layout keeps its own card.
    const toggle = page.locator('#coach .ge-dock [data-action=toggleGradeExplain]');
    await toggle.click();
    assert.equal(await toggle.getAttribute('aria-expanded'), 'false');
    assert.equal(await page.locator('.ge-dock .ge-facts').count(), 0);
    await toggle.click();
    await page.locator('.ge-dock .ge-facts').waitFor();
    await page.evaluate(() => window.openply.review.ctl.updateSettings({ review_layout: 'classic' }));
    await settle(page);
    assert.equal(await page.locator('.ge-dock').count(), 0, `${name}: the Classic layout has the strip`);
    assert.equal(await page.locator('.coach-disclosures [data-action=toggleGradeExplain]').count(), 1);
    assert.deepEqual(errors, []);
    return `${name}: ${count} moves, nothing shifts, at least ${least}px of coach text`;
  } catch (error) {
    await saveFailure(browser, error);
    throw error;
  } finally {
    await page.close();
  }
}

try {
  for (const language of LANGUAGES) {
    for (const line of await Promise.all(SIZES.map(s => size(s, language)))) console.log(line);
  }
} finally {
  await browser.close();
  await server.close();
}
