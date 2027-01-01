// Run from the UI directory with node tools/practice-smoke.mjs after npm run build.
// Practice: the Stockfish strength controls, claiming a draw by keyboard, and translated grades.
import assert from 'node:assert/strict';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const shots = process.env.PRACTICE_SHOTS;
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();
const context = await browser.newContext({ viewport: { width: 360, height: 740 } });
const page = await context.newPage();
page.setDefaultTimeout(30000);
const errors = [];
page.on('pageerror', (error) => errors.push(error.message));

const open = async (locale) => {
  await page.goto('about:blank');
  await page.goto(`${server.resolvedUrls.local[0]}?games=3&locale=${locale}#/train/practice`);
  await page.waitForSelector('.practice-home [data-tab="position"]');
};
/** Every look of one state: narrow and wide, light and dark. Nothing may stick out sideways. */
const look = async (name, selector) => {
  for (const [width, height] of [[360, 740], [390, 844], [1280, 800]]) {
    await page.setViewportSize({ width, height });
    const outside = await page.locator(selector).evaluateAll((items) => items
      .filter((el) => el.getClientRects().length)
      .filter((el) => { const box = el.getBoundingClientRect(); return box.left < 0 || box.right > innerWidth; }).length);
    assert.equal(outside, 0, `${name} at ${width}px`);
    for (const theme of shots ? ['light', 'dark'] : []) {
      await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
      await page.locator(selector).last().scrollIntoViewIfNeeded();
      await page.screenshot({ path: `${shots}/${name}-${width}-${theme}.png` });
    }
  }
  await page.setViewportSize({ width: 360, height: 740 });
};
const strength = (ranges) => page.evaluate((value) => {
  const view = window.openplyPractice;
  view.engineStrength = null;
  view.deps.source.practiceEngineStrength = async () => value;
}, ranges);

try {
  await open('en');
  await page.click('[data-tab="position"]');
  assert.ok(await page.locator('.practice-strength').isHidden(), 'no Stockfish controls for a rating');
  await page.selectOption('#practiceRating', 'stockfish');
  const elo = page.locator('#practiceElo');
  await elo.waitFor();
  assert.deepEqual([await elo.getAttribute('min'), await elo.getAttribute('max')], ['1320', '3190']);
  assert.ok(await page.locator('#practiceStrengthMode').isHidden(), 'the rest is behind Advanced');
  await elo.focus();
  await page.keyboard.press('End');
  assert.equal(await page.locator('output[for="practiceElo"]').textContent(), '3190');
  await page.locator('.practice-strength summary').focus();
  await page.keyboard.press('Enter');
  await look('strength-elo', '.practice-strength *');
  await page.focus('#practiceStrengthMode');
  await page.selectOption('#practiceStrengthMode', 'skill');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'practiceStrengthMode', 'the focus stays');
  await page.locator('#practiceSkill').fill('6');
  await page.selectOption('#practiceThinking', 'depth');
  await page.locator('#practiceDepth').fill('8');
  await look('strength-skill', '.practice-strength *');

  // The choice is there again after a restart, and it is the opponent that plays.
  await open('en');
  await page.click('[data-tab="position"]');
  await page.locator('#practiceSkill').waitFor();
  assert.equal(await page.inputValue('#practiceSkill'), '6');
  await page.evaluate(() => {
    const { source } = window.openplyPractice.deps;
    const choose = source.practiceChooseMove.bind(source);
    source.practiceChooseMove = (...args) => { window.asked = args[3]; return choose(...args); };
  });
  await page.selectOption('#practiceColor', 'b');
  await page.click('[data-action="start-position"]');
  await page.waitForFunction(() => window.openplyPractice.session?.moves.length === 1);
  assert.deepEqual(await page.evaluate(() => window.asked), { strength: { kind: 'skill', value: 6 }, thinking: { kind: 'depth', value: 8 } });
  assert.match(await page.locator('.practice-coach-lesson').textContent(), /Stockfish, Skill Level 6/);

  // An engine without one or both options says so and still plays.
  for (const [ranges, note, control] of [
    [{ elo: null, skill: [0, 20] }, /cannot play at a set Elo/, '#practiceSkill'],
    [{ elo: null, skill: null }, /cannot limit its strength/, '#practiceThinking'],
  ]) {
    await open('en');
    await strength(ranges);
    await page.click('[data-tab="position"]');
    await page.getByText(note).waitFor();
    assert.equal(await page.locator(control).count(), 1);
  }
  await look('strength-none', '.practice-strength *');
  await page.click('[data-action="start-position"]');
  assert.match(await page.locator('.practice-coach-lesson').textContent(), /Full strength \(Stockfish\)/);

  // A pawn that reaches the last rank: all four pieces show at full size, and the choice is played.
  await page.evaluate(() => {
    const { board } = window.openplyPractice;
    window.promoted = null;
    board.onMove = (uci) => { window.promoted = uci; };
    board.update({ fen: '8/2KP4/8/4k3/8/8/8/8 w - - 0 1', orientation: 'w', interactive: true, dests: new Map([['d7', ['d8']]]), lastMove: null, hintArrow: null });
    board.cg.selectSquare('d7');
    board.cg.selectSquare('d8');
  });
  const choices = page.locator('.practice-board .promo-card .promo-opt');
  await choices.first().waitFor();
  for (const [width, height] of [[1920, 1032], [1280, 800], [360, 740]]) {
    await page.setViewportSize({ width, height });
    const sizes = await choices.locator('piece').evaluateAll((items) => items.map((el) => { const box = el.getBoundingClientRect(); return [box.width, box.height]; }));
    assert.equal(sizes.length, 4);
    for (const [w, h] of sizes) assert.ok(w >= 40 && Math.abs(w - h) < 1, `promotion piece ${w}x${h} at ${width}px`);
    if (shots) await page.screenshot({ path: `${shots}/promotion-${width}.png` });
  }
  await look('promotion', '.practice-board .promo-card *');
  await choices.nth(1).click();
  assert.equal(await page.evaluate(() => window.promoted), 'd7d8n');
  await open('en');
  await page.evaluate(() => { window.openplyPractice.deps.source.practiceEngineStrength = async () => { throw new Error('no engine'); }; });
  await page.click('[data-tab="position"]');
  await page.locator('.practice-strength [role="alert"]').waitFor();

  // A repeated position in a drawn lesson: the claim appears, works by keyboard and is announced.
  await open('de');
  await page.evaluate(() => {
    const { source } = window.openplyPractice.deps;
    const replies = ['d5c5', 'c5d5', 'd5c5', 'c5d5'];
    source.practiceChooseMove = async () => ({ uci: replies.shift(), probabilities: [1] });
    source.practiceFinish = async (input) => {
      window.saved = input;
      return { game_id: 'practice:1', accuracy: 81, mistakes: [{ ply: 1, san: 'Ke3', class: 'mistake', best_uci: null }], analysis: null };
    };
  });
  await page.click('[data-lesson="opposition"]');
  const claim = page.locator('[data-action="claim-draw"]');
  await claim.waitFor({ state: 'attached' });
  for (const uci of ['d3e3', 'e3d3', 'd3e3', 'e3d3']) {
    assert.ok(await claim.isHidden());
    await page.evaluate((move) => window.openplyPractice.playSession(move), uci);
  }
  await page.locator('.practice-coach .practice-claim').waitFor();
  await look('claim', '.practice-controls .btn, .practice-claim');
  await claim.focus();
  await page.keyboard.press('Enter');
  await page.locator('.practice-review').waitFor();
  assert.equal(await page.evaluate(() => window.saved.result), '1/2-1/2');
  assert.ok(await claim.isHidden());
  assert.equal(await page.evaluate(() => document.activeElement.dataset.action), 'flip');
  assert.equal(await page.locator('.practice-mistake b').textContent(), 'Fehler');
  await look('claimed', '.practice-controls .btn, .practice-mistake *');
  await page.click('[data-action="home"]');
  await page.locator('[data-lesson="opposition"] .practice-complete').waitFor();
  assert.deepEqual(errors, []);
  console.log('Practice strength, draw claim and grades work.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser.close();
  await server.close();
}
