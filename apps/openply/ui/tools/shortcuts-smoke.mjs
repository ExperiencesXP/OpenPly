// The shortcut list opens from ? and from its buttons, keeps focus inside, closes on Escape and
// gives the focus back. It lists only the shortcuts of the screen and keeps ? out of text fields.
// Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function open(hash, viewport = { width: 1280, height: 860 }, locale = 'en', games = 12) {
  const context = await browser.newContext({ viewport, reducedMotion: 'reduce', locale: 'en-GB' });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  await page.goto(`${base}?games=${games}&locale=${locale}${hash}`);
  await page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
  return page;
}

async function pressHelp(page) {
  await page.keyboard.press('?');
  await page.locator('.modal-shortcuts').waitFor();
}

async function closeHelp(page) {
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => !document.querySelector('.modal-shortcuts'));
}

async function headings(page) {
  return page.locator('.modal-shortcuts h3').allInnerTexts();
}

async function modalText(page) {
  return page.locator('.modal-shortcuts').innerText();
}

async function visibleDialogs(page) {
  return page.evaluate(() => [...document.querySelectorAll('[role="dialog"], [role="alertdialog"]')]
    .filter((el) => !el.closest('[hidden], [inert]'))
    .filter((el) => {
      const style = getComputedStyle(el);
      return style.display !== 'none' && style.visibility !== 'hidden';
    }).length);
}

async function libraryHelp() {
  const page = await open('#/library');
  await page.locator('.lib-row').first().waitFor();

  // The rail entry exists at desktop width and opens the focus-trapped dialog.
  await page.locator('#navHelp').focus();
  await pressHelp(page);
  assert.match(await page.locator('.modal-shortcuts h2').innerText(), /Keyboard shortcuts/);
  assert.equal(await page.locator('.modal-shortcuts [data-close]').innerText(), 'Close');
  assert.equal(await page.evaluate(() => document.querySelector('.modal-shortcuts').contains(document.activeElement)), true, 'focus moves into the dialog');
  assert.equal((await headings(page))[0], 'Library', 'the current screen is first');
  const text = await modalText(page);
  for (const row of ['Focus the game search', 'Ctrl/⌘ K', 'Toggle favourite on the focused game', 'Close the filters or clear the selection', 'Open this shortcut list']) {
    assert.ok(text.includes(row), `library row: ${row}`);
  }
  await page.keyboard.press('Tab');
  assert.equal(await page.evaluate(() => document.querySelector('.modal-shortcuts').contains(document.activeElement)), true, 'Tab stays inside');
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'navHelp', 'focus returns to the nav button');

  // A second open from the button, and from ? with a page heading focused.
  await page.locator('#navHelp').click();
  await page.locator('.modal-shortcuts').waitFor();
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'navHelp');
  await page.locator('#libTitle').focus();
  await pressHelp(page);
  assert.equal(await page.evaluate(() => document.querySelector('.modal-scrim [role="dialog"]').contains(document.activeElement)), true);
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'libTitle');

  // A CSS-hidden or attribute-hidden role=dialog panel does not block help; the real modal does.
  await page.evaluate(() => {
    for (const [id, how] of [['cssHiddenDialog', 'style'], ['attrHiddenDialog', 'hidden']]) {
      const el = document.createElement('div');
      el.id = id;
      el.setAttribute('role', 'dialog');
      if (how === 'style') el.style.display = 'none';
      else el.hidden = true;
      el.textContent = 'hidden panel';
      document.body.append(el);
    }
  });
  assert.equal(await visibleDialogs(page), 0);
  await page.locator('#libTitle').focus();
  await pressHelp(page);
  await page.keyboard.press('?');
  assert.equal(await page.locator('.modal-shortcuts').count(), 1, 'a second ? does not open another dialog');
  await closeHelp(page);
  await page.evaluate(() => { document.querySelectorAll('#cssHiddenDialog, #attrHiddenDialog').forEach((el) => el.remove()); });

  // Text fields keep their ?.
  const search = page.locator('#libSearch');
  await search.fill('');
  await search.focus();
  await page.keyboard.type('?');
  assert.equal(await search.inputValue(), '?');
  assert.equal(await page.locator('.modal-shortcuts').count(), 0, '? typed into search does not open help');
  await search.fill('');
  await page.locator('#libTitle').focus();
  await page.keyboard.press('Control+K');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'libSearch', 'Ctrl+K focuses the search');
  await page.locator('#libTitle').focus();
  await page.keyboard.press('/');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'libSearch', '/ focuses the search');
  assert.equal(await search.inputValue(), '', '/ is not typed into the field');
  await search.focus();
  await page.keyboard.type('/');
  assert.equal(await search.inputValue(), '/', '/ typed into a field stays there');
  await page.locator('#libTitle').focus();
  await page.keyboard.press('Escape');
  await search.fill('');

  // F toggles the favourite on the focused game row.
  const fav = page.locator('.lib-row .lr-fav').first();
  const beforeFav = await fav.getAttribute('aria-pressed');
  await page.locator('.lib-row .lr-main').first().focus();
  await page.keyboard.press('f');
  await page.waitForFunction((value) => document.querySelector('.lib-row .lr-fav')?.getAttribute('aria-pressed') !== value, beforeFav);
  assert.notEqual(await fav.getAttribute('aria-pressed'), beforeFav, 'F toggles the focused game favourite');

  assert.deepEqual(page.errors, []);
  await page.context().close();
}

async function reviewHelp() {
  const page = await open('#/review/game-1?ply=6');
  await page.waitForFunction(() => window.openply?.review?.store.state.bundle && window.openply.review.store.state.screen === 'review');
  const state = () => page.evaluate(() => {
    const s = window.openply.review.store.state;
    return { ply: s.ply, flipped: s.flipped, explore: !!s.explore, retry: s.retry?.ply ?? null, variation: s.variation?.kind ?? null, screen: s.screen };
  });
  const before = await state();
  assert.equal(await visibleDialogs(page), 0);
  await page.locator('#navHelp').focus();
  await pressHelp(page);
  const text = await modalText(page);
  for (const row of ['Show or hide the continuation', 'Retry the move when it can be improved', 'Explore the position or leave exploring', 'Show the best move', 'Draw an arrow', 'Send the message', 'Close the line study']) {
    assert.ok(text.includes(row), `review row: ${row}`);
  }
  assert.deepEqual(await state(), before, '? itself does not act on the Review screen');
  for (const key of ['ArrowRight', 'f', 'b', 'r', 'e', 'Space']) await page.keyboard.press(key);
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  assert.deepEqual(await state(), before, 'Review shortcuts do not run behind the open dialog');
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'navHelp');

  // The review keys work once the dialog is gone.
  await page.evaluate(() => { document.activeElement?.blur(); });
  await page.keyboard.press('f');
  await page.waitForFunction((flipped) => window.openply.review.store.state.flipped === flipped, !before.flipped);
  assert.equal((await state()).flipped, !before.flipped, 'F flips the board');
  await page.keyboard.press('f');
  await page.waitForFunction((flipped) => window.openply.review.store.state.flipped === flipped, before.flipped);
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction((ply) => window.openply.review.store.state.ply === ply, before.ply + 1);
  assert.equal((await state()).ply, before.ply + 1, 'Right goes to the next move');
  await page.keyboard.press('Home');
  await page.waitForFunction(() => window.openply.review.store.state.ply === 0);
  assert.equal((await state()).ply, 0);
  await page.keyboard.press('End');
  await page.waitForFunction(() => window.openply.review.store.state.ply > 0);
  assert.ok((await state()).ply > 0);
  await page.evaluate(() => window.openply.review.ctl.goto(6));
  await page.waitForFunction(() => window.openply.review.store.state.ply === 6);
  await page.evaluate(() => { document.activeElement?.blur(); });
  await page.keyboard.press('Space');
  await page.waitForFunction(() => window.openply.review.store.state.variation != null);
  assert.notEqual((await state()).variation, null, 'Space shows the continuation');
  await page.keyboard.press('Space');
  await page.waitForFunction(() => window.openply.review.store.state.variation == null);
  assert.equal((await state()).variation, null, 'Space hides the continuation again');
  await page.keyboard.press('e');
  await page.waitForFunction(() => !!window.openply.review.store.state.explore);
  assert.equal((await state()).explore, true, 'E explores the position');
  await page.keyboard.press('e');
  await page.waitForFunction(() => !window.openply.review.store.state.explore);
  assert.equal((await state()).explore, false, 'E leaves exploring');
  await page.keyboard.press('b');
  await page.waitForFunction(() => window.openply.review.store.state.variation?.kind === 'best');
  assert.equal((await state()).variation, 'best', 'B shows the best move');
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.openply.review.store.state.variation == null);
  assert.equal((await state()).variation, null, 'Escape leaves the shown line');

  // R retries a move that can be improved.
  const retryPly = await page.evaluate(() => {
    const s = window.openply.review.store.state;
    const index = s.bundle.analysis.plies.findIndex((p, i) => p && s.bundle.coach[i]?.retry_available
      && ['inaccuracy', 'mistake', 'miss', 'blunder'].includes(p.class));
    return index >= 0 ? index + 1 : null;
  });
  if (retryPly != null) {
    await page.evaluate((ply) => window.openply.review.ctl.goto(ply), retryPly);
    await page.waitForFunction((ply) => window.openply.review.store.state.ply === ply, retryPly);
    await page.evaluate(() => { document.activeElement?.blur(); });
    await page.keyboard.press('r');
    await page.waitForFunction((ply) => window.openply.review.store.state.retry?.ply === ply, retryPly);
    assert.equal(await page.evaluate(() => window.openply.review.store.state.retry?.ply ?? null), retryPly, 'R retries the current move');
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => window.openply.review.store.state.retry == null);
    assert.equal(await page.evaluate(() => window.openply.review.store.state.retry?.ply ?? null), null, 'Escape leaves the retry drill');
  }

  // Coach chat: ? is typed, not help.
  const toggle = page.locator('#coachChat .cc-toggle');
  if (await toggle.isVisible().catch(() => false)) {
    await toggle.click();
    const input = page.locator('#coachChat .cc-input');
    if (await input.isVisible().catch(() => false)) {
      await input.fill('');
      await input.focus();
      await page.keyboard.type('?');
      assert.equal(await input.inputValue(), '?');
      assert.equal(await page.locator('.modal-shortcuts').count(), 0, '? in coach chat does not open help');
      await input.fill('');
    }
  }

  assert.deepEqual(page.errors, []);
  await page.context().close();
}

async function analysisHelp() {
  const page = await open('#/analysis', { width: 1280, height: 860 }, 'en', 3);
  await page.locator('.an-board').waitFor();
  await page.locator('#analysisTitle').focus();
  await pressHelp(page);
  const groups = await headings(page);
  assert.deepEqual(groups, ['Analysis', 'On any board', 'Board editor and images', 'Coach chat', 'Line study', 'Everywhere']);
  const text = await modalText(page);
  for (const row of ['Play the engine’s top move', 'Paste a PGN, FEN or board image', 'Paste a board screenshot', 'Close the board editor', 'Go to the start or end of the line', 'Move between games on a chart']) {
    if (row === 'Move between games on a chart') continue;
    assert.ok(text.includes(row), `analysis row: ${row}`);
  }
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'analysisTitle');

  const orientation = () => page.evaluate(() => window.openply.analysis.orientation);
  const first = await orientation();
  await page.keyboard.press('f');
  assert.notEqual(await orientation(), first, 'lower-case f flips the Analysis board');
  await page.keyboard.press('Shift+F');
  assert.equal(await orientation(), first, 'upper-case F flips the Analysis board too');

  // Space plays the top engine move, also when it is pressed before the engine has answered.
  const at = () => page.evaluate(() => { const v = window.openply.analysis; return { ply: v.tree.current.ply, uci: v.tree.current.uci, best: v.displayedEval(v.tree.current.fen)?.evaluation.lines[0]?.uci }; });
  const ready = () => page.waitForFunction(() => { const v = window.openply.analysis; return !!v.displayedEval(v.tree.current.fen)?.evaluation.lines[0]; });
  await ready();
  const { best } = await at();
  await page.keyboard.press('Space');
  assert.deepEqual([(await at()).ply, (await at()).uci], [1, best], 'Space plays the top engine move');
  await page.evaluate(() => { const v = window.openply.analysis; v.tree.back(); v.evals.clear(); v.render(); });
  await page.keyboard.press('Space');
  await page.waitForFunction(() => window.openply.analysis.tree.current.ply === 1);
  // A move clicked in the list does not keep Space; a button reached with Tab does.
  // (1.e4, as the preview only has engine answers for the sample games' positions.)
  await page.evaluate(() => { const v = window.openply.analysis; v.tree.back(); v.play('e2e4'); });
  await page.locator('.an-move', { hasText: 'e4' }).first().click();
  await ready();
  await page.keyboard.press('Space');
  await page.waitForFunction(() => window.openply.analysis.tree.current.ply === 2);
  await page.keyboard.press('Tab');
  assert.ok(await page.evaluate(() => document.activeElement.matches('button:focus-visible, a:focus-visible, input:focus-visible, summary:focus-visible')));
  await page.evaluate(() => document.querySelector('[data-an="flip"]').focus());
  const before = await orientation();
  await page.keyboard.press('Space');
  assert.notEqual(await orientation(), before, 'a button reached by keyboard keeps Space');
  assert.equal((await at()).ply, 2);
  await page.keyboard.press('Space');

  // Notes keep their ? and their spaces.
  await page.locator('#anStudyComment').focus();
  await page.keyboard.type('a ?');
  assert.equal(await page.locator('#anStudyComment').inputValue(), 'a ?');
  assert.equal((await at()).ply, 2);
  assert.equal(await page.locator('.modal-shortcuts').count(), 0, '? in a note does not open help');
  await page.locator('#anStudyComment').fill('');

  // Coach chat keeps its ?.
  const toggle = page.locator('#anCoachChat .cc-toggle');
  if (await toggle.isVisible().catch(() => false)) {
    await toggle.click();
    const input = page.locator('#anCoachChat .cc-input');
    if (await input.isVisible().catch(() => false)) {
      await input.fill('');
      await input.focus();
      await page.keyboard.type('?');
      assert.equal(await input.inputValue(), '?');
      assert.equal(await page.locator('.modal-shortcuts').count(), 0, '? in the Analysis coach chat does not open help');
      await input.fill('');
    }
  }

  assert.deepEqual(page.errors, []);
  await page.context().close();
}

async function trainHelp() {
  const sections = [
    ['', 'Today', ['Play the typed move']],
    ['puzzles', 'Puzzles', ['Get a hint', 'Show the solution', 'Retry the puzzle', 'Go to the next puzzle']],
    ['woodpecker', 'Woodpecker Method', ['Draw an arrow']],
    ['blunder-shield', 'Blunder Shield', ['Mark a square']],
    ['practice', 'Practice', ['Green arrows and marks']],
    ['clock', 'Clock-Management Trainer', ['Play the typed move']],
    ['calculation', 'Calculation', ['Score the typed variation', 'Ctrl/⌘ Enter']],
  ];
  for (const [section, heading, rows] of sections) {
    const page = await open(`#/train${section ? `/${section}` : ''}`, { width: 1280, height: 860 }, 'en', 3);
    await page.locator('#trainTitle').waitFor();
    await page.locator(`#train-tab-${section || 'today'}[aria-selected="true"]`).waitFor();
    await page.locator('#trainPanel:not(:empty)').waitFor();
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    await page.locator('#trainTitle').focus();
    await pressHelp(page);
    const groups = await headings(page);
    assert.equal(groups[0], heading, `Train section ${section || 'today'} names its exercise`);
    assert.ok(!groups.includes('Puzzles') || section === 'puzzles', 'Puzzles group only in Puzzles');
    const text = await modalText(page);
    for (const row of rows) assert.ok(text.includes(row), `${section || 'today'} row: ${row}`);
    if (section === 'puzzles') {
      await closeHelp(page);
      const input = page.locator('.puzzle-entry input');
      if (await input.isVisible().catch(() => false)) {
        await input.focus();
        await page.keyboard.type('?');
        assert.equal(await input.inputValue(), '?');
        assert.equal(await page.locator('.modal-shortcuts').count(), 0, '? in the puzzle move box does not open help');
      }
    } else {
      await closeHelp(page);
    }
    assert.deepEqual(page.errors, []);
    await page.context().close();
  }
}

async function insightsHelp() {
  const page = await open('#/insights/openings', { width: 1280, height: 860 }, 'en', 3);
  await page.locator('#insOpeningSearch').waitFor();
  await page.locator('#insTitle').focus();
  await pressHelp(page);
  const groups = await headings(page);
  assert.deepEqual(groups, ['Insights', 'Coach chat', 'Everywhere']);
  const text = await modalText(page);
  for (const row of ['Move between games on a chart', 'Jump ten games on a chart', 'Pin or unpin a chart tooltip', 'Close a pinned chart tooltip', 'Search openings']) {
    assert.ok(text.includes(row), `insights row: ${row}`);
  }
  await closeHelp(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'insTitle');
  await page.keyboard.press('Control+K');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'insOpeningSearch');
  await page.locator('#insTitle').focus();
  await page.keyboard.press('/');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'insOpeningSearch');
  assert.deepEqual(page.errors, []);
  await page.context().close();
}

async function narrowAndLanguages(shots) {
  const translations = {
    en: { settings: 'Settings', width: [1280, 600, 390, 360] },
    es: { settings: 'Ajustes', width: [1280, 600, 390, 360] },
    de: { settings: 'Einstellungen', width: [1280, 600, 390, 360] },
  };
  for (const [locale, { settings }] of Object.entries(translations)) {
    for (const width of [1280, 600, 390, 360]) {
      const page = await open('#/settings', { width, height: 800 }, locale, 3);
      await page.locator('#setTitle').waitFor();
      assert.equal(await page.locator('#setTitle').innerText(), settings);
      const bar = await page.evaluate(() => document.querySelector('.shell')?.dataset.nav);
      assert.equal(bar, width < 720 ? 'bar' : 'rail', `${locale} ${width}: nav mode`);
      const navHelpVisible = await page.locator('#navHelp').isVisible();
      const settingButtonVisible = await page.locator('#setShortcuts').isVisible();
      if (width < 720) {
        assert.equal(navHelpVisible, false, `${locale} ${width}: the bar does not carry the help entry`);
        assert.equal(settingButtonVisible, true, `${locale} ${width}: Settings still opens the list`);
      } else {
        assert.equal(navHelpVisible, true, `${locale} ${width}: the rail carries the help entry`);
        assert.equal(settingButtonVisible, true);
      }
      // Every visible bar item must have room for its label and stay inside the window.
      const layout = await page.evaluate(() => {
        const list = document.querySelector('.nav-list');
        const items = [...document.querySelectorAll('.nav-list .nav-item')].filter((el) => {
          const r = el.getBoundingClientRect();
          return r.width > 0 && r.height > 0 && !el.closest('[hidden]');
        });
        const clipped = items.filter((el) => el.scrollWidth > el.clientWidth + 1).map((el) => el.innerText.trim());
        return {
          mode: document.querySelector('.shell')?.dataset.nav,
          overflowsBar: list.scrollWidth > list.clientWidth + 1,
          clipped,
        };
      });
      assert.deepEqual(layout.clipped, [], `${locale} ${width}: clipped nav items`);
      const opener = await page.locator('#setShortcuts').boundingBox();
      assert.ok(opener && opener.x >= 0 && opener.x + opener.width <= width + 1, `${locale} ${width}: settings help button fits`);
      if (width === 390 || width === 360) {
        const navBox = await page.locator('.nav').boundingBox();
        assert.ok(navBox && navBox.width <= width + 1, `${locale} ${width}: bar fits`);
      }
      await page.locator('#setShortcuts').click();
      await page.locator('.modal-shortcuts').waitFor();
      assert.equal(await page.evaluate(() => document.querySelector('.modal-shortcuts').contains(document.activeElement)), true, `${locale} ${width}: focus goes into the dialog`);
      assert.equal(await page.locator('.modal-shortcuts [data-close]').innerText(), locale === 'en' ? 'Close' : locale === 'es' ? 'Cerrar' : 'Schließen');
      await closeHelp(page);
      assert.equal(await page.evaluate(() => document.activeElement?.id), 'setShortcuts', `${locale} ${width}: focus returns to Settings button`);
      if (shots && (locale === 'en') && (width === 1280 || width === 390)) {
        const mode = await page.evaluate(() => document.documentElement.dataset.theme);
        for (const theme of ['light', 'dark']) {
          await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
          await page.screenshot({ path: join(shots, `settings-help-${width}-${theme}.png`) });
        }
        await page.evaluate((value) => { document.documentElement.dataset.theme = value || 'light'; }, mode);
      }
      assert.deepEqual(page.errors, []);
      await page.context().close();
    }
  }

  // Screenshots of the list itself at both widths and both themes.
  if (shots) {
    for (const width of [1280, 390]) {
      const page = await open('#/library', { width, height: width === 390 ? 844 : 860 }, 'en');
      await page.locator('.lib-row').first().waitFor();
      await page.locator('#libTitle').focus();
      await pressHelp(page);
      for (const theme of ['light', 'dark']) {
        await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
        await page.screenshot({ path: join(shots, `shortcuts-${width}-${theme}.png`) });
      }
      await closeHelp(page);
      await page.context().close();
    }
  }
}

try {
  browser = await launch();
  const shots = process.env.SHOTS;
  if (shots) await mkdir(shots, { recursive: true });
  await libraryHelp();
  await reviewHelp();
  await analysisHelp();
  await trainHelp();
  await insightsHelp();
  await narrowAndLanguages(shots);
  console.log('The shortcut list opens, stays focus-trapped, closes on Escape and lists the right shortcuts for each screen.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
