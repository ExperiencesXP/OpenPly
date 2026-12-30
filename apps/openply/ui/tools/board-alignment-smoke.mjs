// Every Chessground board keeps its pieces, squares and highlights on the painted checkerboard.
// Run from the UI directory with `node tools/board-alignment-smoke.mjs` (it starts Vite's dev server).
//
// For each board it checks, in local layout pixels, that every piece and square is translated by a
// whole number of squares of the board's own size (the size the checkerboard, the coordinates and
// the SVG overlay are drawn at), that the file letters are evenly spaced, and that the board is centred
// in its frame. The board editor's markers must cover their squares, also in windows whose size leaves
// the frame larger than the board. Each board is checked
// as it normally opens and after opening while an ancestor was scaled by 1% (as during an entrance
// animation or while a window settles its size or display scale), the case that used to leave
// pieces a few pixels off towards the far corner.
import assert from 'node:assert/strict';
import { launch, saveFailure } from './smoke-browser.mjs';
import { createServer } from 'vite';

const TOLERANCE = 0.05; // CSS px

const frames = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

const settle = async (page) => {
  // Chessground marks a sliding piece in the next frame, so let that frame pass before looking for one.
  await frames(page);
  await page.waitForFunction(() => document.getAnimations({ subtree: true }).every((a) => {
    const iterations = a.effect?.getTiming?.().iterations;
    return iterations === Infinity || a.playState !== 'running';
  }) && document.querySelectorAll('cg-board piece.anim').length === 0);
  await page.evaluate(async () => { await document.fonts?.ready; });
  await frames(page);
};

const waitForBoard = async (page, route, open) => {
  const [section, sub] = route.split('/');
  await page.locator(`#view-${section}:not([hidden])`).waitFor();
  if (section === 'train' && sub) {
    await page.locator(`#train-tab-${sub}[aria-selected="true"]`).waitFor();
  }
  if (open) {
    await page.locator(open).first().click();
    if (open === '[data-an="editBoard"]') {
      await page.locator('.be-dialog[open] #beBoard cg-board piece').first().waitFor();
    } else {
      await page.locator(`#view-${section}:not([hidden]) .cg-wrap cg-board piece`).first().waitFor();
    }
  } else {
    await page.locator(`#view-${section}:not([hidden]) .cg-wrap cg-board piece`).first().waitFor();
  }
  if (route === 'train/puzzles') await page.locator('.puzzles-app .puzzle-entry input:enabled').waitFor();
  if (route === 'train/puzzles' || route === 'train/woodpecker') {
    // Both open with the opponent's move: wait until it is played before waiting for the piece to stop.
    await page.locator('#view-train .op-board-marks rect.op-last-move').first().waitFor({ state: 'attached' });
  }
  await page.waitForFunction(() => [...document.querySelectorAll('.cg-wrap')]
    .some((wrap) => wrap.offsetParent && wrap.querySelector('cg-board piece') && parseFloat(wrap.querySelector('cg-container')?.style.width) > 0));
  await settle(page);
};

const server = await createServer({ server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' });
await server.listen();
const base = `${server.resolvedUrls.local[0]}?games=3`;
let browser;
const failures = [];
try {
  browser = await launch();

  const stubWoodpecker = () => {
    const puzzle = { id: 'wp1', fen: 'r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4', moves: ['f3g5', 'd7d5', 'e4d5', 'c6a5'], convention: 'opponent-first', rating: 1500, rating_deviation: 80, popularity: 90, plays: 100, themes: ['fork'], game_url: null, opening_tags: [], source: 'lichess', origin: null, accepted_moves: [], daily_date: null };
    const set = { id: 7, options: { source: 'lichess', size: 20, min_rating: null, max_rating: null, themes: [] }, cycles: [{ cycle: 1, completed: 3, solved: 2, elapsed_ms: 60000, last_played: null }], puzzle, step: 0, pending_ms: 0 };
    const src = window.openply.source;
    src.woodpeckerSets = async () => [set];
    src.createWoodpecker = async () => set;
    src.saveWoodpecker = async () => set;
  };

  /** Mount a board the preview cannot reach on its own (Today / Practice use this one). */
  const mountPracticeBoard = async () => {
    const { PracticeBoard } = await import('/src/ui/train/practice/board.ts');
    const slot = document.querySelector('.train-body');
    slot.innerHTML = '<section class="practice-play"><div class="practice-board-layout"><div class="practice-board"></div><aside class="practice-coach"><p>Find the best move</p></aside></div></section>';
    const board = new PracticeBoard(slot.querySelector('.practice-board'), () => {});
    board.update({ fen: 'r1b1k2r/ppp2ppp/2nq1n2/3p4/3P4/2N1PN2/PP3PPP/R2QKB1R b KQkq - 0 1', orientation: 'b', interactive: true, dests: new Map(), lastMove: 'b1c3', hintArrow: null });
  };

  const boards = [
    { name: 'Review', route: 'review/game-1' },
    { name: 'Analysis', route: 'analysis' },
    { name: 'Puzzles', route: 'train/puzzles' },
    { name: 'Calculation', route: 'train/calculation' },
    { name: 'Clock', route: 'train/clock' },
    { name: 'Woodpecker', route: 'train/woodpecker', before: stubWoodpecker, open: '[data-action="resume"]' },
    { name: 'Board editor', route: 'analysis', open: '[data-an="editBoard"]' },
  ];

  const measure = () => [...document.querySelectorAll('.cg-wrap')]
    .filter((wrap) => wrap.offsetParent && wrap.querySelector('cg-board'))
    .map((wrap) => {
      const container = wrap.querySelector('cg-container');
      const board = wrap.querySelector('cg-board');
      const size = parseFloat(container.style.width) || board.clientWidth;
      const sq = size / 8;
      let worst = 0;
      let at = '';
      for (const el of board.querySelectorAll('piece:not(.ghost), square')) {
        const m = /translate\(([-\d.e]+)px,\s*([-\d.e]+)px\)/.exec(el.style.transform);
        if (!m) continue;
        for (const v of [Number(m[1]), Number(m[2])]) {
          const err = Math.abs(v / sq - Math.round(v / sq)) * sq;
          if (err > worst) { worst = err; at = `${el.tagName.toLowerCase()}.${el.className}`; }
        }
      }
      const w = wrap.getBoundingClientRect();
      const c = container.getBoundingClientRect();
      const centre = Math.max(Math.abs((c.left - w.left) - (w.right - c.right)), Math.abs((c.top - w.top) - (w.bottom - c.bottom))) / 2;
      const marks = wrap.querySelector('.op-board-marks')?.getBoundingClientRect();
      const overlay = marks ? Math.max(Math.abs(marks.left - c.left), Math.abs(marks.width - c.width)) : 0;
      const files = [...container.querySelectorAll('coords.files coord')].map((el) => el.getBoundingClientRect().left).sort((a, b) => a - b);
      const coords = Math.max(0, ...files.map((left, i) => Math.abs(left - c.left - i * (c.width / 8))));
      // One marker per square, placed as the editor places them after a screenshot import.
      let markers = 0;
      const flags = wrap.closest('.be-dialog')?.querySelector('#beFlags');
      if (flags) {
        const spans = Array.from({ length: 64 }, (_, i) => {
          const span = document.createElement('span');
          span.style.gridArea = `${1 + Math.floor(i / 8)} / ${1 + i % 8}`;
          span.append(document.createElement('button'));
          return span;
        });
        flags.append(...spans);
        spans.forEach((span, i) => {
          const f = span.getBoundingClientRect();
          const cell = c.width / 8;
          const x = c.left + (i % 8) * cell;
          const y = c.top + Math.floor(i / 8) * cell;
          markers = Math.max(markers, Math.abs(f.left - x), Math.abs(f.top - y), Math.abs(f.right - x - cell), Math.abs(f.bottom - y - cell));
        });
        for (const span of spans) span.remove();
      }
      return { worst, at, centre, overlay, coords, markers, pieces: board.querySelectorAll('piece').length };
    });

  for (const scale of [1, 1.25, 1.5]) {
    for (const scaled of [false, true]) {
      const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: scale });
      const page = await context.newPage();
      page.setDefaultTimeout(30_000);
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      const setScaled = (on) => page.evaluate((on) => {
        let style = document.getElementById('smoke-scale');
        if (on && !style) {
          style = document.createElement('style');
          style.id = 'smoke-scale';
          style.textContent = '.view { transform: scale(1.01); transform-origin: 0 0; }';
          document.head.append(style);
        } else if (!on) style?.remove();
      }, on);
      const check = async (name) => {
        if (scaled) {
          await setScaled(false);
          await page.waitForFunction(() => [...document.querySelectorAll('.view')]
            .filter((el) => !el.hidden)
            .every((el) => getComputedStyle(el).transform === 'none'));
          await settle(page);
        }
        const results = await page.evaluate(measure);
        assert.ok(results.length > 0, `${name}: no board on screen`);
        for (const r of results) {
          const label = `${name} @${scale}x${scaled ? ' (opened while scaled)' : ''}`;
          if (r.worst > TOLERANCE) failures.push(`${label}: ${r.at} is ${r.worst.toFixed(2)}px off the grid`);
          if (r.centre > 0.6) failures.push(`${label}: board is ${r.centre.toFixed(2)}px off centre in its frame`);
          if (r.coords > 0.1) failures.push(`${label}: file letters are ${r.coords.toFixed(2)}px off their files`);
          if (r.markers > 0.1) failures.push(`${label}: editor markers are ${r.markers.toFixed(2)}px off their squares`);
          if (r.overlay > 0.05) failures.push(`${label}: overlay is ${r.overlay.toFixed(2)}px off the board`);
        }
        assert.deepEqual(failures, [], `\n${failures.join('\n')}`);
        console.log(`${name.padEnd(13)} @${scale}x ${scaled ? 'scaled ' : 'normal '} ${results.map((r) => `grid ${r.worst.toFixed(3)}px, centre ${r.centre.toFixed(2)}px, ${r.pieces} pieces`).join(' | ')}`);
      };

      await page.goto(`${base}#/library`);
      await page.waitForFunction(() => window.openply);
      for (const board of boards) {
        if (board.before) await page.evaluate(board.before);
        if (scaled) await setScaled(true);
        await page.goto(`${base}#/${board.route}`);
        await waitForBoard(page, board.route, board.open);
        await check(board.name);
        if (board.name === 'Board editor') {
          for (const [width, height] of [[1003, 701], [412, 915]]) {
            await page.setViewportSize({ width, height });
            await page.waitForFunction(([w, h]) => window.innerWidth === w && window.innerHeight === h, [width, height]);
            await settle(page);
            await check(`Board editor ${width}x${height}`);
          }
          await page.setViewportSize({ width: 1280, height: 800 });
          await page.keyboard.press('Escape');
          await page.locator('.be-dialog[open]').waitFor({ state: 'detached' });
        }
      }
      // Today and Practice share one board; the preview has no session to open, so mount it directly.
      if (scaled) await setScaled(true);
      await page.goto(`${base}#/train/today`);
      await page.locator('#train-tab-today[aria-selected="true"]').waitFor();
      await page.locator('.train-body .training-today:not([aria-busy="true"])').waitFor();
      await page.evaluate(mountPracticeBoard);
      await page.locator('.practice-board cg-board piece').first().waitFor();
      await settle(page);
      await check('Today/Practice');
      assert.deepEqual(errors, [], `page errors: ${errors.join('; ')}`);
      await context.close();
    }
  }
  console.log('Board alignment smoke passed');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
