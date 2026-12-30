// One coach on every main screen: the built-in talk without a model, and typed questions with one.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium;
// SHOTS=<dir> also saves screenshots. The model is a stand-in inside the page; nothing is sent.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const SIZES = [[1280, 860], [390, 750], [360, 640]];
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function open(width, height, hash, games = 3) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce', deviceScaleFactor: process.env.SHOTS ? 2 : 1 });
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', error => page.errors.push(error.message));
  page.on('request', request => {
    if (!/^(blob|data):/.test(request.url()) && !request.url().startsWith(base)) page.errors.push(`contacted ${request.url()}`);
  });
  await page.goto(`${base}?games=${games}${hash}`);
  // Everything a model would be asked goes through these.
  await page.waitForFunction(() => window.openply?.source);
  await page.evaluate(() => {
    window.asked = [];
    window.openply.source.coachChat = async request => {
      window.asked.push(request);
      const fen = request.fen;
      const move = fen && window.lineFor?.[fen];
      const segments = [{ kind: 'text', text: 'The idea is to use the most active piece first' }];
      if (move) segments.push({ kind: 'text', text: ', starting with ' }, { kind: 'move', text: move.san, check: 'engine', san: move.san, uci: move.line[0], fen, line: move.line, line_san: [move.san] });
      segments.push({ kind: 'text', text: '.' });
      if (request.scope === 'archive') return { reply: { segments, illegal_moves: [] }, model: 'fake', games: [{ id: 'game-3', label: 'A game' }] };
      return { reply: { segments, illegal_moves: [] }, model: 'fake', games: [] };
    };
    for (const name of ['coachListModels', 'coachTestConnection']) {
      window.openply.source[name] = async request => { window.asked.push(request); return { models: ['small:4b'], model: 'fake', elapsed_ms: 900, on_this_computer: true }; };
    }
  });
  return page;
}

const configure = page => page.evaluate(() => window.openply.review.ctl.updateSettings({ coach_ai_provider: 'ollama', coach_ai_ollama_model: 'fake' }));
const settle = page => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
const shot = (page, name) => (process.env.SHOTS ? page.screenshot({ path: join(process.env.SHOTS, `${name}-${page.viewportSize().width}.png`) }) : null);
/** The drawer fits: nothing sticks out sideways, and the input can be reached. */
async function fits(page, where, reach = '.cc-input') {
  const wide = await page.evaluate(() => {
    const el = [...document.querySelectorAll('.coach-chat')].find(x => x.getClientRects().length);
    const r = el.getBoundingClientRect();
    return { left: r.left, right: r.right, page: document.documentElement.scrollWidth, width: innerWidth };
  });
  assert.ok(wide.left >= -1 && wide.right <= wide.width + 1 && wide.page <= wide.width + 1, `${where}: ${JSON.stringify(wide)}`);
  const last = page.locator(`.coach-chat:visible ${reach}`);
  await last.scrollIntoViewIfNeeded();
  assert.ok(await last.isVisible(), `${where}: ${reach}`);
}

/** Open the coach card's Ask popover when the conversation has not started yet. */
async function openAskMenu(page) {
  const trigger = page.locator('#coach [data-coach-menu="coachAskMenu"]:visible');
  if (await trigger.count()) {
    const expanded = await trigger.getAttribute('aria-expanded');
    if (expanded !== 'true') await trigger.click();
    await page.locator('#coachAskMenu:popover-open').waitFor();
  }
}

async function askStarter(page, where) {
  const drawer = page.locator('.coach-chat:visible');
  const inPlace = page.locator('.coach-chat:visible, [data-coach-menu="coachAskMenu"]:visible, [data-cc-own]:visible').first();
  await inPlace.waitFor();
  if (await page.locator('.cc-toggle:visible[aria-expanded=false]').count()) await drawer.locator('.cc-toggle').click();
  // In Review the questions wait in the Ask menu until the conversation opens.
  await openAskMenu(page);
  // In Review and on the summary the question box comes out when it is wanted.
  const own = page.locator('[data-cc-own]:visible');
  if (await own.count()) await own.click();
  await fits(page, where);
  await shot(page, `${where}-starters`);
  await drawer.locator('.cc-input').fill('What matters here?');
  await drawer.locator('.cc-form [type=submit]').click();
  await drawer.getByText('most active piece').first().waitFor();
  assert.ok(await drawer.getByText('Coach · fake').count(), `${where}: the model is named`);
  await fits(page, where);
  await shot(page, where);
  return page.evaluate(() => window.asked.at(-1));
}

/** The board is all there, and the coach is not on top of it. */
async function boardIsClear(page, where) {
  const { board, card, height } = await page.evaluate(() => {
    const box = s => { const r = document.querySelector(s).getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; };
    return { board: box('#board'), card: box('#coach'), height: innerHeight };
  });
  assert.ok(board.top >= 0 && board.bottom <= height, `${where}: board ${JSON.stringify(board)}`);
  assert.ok(card.left >= board.right || card.bottom <= board.top + 1, `${where}: ${JSON.stringify({ board, card })}`);
}

/** Without a model: every offered question gets its stored answer, by mouse and by keyboard. */
async function talk(page) {
  const size = await page.evaluate(() => document.querySelector('#board').offsetWidth);
  const { mistakePly, soundPly } = await page.evaluate(() => {
    const notes = window.openply.review.store.state.bundle.coach;
    const mistake = notes.find(n => n.replies?.length === 3 && n.class === 'mistake');
    const sound = notes.find(n => n.class === 'good' || n.class === 'best');
    return { mistakePly: mistake.ply, soundPly: sound.ply };
  });
  const ply = mistakePly;
  // The move changes on the next frame, which a busy machine can draw late.
  const goto = async at => {
    await page.evaluate(p => window.openply.review.ctl.goto(p), at);
    await page.waitForFunction(p => window.openply.review.store.state.ply === p, at);
  };
  // Steady single-row footer height across error and sound moves, with zero horizontal overflow.
  await goto(soundPly);
  const soundFooter = await page.evaluate(() => {
    const f = document.querySelector('#coach .coach-actions');
    return { h: Math.round(f.getBoundingClientRect().height), overflow: f.scrollWidth > f.clientWidth + 1 };
  });
  assert.equal(soundFooter.overflow, false, 'sound move footer must not overflow');
  await goto(ply);
  const mistakeFooter = await page.evaluate(() => {
    const f = document.querySelector('#coach .coach-actions');
    return { h: Math.round(f.getBoundingClientRect().height), overflow: f.scrollWidth > f.clientWidth + 1 };
  });
  assert.equal(mistakeFooter.overflow, false, 'mistake move footer must not overflow');
  assert.equal(mistakeFooter.h, soundFooter.h, `footer height jumped between moves (${soundFooter.h}px vs ${mistakeFooter.h}px)`);

  // Keyboard menu navigation: ArrowDown opens Ask, arrows stay out of Review navigation, Escape returns focus.
  const askTrigger = page.locator('#coach [data-coach-menu="coachAskMenu"]');
  await askTrigger.focus();
  await page.keyboard.press('ArrowDown');
  await page.locator('#coachAskMenu:popover-open').waitFor();
  assert.ok(await page.evaluate(() => document.activeElement?.closest('#coachAskMenu')), 'ArrowDown moves focus into Ask menu');
  // The card changes behind the open menu, as when a rewritten note arrives: the menu and its focus stay.
  await page.keyboard.press('ArrowDown');
  const focused = () => page.evaluate(() => document.activeElement?.closest('#coachAskMenu .tm-item')?.textContent);
  const item = await focused();
  await page.evaluate(() => window.openply.review.store.set({ deeperOpen: true }));
  await page.locator('#coach .deeper').waitFor({ state: 'attached' });
  await settle(page);
  assert.equal(await page.locator('#coachAskMenu:popover-open').count(), 1, 'the menu stays open when the card changes');
  assert.ok(item);
  assert.equal(await focused(), item, 'the focus stays on its item when the card changes');
  await page.evaluate(() => window.openply.review.store.set({ deeperOpen: false }));
  await page.locator('#coach .deeper').waitFor({ state: 'detached' });
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.evaluate(() => window.openply.review.store.state.ply), ply, 'ArrowRight inside open menu must not step Review');
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#coachAskMenu:popover-open').count(), 0, 'Escape closes Ask menu');
  assert.ok(await page.evaluate(() => document.activeElement?.matches('[data-coach-menu="coachAskMenu"]')), 'Escape returns focus to Ask trigger');

  // More menu click-through: open Explore via keyboard, verify steady footer, and return to review.
  await page.locator('#coach [data-coach-menu="coachMoreMenu"]').click();
  await page.locator('#coachMoreMenu:popover-open').waitFor();
  await page.locator('#coachMoreMenu [data-action="startExplore"]').click();
  await page.locator('#coach [data-action="exitExplore"]').waitFor();
  const exploreFooterH = await page.locator('#coach .coach-actions').evaluate(el => Math.round(el.getBoundingClientRect().height));
  assert.equal(exploreFooterH, mistakeFooter.h, `footer height jumped in Explore (${mistakeFooter.h}px vs ${exploreFooterH}px)`);
  await page.locator('#coach [data-action="exitExplore"]').click();
  await page.locator('#coach [data-coach-menu="coachMoreMenu"]').waitFor();

  await openAskMenu(page);
  await page.locator('#coachAskMenu [data-cc-built]:visible').nth(1).waitFor();
  await page.locator('#coachAskMenu [data-cc-built]:visible').first().click();
  const said = page.locator('.cc-msg.is-coach:visible');
  assert.equal(await said.count(), 1);
  assert.ok(await page.getByText('Coach · built in').isVisible());
  assert.ok(await page.locator('.cc-setup:visible').count(), 'says once that typing needs a model');
  const talkingFooterH = await page.locator('#coach .coach-actions').evaluate(el => Math.round(el.getBoundingClientRect().height));
  assert.equal(talkingFooterH, mistakeFooter.h, `footer height jumped in talking state (${mistakeFooter.h}px vs ${talkingFooterH}px)`);
  await boardIsClear(page, 'talk');
  await shot(page, 'talk');
  for (let n = 2; await page.locator('.coach-chat [data-cc-built]:visible').count(); n += 1) {
    assert.ok(await page.evaluate(() => document.activeElement.matches('[data-cc-built]')), 'focus moves to the next question');
    await page.keyboard.press('Enter');
    assert.equal(await said.count(), n, 'one question asked, one answered');
  }
  const total = await said.count();
  assert.ok(total >= 2);
  // Another move: its own note has the room, and the talk about this one is folded, not lost.
  await goto(ply - 1);
  await page.waitForFunction(() => [...document.querySelectorAll('.cc-msg.is-coach')].filter(el => el.getClientRects().length).length === 0);
  assert.equal(await said.count(), 0);
  await openAskMenu(page);
  await page.locator('#coachAskMenu [data-cc-earlier]:visible').click();
  assert.equal(await said.count(), total);
  await page.locator('[data-cc-about]').first().click();
  await page.waitForFunction(p => window.openply.review.store.state.ply === p, ply);
  await page.waitForFunction(expected => [...document.querySelectorAll('.cc-msg.is-coach')].filter(el => el.getClientRects().length).length === expected, total);
  assert.equal(await said.count(), total, 'the talk is still there');
  assert.equal(await page.evaluate(() => document.querySelector('#board').offsetWidth), size, 'the board keeps its size');
}

const offer = (page, words) => page.locator('[data-cc-built]:visible', { hasText: words });
const lastAnswer = page => page.locator('.cc-msg.is-coach:visible').last();

/** Insights without a model: from a finding to an example game, and on to its training. */
async function insightsTalk(page) {
  await offer(page, 'What should I work on first?').click();
  await fits(page, 'insights talk', '.cc-starters');
  await offer(page, 'Which games').click();
  await shot(page, 'insights-talk');
  await page.locator('.cc-next:visible button').first().click();
  await page.waitForFunction(() => location.hash.startsWith('#/review/'));
  await page.evaluate(() => { location.hash = '#/insights'; });
  await lastAnswer(page).waitFor();
  for (let n = 0; n < 6 && !(await offer(page, 'train').count()); n += 1) await page.locator('[data-cc-built]:visible').first().click();
  await offer(page, 'train').first().click();
  await page.locator('.cc-next:visible button', { hasText: 'Train this' }).click();
  await page.waitForFunction(() => location.hash.startsWith('#/train'));
}

/** The Analysis board without a model: the position, the move just tried and the engine's line. */
async function analysisTalk(page) {
  await page.locator('[data-an=load]').first().click();
  await page.locator('#anLoadText').fill(await page.evaluate(() => {
    const { moves } = window.openply.review.store.state.bundle.game;
    return moves.slice(0, 26).map((m, i) => (i % 2 ? m.san : `${i / 2 + 1}. ${m.san}`)).join(' ');
  }));
  await page.locator('[data-an=loadApply]').click();
  for (const step of ['first', ...Array(22).fill('next')]) await page.locator(`.an-nav [data-an=${step}]`).click();
  await offer(page, 'What did').click();
  await offer(page, 'Who is better').or(offer(page, 'What does')).first().click();
  const tried = page.locator('.cc-msg.is-coach:visible');
  const count = await tried.count();
  assert.ok(count >= 2);
  await fits(page, 'analysis talk', '.cc-starters');
  await shot(page, 'analysis-talk');
  await offer(page, 'How does it go on').click();
  // The answer belongs to its position: another one has its own questions, and there is a way back.
  const fen = await page.locator('#anFen').inputValue();
  await page.locator('.cc-next:visible button').first().click();
  await page.waitForFunction(was => document.querySelector('#anFen').value !== was, fen);
  await page.locator('[data-cc-about]:visible').last().click();
  await page.waitForFunction(was => document.querySelector('#anFen').value === was, fen);
}

/** With a model that is slow and then fails: the built-in coach goes on, and nothing typed is lost. */
async function failing(page) {
  await page.evaluate(() => { window.openply.source.coachChat = request => { window.asked.push(request); return new Promise((_ok, no) => { window.failNow = () => no(new Error('Coach AI: the model did not answer in time')); }); }; });
  // A move not talked about yet.
  await page.evaluate(() => window.openply.review.ctl.goto(window.openply.review.store.state.bundle.coach.filter(n => n.replies?.length === 3 && n.class === 'mistake')[1].ply));
  await page.waitForFunction(() => !document.querySelector('#coach .cc-msg'));
  await openAskMenu(page);
  await page.locator('#coachAskMenu [data-cc-own]:visible').click();
  const input = page.locator('.cc-input:visible');
  await input.fill('And then?');
  await page.keyboard.press('Enter');
  await page.locator('[data-cc-built]:visible').first().click();
  await page.getByText('Coach · built in').first().waitFor();
  // Repainting the card around the box keeps what is being typed, and the cursor.
  await input.click();
  await page.keyboard.type('half a thou');
  await page.evaluate(() => window.openply.review.ctl.updateSettings({ coach_avatar: false }));
  await page.waitForFunction(() => !document.querySelector('#coach .coach-avatar'));
  await page.keyboard.type('ght');
  assert.equal(await input.inputValue(), 'half a thought');
  await input.fill('');
  await page.evaluate(() => window.failNow());
  await page.waitForFunction(() => document.querySelector('#coach .cc-status').textContent);
  assert.equal(await input.inputValue(), 'And then?');
  assert.ok(await page.getByText('Coach · built in').count());
  await boardIsClear(page, 'failing');
}

/** Kept apart: the card answers in place, and the model has its own box. */
async function apart(page) {
  await page.evaluate(() => window.openply.review.ctl.updateSettings({ coach_ai_separate: true }));
  await page.locator('#coachChat .cc-toggle').waitFor();
  assert.equal(await page.locator('#coach .coach-chat').count(), 0);
  await openAskMenu(page);
  await page.locator('#coachAskMenu [data-coach-reply]:visible').first().click();
  assert.ok(await page.locator('.coach-answer').isVisible());
  await page.evaluate(() => window.openply.review.ctl.updateSettings({ coach_ai_separate: false }));
  await page.locator('#coach .coach-chat').waitFor({ state: 'attached' });
}

/** The first question on the summary fails: it comes back in its box, on screen and not under a pinned button. */
async function failingOnSummary(page) {
  await page.evaluate(() => {
    window.answering = window.openply.source.coachChat;
    window.openply.source.coachChat = async () => { throw new Error('Coach AI: the model did not answer in time'); };
  });
  await page.locator('.coach-chat:visible .chip-btn').first().click();
  await page.locator('.cc-status .is-wrong').waitFor();
  const seen = await page.evaluate(() => {
    const el = [...document.querySelectorAll('.cc-input')].find(x => x.getClientRects().length);
    const r = el.getBoundingClientRect();
    return { value: el.value, bottom: r.bottom, height: innerHeight, onTop: document.elementFromPoint(r.left + r.width / 2, r.bottom - 6) === el };
  });
  assert.ok(seen.value && seen.bottom <= seen.height && seen.onTop, `summary: a failed question is out of view: ${JSON.stringify(seen)}`);
  await page.evaluate(() => { window.openply.source.coachChat = window.answering; });
  await page.locator('.coach-chat:visible .cc-input').fill('');
}

async function solvePuzzle(page) {
  await page.evaluate(() => { location.hash = '#/train/puzzles'; });
  const solution = page.locator('.train-body [data-action=solution]').first();
  await solution.waitFor();
  assert.equal(await page.locator('.coach-chat:visible').count(), 0, 'no coach on an unsolved puzzle');
  await solution.click();
}

const screens = {
  summary: async page => page.locator('[data-action=tour]').first().waitFor(),
  review: async page => { await page.evaluate(() => window.openply.review.ctl.startReview(null, 9)); await page.locator('.coach-card').waitFor(); },
  guide: async page => {
    await page.locator('[data-action=tour]').first().click();
    await page.locator('.guide-host [aria-current]').waitFor({ state: 'attached' });
  },
  analysis: async page => {
    await page.evaluate(() => { location.hash = '#/analysis'; });
    await page.locator('#shell[data-route="analysis"]').waitFor();
    await page.locator('#anCoachChat .coach-chat:visible').waitFor();
  },
  insights: async page => {
    await page.evaluate(() => { location.hash = '#/insights'; });
    await page.locator('#shell[data-route="insights"]').waitFor();
    await page.locator('#insBody[data-state]:not([data-state="loading"])').waitFor();
    await page.locator('#insCoachChat .coach-chat:visible').waitFor();
  },
  train: solvePuzzle,
};
const only = process.env.ONLY?.split(',');

async function check([width, height]) {
  for (const [name, reach] of Object.entries(screens)) {
    if (only && !only.includes(name)) continue;
    // A few games are too few for the report to find anything.
    const page = await open(width, height, '#/review/game-3', name === 'insights' ? 200 : 3);
    await page.locator('[data-action=tour]').first().waitFor();
    if (name !== 'train') {
      await reach(page);
      await settle(page);
      assert.equal(await page.locator('.cc-input:visible, [data-cc-own]:visible, [data-action=guideAskCoach]').count(), 0, `${name}: no typed questions without a model`);
      if (name === 'review') {
        const height = await page.locator('.coach-body').evaluate(el => el.clientHeight);
        assert.ok(height >= 48, `Review at ${width}: only ${height}px for the explanation`);
        await talk(page);
      }
      if (name === 'insights') await insightsTalk(page);
      if (name === 'analysis') await analysisTalk(page);
      assert.deepEqual(await page.evaluate(() => window.asked), [], `${name}: nothing asked without a model`);
      await configure(page);
      if (name === 'analysis' || name === 'insights') {
        // As a user would: change it in Settings and come back.
        await page.evaluate(() => { location.hash = '#/settings'; });
        await page.locator('#set-coachai').waitFor();
        await reach(page);
      }
    } else {
      await configure(page);
      await reach(page);
    }
    if (name === 'guide') await page.locator('[data-action=guideAskCoach]').click();
    if (name === 'summary') await failingOnSummary(page);
    const request = await askStarter(page, name);
    assert.equal(request.scope, { summary: 'game', insights: 'archive' }[name] ?? 'position', name);
    if (name === 'train') assert.ok(request.exercise?.solution.length, 'the finished exercise goes along');
    assert.equal((await page.evaluate(() => window.asked)).length, 1, `${name}: one question, one request`);
    if (name === 'insights' || name === 'analysis') {
      assert.ok(request.history.some(turn => turn.built_in && turn.role === 'assistant'), `${name}: the model hears what was already said`);
    }
    if (name === 'review') {
      assert.ok(request.history.some(turn => turn.built_in && turn.role === 'assistant'), 'the model hears what was already said');
      await failing(page);
      await apart(page);
    }
    assert.deepEqual(page.errors, [], name);
    await page.close();
  }
  console.log(`${width}x${height} ok`);
}

try {
  browser = await launch();
  await Promise.all(SIZES.map(check));
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
