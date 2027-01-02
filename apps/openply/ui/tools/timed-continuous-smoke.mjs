// Time-per-position analysis and continuous open-game deepening in Settings, Library and Review.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const shots = process.env.SHOTS;
const browser = await launch();
let page;
try {
  page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(15_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));

  // 1. Settings -> Analysis: Depth is default, continuous deepening is OFF by default.
  await page.goto(`${server.resolvedUrls.local[0]}?games=40#/settings?section=analysis`, { waitUntil: 'commit' });
  const depthBtn = page.locator('#set-analysis [data-action=set][data-key=analysis_limit_mode][data-value=depth]');
  const timeBtn = page.locator('#set-analysis [data-action=set][data-key=analysis_limit_mode][data-value=time]');
  await depthBtn.waitFor();
  assert.equal(await depthBtn.getAttribute('aria-pressed'), 'true', 'Depth mode must be the default');
  assert.equal(await timeBtn.getAttribute('aria-pressed'), 'false');
  const infSwitch = page.locator('#set-analysis [data-action=toggleSetting][data-key=infinite_review]');
  assert.equal(await infSwitch.getAttribute('aria-checked'), 'false', 'Continuous deepening must default OFF');

  // Switch to Time per position and verify seconds + minimum depth form appears and validates.
  await timeBtn.click();
  await page.locator('#set-analysis [data-form=timeLimits]').waitFor();
  const budgetLabels = await page.locator('#set-analysis [data-action=set][data-key=analysis_depth]').allTextContents();
  assert.deepEqual(budgetLabels, ['Fast (0.5 s)', 'Deep (2 s)', 'Maximum (8 s)']);

  // Invalid order triggers inline validation error without crashing.
  await page.fill('#set-analysis [data-form=timeLimits] input[name=fast_s]', '5');
  await page.fill('#set-analysis [data-form=timeLimits] input[name=deep_s]', '2');
  await page.click('#set-analysis [data-form=timeLimits] button[type=submit]');
  await page.locator('#set-analysis .set-msg.is-warn').waitFor();

  // Reset / save valid values (0.5 / 2 / 8, min depth 12).
  await page.fill('#set-analysis [data-form=timeLimits] input[name=fast_s]', '0.5');
  await page.fill('#set-analysis [data-form=timeLimits] input[name=deep_s]', '2');
  await page.fill('#set-analysis [data-form=timeLimits] input[name=maximum_s]', '8');
  await page.fill('#set-analysis [data-form=timeLimits] input[name=min_depth]', '12');
  await page.click('#set-analysis [data-form=timeLimits] button[type=submit]');
  await page.locator('#set-analysis .set-msg.is-ok').waitFor();
  if (shots) {
    await page.locator('#set-analysis').scrollIntoViewIfNeeded();
    await page.screenshot({ path: `${shots}/settings-timed-analysis.png` });
  }

  // 2. Library in Time mode: Deepen menu reads "Deepen: 2 s per position" / "Deepen: 8 s per position".
  await page.goto(`${server.resolvedUrls.local[0]}?games=40#/library`, { waitUntil: 'commit' });
  const rowDeepen = page.locator('[data-action=deepenRow][aria-haspopup=menu]').first();
  await rowDeepen.waitFor();
  const gameId = await rowDeepen.getAttribute('data-id');
  await rowDeepen.click();
  const menu = page.locator('.depth-menu');
  await menu.waitFor();
  assert.deepEqual(await menu.locator('.tm-label').allTextContents(), [
    'Deepen: 2 s per position',
    'Deepen: 8 s per position',
  ]);
  await page.keyboard.press('Escape');

  // 3. Review in Time mode + continuous open-game deepening toggle and layout/scroll stability.
  await page.goto(`${server.resolvedUrls.local[0]}?games=40#/review/${gameId}`, { waitUntil: 'commit' });
  const reviewDeepen = page.locator('.an-deepen[data-action=deepen]');
  await reviewDeepen.waitFor();
  await reviewDeepen.click();
  await menu.waitFor();
  assert.deepEqual(await menu.locator('.tm-label').allTextContents(), [
    'Deepen: 2 s per position',
    'Deepen: 8 s per position',
  ]);
  await page.keyboard.press('Escape');

  // Enter step-through review, select move 10, scroll the move list, and measure panel geometry.
  await page.locator('[data-action=startReview]').first().click();
  const moveBtn = page.locator('.ml-body [data-ply="10"]');
  await moveBtn.waitFor();
  await moveBtn.click();
  await page.locator('.ml-body').evaluate((el) => { el.scrollTop = 120; });
  const scrollBefore = await page.locator('.ml-body').evaluate((el) => el.scrollTop);
  const chipBefore = await page.locator('.an-chip').boundingBox();
  const coachBefore = await page.locator('#coach').boundingBox();

  const infBtn = page.locator('.an-inf[data-action=toggleContinuous]');
  await infBtn.waitFor();
  assert.equal(await infBtn.getAttribute('aria-pressed'), 'false', 'Review continuous button starts OFF');
  if (shots) {
    await page.screenshot({ path: `${shots}/review-timed-control.png` });
  }

  // Turn continuous deepening ON from Review: engine light turns busy, pass finishes without jumping.
  await infBtn.click();
  assert.equal(await infBtn.getAttribute('aria-pressed'), 'true');
  await page.locator('#navEngine[data-health=busy]').waitFor({ state: 'attached' });
  if (shots) {
    await page.screenshot({ path: `${shots}/review-continuous-active.png` });
  }

  // Wait for at least one continuous pass to advance the displayed depth past 24 (or 12 -> 14+).
  await page.waitForFunction(
    () => {
      const txt = document.querySelector('.an-chip .an-text')?.textContent ?? '';
      return /d(2[68]|3\d|40)|Depth (2[68]|3\d|40)|d1[468]/.test(txt);
    },
    null,
    { timeout: 15_000 },
  );

  // Selected ply, move-list scroll position, and coach panel rect must not have jumped.
  const currentPly = await page.locator('.ml-body .is-current').getAttribute('data-ply');
  assert.equal(currentPly, '10', 'selected move must not jump on continuous pass refresh');
  const scrollAfter = await page.locator('.ml-body').evaluate((el) => el.scrollTop);
  assert.ok(Math.abs(scrollAfter - scrollBefore) <= 2, `move list scroll jumped: ${scrollBefore} -> ${scrollAfter}`);
  const chipAfter = await page.locator('.an-chip').boundingBox();
  const coachAfter = await page.locator('#coach').boundingBox();
  assert.ok(chipBefore && chipAfter && Math.abs(chipAfter.height - chipBefore.height) <= 1, 'analysis chip height shifted');
  assert.ok(coachBefore && coachAfter && Math.abs(coachAfter.x - coachBefore.x) <= 1 && Math.abs(coachAfter.width - coachBefore.width) <= 1, 'coach panel shifted');

  // Leaving Review stops continuous deepening cleanly and engine light returns to ready.
  await page.locator('[data-nav-route=library]').click();
  await page.locator('#navEngine[data-health=ready]').waitFor({ state: 'attached', timeout: 10_000 });

  // A pass that finishes in Review leaves the Library's selection and scroll position alone.
  const scroller = page.locator('#libScroll');
  await page.locator('label.lr-sel:has([data-action=selectRow])').nth(2).click();
  await scroller.evaluate((el) => { el.scrollTop = 300; });
  const before = await scroller.evaluate((el) => el.scrollTop);
  assert.ok(before > 0, 'the Library must be scrollable');
  const readDepth = () => page.locator('.an-chip .an-text').textContent();
  await page.locator('#navReview').click();
  const atReturn = await readDepth();
  const depthAt = Number(/\d+/.exec(atReturn ?? '')?.[0]);
  await page.waitForFunction(
    (depth) => Number(/\d+/.exec(document.querySelector('.an-chip .an-text')?.textContent ?? '')?.[0]) > depth + 2,
    depthAt,
  );
  await page.locator('[data-nav-route=library]').click();
  assert.equal(await page.evaluate(() => document.querySelectorAll('.lb-all b')[0]?.textContent), '1', 'selection lost after a pass');
  // The browser puts the scroll position back once the list is laid out again.
  await page.waitForFunction(
    (top) => Math.abs((document.querySelector('#libScroll')?.scrollTop ?? 0) - top) <= 2,
    before,
    { timeout: 5_000 },
  );

  assert.deepEqual(errors, []);
  console.log('timed & continuous analysis smoke passed');
} catch (error) {
  await saveFailure(browser, error).catch(() => {});
  throw error;
} finally {
  await browser.close();
  await server.close();
}
