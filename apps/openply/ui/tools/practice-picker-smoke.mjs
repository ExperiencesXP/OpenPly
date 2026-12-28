// Run from the UI directory after npm run build. Checks the recent-game picker in Train > Practice:
// list, load more, player filter, empty Library, stepping and starting with the game origin, keyboard
// focus and escape, and the dialog fitting 1280, 390 and 360 px wide windows in both themes.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
const shots = process.env.PICKER_SHOTS;
if (shots) await mkdir(shots, { recursive: true });
let browser;

async function openPage({ games = 25, width = 1280, height = 860, theme = 'dark', locale = 'en' } = {}) {
  const context = await browser.newContext({
    viewport: { width, height },
    reducedMotion: 'reduce',
    colorScheme: theme,
    locale: 'en-GB',
  });
  await context.addInitScript((value) => {
    try {
      const key = 'openply.preview.settings.v2';
      const cur = JSON.parse(localStorage.getItem(key) || '{}');
      localStorage.setItem(key, JSON.stringify({ ...cur, theme: value }));
    } catch {}
    document.addEventListener('DOMContentLoaded', () => {
      document.documentElement.dataset.theme = value;
    });
  }, theme);
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  await page.goto(`${base}?games=${games}&locale=${locale}#/train/practice`);
  await page.waitForFunction(() => document.documentElement.dataset.ready === 'true');
  await page.locator('.practice-home').waitFor();
  return page;
}

async function openPicker(page) {
  await page.locator('[data-action="tab"][data-tab="position"]').click();
  const opener = page.locator('[data-action="pick-game"]');
  await opener.waitFor();
  await opener.focus();
  await opener.click();
  const dialog = page.locator('.practice-picker-modal');
  await dialog.waitFor();
  return dialog;
}

async function closePage(page) {
  assert.deepEqual(page.errors, []);
  await page.context().close();
}

async function functional() {
  const page = await openPage({ games: 25, width: 1280, height: 860 });
  try {
    const dialog = await openPicker(page);
    assert.equal(await dialog.getAttribute('role'), 'dialog');
    assert.equal(await dialog.getAttribute('aria-modal'), 'true');
    await page.locator('#practicePickerSearch:focus').waitFor();
    const rows = page.locator('.practice-picker-row');
    await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 20);
    assert.equal(await rows.count(), 20, 'the first page has 20 newest games');
    const first = rows.first();
    assert.match(await first.locator('.practice-picker-row-players').textContent(), / vs /);
    assert.ok((await first.locator('.practice-picker-row-result').textContent()).trim().length > 0);
    const meta = await first.locator('.practice-picker-row-meta').textContent();
    assert.ok(meta.includes(' · '), 'the row shows its date and opening');

    // Load more appends the rest, removes itself, and keeps keyboard focus on the new rows.
    const more = page.locator('[data-picker-action="load-more"]');
    await more.waitFor();
    await more.focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 25);
    assert.equal(await more.count(), 0);
    assert.equal(await page.evaluate(() =>
      [...document.querySelectorAll('.practice-picker-row')].indexOf(document.activeElement)), 20);

    // Keyboard trap keeps Tab in the dialog and Escape closes it, returning focus to the opener.
    for (let i = 0; i < 4; i++) {
      await page.keyboard.press('Tab');
      assert.ok(await dialog.evaluate((el) => el.contains(document.activeElement)));
    }
    await page.keyboard.press('Escape');
    await page.locator('.practice-picker-modal').waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => document.activeElement?.dataset?.action), 'pick-game');

    await openPicker(page);
    await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 20);

    // Filter by a player name shown in the first row.
    const players = await page.locator('.practice-picker-row').first().locator('.practice-picker-row-players').textContent();
    const side = players.split(' vs ').find((name) => !/thibault/i.test(name)) ?? players.split(' vs ')[0];
    const filter = side.split(' ')[0];
    await page.locator('#practicePickerSearch').fill(filter);
    await page.waitForFunction((name) => {
      const rows = [...document.querySelectorAll('.practice-picker-row')];
      return rows.length > 0 && rows.every((row) => row.textContent.toLowerCase().includes(name.toLowerCase()));
    }, filter);
    await page.locator('#practicePickerSearch').fill('no-such-player-xyz');
    await page.waitForFunction(() =>
      document.querySelector('.practice-picker-status')?.textContent === 'No games match this player.'
      && document.querySelector('.practice-picker-list')?.hidden === true);
    await page.locator('#practicePickerSearch').fill('');
    await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 20);

    // Pick a game, step to a position and start from it.
    const chosen = page.locator('.practice-picker-row').first();
    const gameId = await chosen.getAttribute('data-picker-game');
    const game = await page.evaluate(async (id) => {
      const value = await window.openply.source.getGame(id);
      return { user_color: value.user_color, white: value.white.name, black: value.black.name };
    }, gameId);
    await chosen.click();
    await page.locator('.practice-picker-board cg-board').waitFor();
    const moveButtons = page.locator('.practice-picker-moves [data-picker-ply]');
    assert.ok(await moveButtons.count() > 3, 'the chosen game has moves to step through');
    const colour = await page.locator('#practicePickerColor').inputValue();
    if (game.user_color) assert.equal(colour, game.user_color, 'the side is preset to the owner colour');
    assert.ok(await page.locator('.practice-picker-board').evaluate((el, side) =>
      el.classList.contains(`orientation-${side === 'b' ? 'black' : 'white'}`), colour));
    assert.equal(await page.locator('.practice-picker-ply').textContent(), 'Start position');

    await page.locator('[data-picker-ply="3"]').click();
    assert.equal(await page.locator('.practice-picker-ply').textContent(), `Ply 3 of ${await moveButtons.count()}`);
    assert.equal(await page.locator('.practice-picker-board square.last-move').count(), 2);
    await page.locator('[data-picker-action="next"]').click();
    await page.locator('[data-picker-action="prev"]').click();
    assert.equal(await page.locator('.practice-picker-ply').textContent(), `Ply 3 of ${await moveButtons.count()}`);

    await page.locator('[data-picker-action="practise"]').click();
    await page.locator('.practice-play').waitFor();
    const session = await page.evaluate(() => {
      const current = window.openplyPractice.session;
      return {
        origin: current.origin,
        userColor: current.userColor,
        initialFen: current.initialFen,
        orientation: current.orientation,
      };
    });
    assert.equal(session.origin.game_id, gameId);
    assert.equal(session.origin.ply, 3);
    assert.equal(session.origin.label, `${game.white} vs ${game.black}`);
    assert.equal(session.userColor, colour);
    assert.equal(session.orientation, colour);
    assert.notEqual(session.initialFen, 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1');
  } finally {
    await closePage(page);
  }
}

async function emptyLibrary() {
  const page = await openPage({ games: 0, width: 390, height: 750 });
  try {
    await openPicker(page);
    await page.waitForFunction(() =>
      document.querySelector('.practice-picker-status')?.textContent === 'No games in your Library yet.');
    assert.equal(await page.locator('.practice-picker-list').evaluate((el) => el.hidden), true);
  } finally {
    await closePage(page);
  }
}

async function fit() {
  for (const theme of ['dark', 'light']) {
    for (const [width, height] of [[1280, 860], [390, 750], [360, 640]]) {
      const page = await openPage({ games: 3, width, height, theme });
      try {
        const dialog = await openPicker(page);
        await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 3);
        const listFit = await page.evaluate(() => {
          const modal = document.querySelector('.practice-picker-modal').getBoundingClientRect();
          const body = document.querySelector('.practice-picker-body');
          return {
            inside: modal.left >= 0 && modal.right <= innerWidth && modal.top >= 0 && modal.bottom <= innerHeight,
            sideways: body.scrollWidth - body.clientWidth,
            pageSideways: document.documentElement.scrollWidth - innerWidth,
            theme: document.documentElement.dataset.theme,
          };
        });
        assert.equal(listFit.theme, theme);
        assert.ok(listFit.inside, `list dialog inside ${width}x${height} ${theme}`);
        assert.ok(listFit.sideways <= 1, `list body sideways ${listFit.sideways}px at ${width}px ${theme}`);
        assert.ok(listFit.pageSideways <= 1, `page sideways at ${width}px ${theme}`);
        if (shots) await page.screenshot({ path: `${shots}/picker-list-${width}-${theme}.png` });

        await page.locator('.practice-picker-row').first().click();
        await page.locator('.practice-picker-board cg-board').waitFor();
        const boardFit = await page.evaluate(() => {
          const modal = document.querySelector('.practice-picker-modal').getBoundingClientRect();
          const body = document.querySelector('.practice-picker-body');
          const board = document.querySelector('.practice-picker-board').getBoundingClientRect();
          const footer = [...document.querySelectorAll('.practice-picker-foot button')].map((el) => el.getBoundingClientRect());
          return {
            inside: modal.left >= 0 && modal.right <= innerWidth && modal.top >= 0 && modal.bottom <= innerHeight,
            sideways: body.scrollWidth - body.clientWidth,
            boardSquare: Math.abs(board.width - board.height) <= 1 && board.width > 80,
            footerInside: footer.every((rect) => rect.left >= modal.left - 1 && rect.right <= modal.right + 1),
          };
        });
        assert.ok(boardFit.inside, `board dialog inside ${width}x${height} ${theme}`);
        assert.ok(boardFit.sideways <= 1, `board body sideways ${boardFit.sideways}px at ${width}px ${theme}`);
        assert.ok(boardFit.boardSquare, `mini board square at ${width}px ${theme}`);
        assert.ok(boardFit.footerInside, `footer buttons inside dialog at ${width}px ${theme}`);
        if (shots) await page.screenshot({ path: `${shots}/picker-board-${width}-${theme}.png` });
      } finally {
        await closePage(page);
      }
    }
  }
}

async function localizedFit() {
  for (const locale of ['de', 'es']) {
    const page = await openPage({ games: 3, width: 360, height: 640, locale });
    try {
      await openPicker(page);
      await page.waitForFunction(() => document.querySelectorAll('.practice-picker-row').length === 3);
      const listFit = await page.evaluate(() => {
        const modal = document.querySelector('.practice-picker-modal').getBoundingClientRect();
        const body = document.querySelector('.practice-picker-body');
        return {
          inside: modal.left >= 0 && modal.right <= innerWidth && modal.top >= 0 && modal.bottom <= innerHeight,
          sideways: body.scrollWidth - body.clientWidth,
          pageSideways: document.documentElement.scrollWidth - innerWidth,
        };
      });
      assert.ok(listFit.inside, `${locale} list inside 360px`);
      assert.ok(listFit.sideways <= 1 && listFit.pageSideways <= 1, `${locale} list sideways at 360px`);
      await page.locator('.practice-picker-row').first().click();
      await page.locator('.practice-picker-board cg-board').waitFor();
      const boardFit = await page.evaluate(() => {
        const modal = document.querySelector('.practice-picker-modal').getBoundingClientRect();
        const body = document.querySelector('.practice-picker-body');
        const footerInside = [...document.querySelectorAll('.practice-picker-foot button')]
          .every((el) => { const rect = el.getBoundingClientRect(); return rect.left >= modal.left - 1 && rect.right <= modal.right + 1; });
        return { sideways: body.scrollWidth - body.clientWidth, footerInside };
      });
      assert.ok(boardFit.sideways <= 1 && boardFit.footerInside, `${locale} board fits 360px`);
    } finally {
      await closePage(page);
    }
  }
}

try {
  browser = await launch();
  await functional();
  await emptyLibrary();
  await fit();
  await localizedFit();
  console.log('Practice recent-game picker smoke passed.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
