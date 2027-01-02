// Stepping through whole games in Review and on the Analysis board moves and resizes nothing, and the
// Analysis coach, trial moves without spoilers and the explored opening show the right thing.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium.
import assert from 'node:assert/strict';
import { Chess } from 'chess.js';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const SIZES = [[1100, 640], [1280, 720], [1600, 900]];
const shots = process.env.SHOTS;
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const browser = await launch();
const settle = page => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
const shot = (page, name) => shots && page.screenshot({ path: `${shots}/${name}.png` });

/** Lines like the engine's: none once the game is over. */
function analyse(fen, depth) {
  const lines = new Chess(fen).moves({ verbose: true }).slice(0, 3)
    .map((move, i) => ({ uci: move.lan, score: { kind: 'cp', value: 30 - 10 * i }, pv: [move.lan], depth, nodes: null }));
  return { fen, depth, lines };
}

async function open(hash, [width, height]) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', error => page.errors.push(error.message));
  await page.exposeFunction('fakeAnalyse', analyse);
  await page.goto(`${server.resolvedUrls.local[0]}?games=3#${hash}`, { waitUntil: 'commit' });
  await page.waitForFunction(() => window.openply);
  await page.evaluate(() => {
    for (const source of [window.openply.source, window.openply.review.ctl.source]) source.analysePosition = (fen, depth) => window.fakeAnalyse(fen, depth);
  });
  return page;
}

const places = (page, selectors) => page.evaluate(list => Object.fromEntries(list.map(s => {
  const r = document.querySelector(s)?.getBoundingClientRect();
  return [s, r ? [r.left, r.top, r.width, r.height].map(Math.round).join(' ') : 'none'];
})), selectors);

/** Every panel keeps its place, and the coach's buttons stay inside the card and above the controls. */
async function review(game, layout, size) {
  const name = `review ${game} ${layout} ${size.join('x')}`;
  const page = await open(`/review/${game}`, size);
  await page.locator('[data-action=tour]').first().waitFor();
  await page.evaluate(l => {
    const { ctl } = window.openply.review;
    ctl.updateSettings({ review_layout: l });
    ctl.startReview();
  }, layout);
  await page.locator('.app[data-screen=review]').waitFor();
  const total = await page.evaluate(() => window.openply.review.store.state.bundle.game.moves.length);
  const panels = ['#coach', '#coach .coach-head', '#coach .coach-actions', '#board', '.controls', '#moves'];
  let first = null;
  const wrong = [];
  for (let ply = 0; ply <= total; ply++) {
    await page.evaluate(p => window.openply.review.ctl.goto(p), ply);
    await settle(page);
    // The start position has the game's introduction, without a move's buttons.
    if (!ply) continue;
    const at = await places(page, panels);
    first ??= at;
    for (const s of panels) if (at[s] !== first[s]) wrong.push(`move ${ply} ${s}: ${first[s]} -> ${at[s]}`);
    const over = await page.evaluate(() => {
      const r = s => document.querySelector(s).getBoundingClientRect();
      return [r('#coach .coach-actions').bottom - r('#coach').bottom, r('#coach').bottom - r('.controls').top].map(Math.round);
    });
    if (over.some(px => px > 1)) wrong.push(`move ${ply}: the card's buttons or the card run over by ${over}`);
    if (ply === 16 && layout === 'wide') await shot(page, `${game}-move16-${size.join('x')}`);
  }
  assert.deepEqual(wrong, [], `${name}: something moves`);
  assert.deepEqual(page.errors, []);
  await page.close();
  return `${name}: ${total} moves, nothing moves`;
}

async function load(page, pgn) {
  await page.locator('.an-board cg-board').waitFor();
  await page.locator('.an-tools [data-an="load"]').click();
  await page.locator('#anLoadText').fill(pgn);
  await page.locator('#anLoad [data-an=loadApply]').first().click();
  await page.locator('.an-move').first().waitFor();
  await page.evaluate(() => document.activeElement?.blur());
  if (!await page.locator('#anCoach').isVisible()) await page.locator('#anReview').evaluate(el => el.click());
  await page.locator('#anCoach').waitFor();
}

async function analysis(size) {
  const name = `analysis ${size.join('x')}`;
  const page = await open('/analysis', size);
  await load(page, '1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. c3 Nf6 5. d4 exd4 6. cxd4 Bb4+ 7. Nc3 Nxe4 8. O-O Bxc3 9. d5 Bf6 10. Re1 Ne7 11. Rxe4 d6 *');
  const total = await page.locator('.an-move').count();
  await page.locator('.an-move').first().click();
  await page.locator('#anCoach .an-coach-head').waitFor();
  await page.evaluate(() => document.activeElement?.blur());
  const panels = ['#anCoach', '#anBoard', '#anEngineCard', '.an-moves', '.an-tools', '.an-nav'];
  let first = null;
  const wrong = [];
  for (const key of ['ArrowRight', 'ArrowLeft']) {
    for (let i = 1; i < total; i++) {
      await page.keyboard.press(key);
      for (const wait of [false, true]) {
        // At once, and again with the move's grade on the card.
        if (wait) await page.waitForFunction(() => document.querySelector('#anCoach .an-coach-head') && document.querySelector('#anCoach').innerText.includes(document.querySelector('.an-move.is-current').innerText.trim().split(/\s/).at(-1)));
        const at = await places(page, panels);
        first ??= at;
        for (const s of panels) if (at[s] !== first[s]) wrong.push(`${key} ${i} ${s}: ${first[s]} -> ${at[s]}`);
      }
    }
  }
  assert.deepEqual(wrong, [], `${name}: something moves`);
  assert.deepEqual(Object.entries(first).filter(([, box]) => box === 'none'), [], `${name}: a panel was not found`);
  assert.deepEqual(page.errors, []);
  await page.close();
  return `${name}: ${total} moves there and back, nothing moves`;
}

/** The coach card follows the board after a visit to the start, and a game-ending move is graded. */
async function analysisCoach() {
  const page = await open('/analysis', [1600, 900]);
  await load(page, '1. e4 c5 2. Bc4 d6 3. f4 Nc6 *');
  const coach = page.locator('#anCoach');
  await page.locator('.an-move').first().click();
  await coach.locator('.an-coach-head').waitFor();
  const text = await coach.innerText();
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press('ArrowLeft');
  await page.waitForFunction(() => document.querySelector('#anCoach .an-muted'));
  await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(500);
  assert.equal(await coach.innerText(), text, 'the coach keeps the start position\'s text on e4');
  await shot(page, 'analysis-coach-back');
  await page.close();

  const mate = await open('/analysis', [1600, 900]);
  await load(mate, '1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6 4. Qxf7# 1-0');
  await mate.locator('.an-move').nth(6).click();
  await mate.locator('#anCoach[data-cls=best] .an-coach-head').waitFor();
  assert.match(await mate.locator('#anCoach').innerText(), /checkmate/i);
  assert.ok(await mate.locator('#anBoard .board-badge').count(), 'the mating move has no badge');
  await shot(mate, 'analysis-mate');
  await mate.close();
  return 'analysis coach: right after going back, checkmate graded';
}

async function spoilerFree() {
  const page = await open('/review/game-3', [1280, 720]);
  await page.locator('[data-action=tour]').first().waitFor();
  const call = (method, ...args) => page.evaluate(([m, a]) => window.openply.review.ctl[m](...a), [method, args]);
  await call('startReview');
  await call('startSpoilerFree', 'b');
  await settle(page);
  const panels = ['#coach', '#coach .coach-actions', '#board', '.controls', '#openingHeader'];
  const before = await places(page, panels);
  const real = await page.evaluate(() => window.openply.review.store.state.bundle.openings[1].name);
  await call('exploreMove', 'g2g4');
  await page.waitForFunction(() => window.openply.review.store.state.explore?.feedback?.graded);
  await settle(page);
  await shot(page, 'spoiler-trial-move');
  assert.equal(await page.locator('#board .board-badge').count(), 0, 'a trial move shows its grade');
  assert.equal(await page.locator('#board .op-board-arrows path').count(), 0, 'a trial move shows arrows');
  assert.ok(!(await page.locator('#openingHeader').innerText()).includes(real), 'the header names the game\'s opening');
  assert.match(await page.locator('#coach').innerText(), /return to the game/);
  assert.deepEqual(await places(page, panels), before, 'a trial move shifts a panel');
  await page.locator('.ctl-row [data-action=next]').click();
  await page.waitForFunction(() => !window.openply.review.store.state.explore);
  assert.equal(await page.evaluate(() => window.openply.review.store.state.ply), 0);
  assert.deepEqual(page.errors, []);
  await page.close();
  return 'spoiler-free: a trial move gives nothing away and Next returns';
}

try {
  const jobs = [analysisCoach, spoilerFree, ...SIZES.map(size => () => analysis(size)),
    ...['game-3', 'game-1', 'game-2'].flatMap(game => ['wide', 'classic'].flatMap(layout => SIZES.map(size => () => review(game, layout, size))))];
  const failed = [];
  await Promise.all(Array.from({ length: 6 }, async () => {
    for (let job = jobs.shift(); job; job = jobs.shift()) {
      try { console.log(await job()); } catch (error) { failed.push(error); console.error(error.message.slice(0, 1500)); }
    }
  }));
  if (failed.length) {
    await saveFailure(browser, failed[0]);
    throw failed[0];
  }
} finally {
  await browser.close();
  await server.close();
}
