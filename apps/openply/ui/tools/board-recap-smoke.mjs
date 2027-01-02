// Run after npm run build, with Playwright Chromium or CHROMIUM_PATH set.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { PNG } from 'pngjs';
import { launch, saveFailure } from './smoke-browser.mjs';
import { preview } from 'vite';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
let browser;
try {
  browser = await launch();
  const page = await browser.newPage({
    viewport: { width: 1180, height: 780 },
    permissions: ['clipboard-read', 'clipboard-write'],
  });
  const base = server.resolvedUrls.local[0];
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('request', req => {
    if (!req.url().startsWith(base) || req.method() !== 'GET') errors.push(req.url());
  });
  const start = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1';
  const fen = () => page.locator('#beFen').inputValue();
  const ready = () => page.waitForFunction(() => document.querySelector('.be-dialog[open] .be-body')?.inert === false);
  await page.goto(base + '#/analysis');
  await page.locator('#anBoard cg-board').waitFor();
  const screenshot = await page.screenshot({ type: 'jpeg', quality: 92 });
  const chooser = page.waitForEvent('filechooser');
  await page.click('[data-an=image]');
  await (await chooser).setFiles('fixtures/board-start.png');
  await ready();
  assert.equal(await fen(), start);
  assert.doesNotMatch(await page.locator('#beStatus').innerText(), /templates/);

  await page.locator('#beBoard').evaluate((host, bytes) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([Uint8Array.from(bytes)], 'board.jpg', { type: 'image/jpeg' }));
    host.dispatchEvent(new DragEvent('drop', { dataTransfer, bubbles: true, cancelable: true }));
  }, Array.from(screenshot));
  await ready();
  assert.equal(await fen(), start);
  await page.click('[data-be=rotate]');
  assert.match(await fen(), /^RNBKQBNR/);
  await page.click('[data-be=rotate]');
  await page.click('label:has(#beTurnB)');
  await page.click('[data-castling=K]');
  await page.click('#beApply');
  await page.locator('.be-dialog[open]').waitFor({ state: 'hidden' });
  assert.equal(await page.locator('#anFen').inputValue(), start.replace('w -', 'b K'));
  assert.equal(await page.locator('#anExplorer').innerHTML(), '');

  // Ask Coach, with a stand-in that only records: a screenshot board is marked local-only, and
  // its conversation does not travel with a question about a later board.
  await page.evaluate(() => {
    const app = window.openply;
    window.asked = [];
    app.source.coachChat = async request => {
      window.asked.push(request);
      return { reply: { segments: [{ kind: 'text', text: 'Answer.' }], illegal_moves: [] }, model: 'mock' };
    };
    const { store } = app.review;
    store.set({ settings: { ...store.state.settings, coach_ai_provider: 'ollama' } });
  });
  const ask = async question => {
    const sent = await page.evaluate(() => window.asked.length);
    await page.fill('#anCoachChat .cc-input', question);
    await page.click('#anCoachChat [type=submit]');
    await page.waitForFunction(n => window.asked.length > n, sent);
    return page.evaluate(() => window.asked.at(-1));
  };
  await page.click('[data-an=flip]'); // Repaint, so the drawer sees the new setting.
  // Without a model the coach is open from the start, and stays open once there is one.
  if (await page.locator('#anCoachChat .cc-toggle').getAttribute('aria-expanded') !== 'true') await page.click('#anCoachChat .cc-toggle');
  assert.equal((await ask('Screenshot question')).localOnly, true);
  await page.click('[data-an=reset]');
  const later = await ask('Later question');
  assert.equal(later.localOnly, false);
  assert.deepEqual(later.history, []);

  // Handoffs to Practice. The stand-ins record what the desktop would be asked: a screenshot
  // board records its positions first, and does not hand over if that fails.
  await page.evaluate(() => {
    const { source } = window.openply;
    window.marked = [];
    window.markFails = false;
    window.explored = [];
    source.markLocalOnlyPositions = async fens => {
      if (window.markFails) throw new Error('archive unavailable');
      window.marked.push(fens);
    };
    source.gameIsLocalOnly = async id => id === 'shot';
    window.recorded = [];
    window.provenanceAsked = [];
    source.positionIsLocalOnly = async (at, id) => {
      window.provenanceAsked.push(id);
      return id === 'shot' || (!id && window.recorded.includes(at)) || (!!id && window.allGamesAreShots === true);
    };
    window.lookedUp = [];
    source.cloudEvalFen = async at => { window.lookedUp.push(at); return null; };
    const { store } = window.openply.review;
    store.set({ settings: { ...store.state.settings, cloud_evals: true } });
    const explorer = source.openingExplorer.bind(source);
    source.openingExplorer = (database, at, gameId) => {
      window.explored.push(gameId);
      return explorer(database, at);
    };
  });
  const marked = () => page.evaluate(() => window.marked);
  const practise = async () => {
    await page.click('[data-an=studyPractice]');
    await page.waitForURL(/#\/train\/practice/);
  };
  const board = game => `${base}#/analysis?fen=${encodeURIComponent(start)}&game=${game}&ply=0`;

  const again = page.waitForEvent('filechooser');
  await page.click('[data-an=image]');
  await (await again).setFiles('fixtures/board-start.png');
  await ready();
  await page.click('#beApply');
  await page.locator('.be-dialog[open]').waitFor({ state: 'hidden' });
  await page.evaluate(() => { window.markFails = true; });
  await page.click('[data-an=studyPractice]');
  await page.getByText('archive unavailable').waitFor();
  assert.match(page.url(), /#\/analysis/);
  await page.evaluate(() => { window.markFails = false; });
  await practise();
  assert.deepEqual(await marked(), [[start]]);

  // An ordinary board records nothing and names its source game to the explorer, but only once the
  // user has chosen to look positions up online.
  await page.goto(board('public'));
  const online = page.locator('#anExplorer [data-action=explorerOnline]');
  await online.waitFor();
  assert.deepEqual(await page.evaluate(() => window.explored), [], 'no position is sent unasked');
  await online.click();
  await page.waitForFunction(() => window.explored.includes('public'));
  await practise();
  assert.equal((await marked()).length, 1);

  // A board opened from a screenshot game inherits the restriction.
  await page.goto(board('shot'));
  await page.waitForFunction(() => document.querySelector('#anExplorer')?.innerHTML === '');
  await practise();
  assert.equal((await marked()).length, 2);

  // A recorded position opened with no source game: the moves played from it are not looked up
  // either, although the archive has never seen them.
  const bare = '4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1';
  await page.evaluate(at => { window.recorded.push(at); }, bare);
  await page.goto(`${base}#/analysis?fen=${encodeURIComponent(bare)}`);
  await page.waitForFunction(at => document.querySelector('#anFen')?.value === at, bare);
  await page.waitForFunction(() => document.querySelector('#anExplorer')?.innerHTML === '');
  const before = await page.evaluate(() => [window.lookedUp.length, window.explored.length]);
  // The position is set before the screen has switched from Practice.
  // The switch can replace the board, so measure one that stayed in place for two frames.
  const box = await (await page.waitForFunction(() => {
    const board = document.querySelector('#anBoard cg-board');
    const { x, y, width, height } = board?.getBoundingClientRect() ?? {};
    const last = window.lastBoard;
    window.lastBoard = { board, x, y, width };
    return width > 0 && last?.board === board && last.x === x && last.y === y && last.width === width
      && { x, y, width, height };
  })).jsonValue();
  const square = (file, rank) =>
    page.mouse.click(box.x + (file + 0.5) * box.width / 8, box.y + (8.5 - rank) * box.height / 8);
  await square(3, 2); // Rd2xd5
  await square(3, 5);
  await page.waitForFunction(at => document.querySelector('#anFen')?.value !== at, bare);
  await page.fill('#anCoachChat .cc-input', 'Bare position question');
  await page.click('#anCoachChat [type=submit]');
  await page.waitForFunction(() => window.asked.at(-1)?.question === 'Bare position question');
  assert.equal(await page.evaluate(() => window.asked.at(-1).localOnly), true);
  assert.deepEqual(await page.evaluate(() => [window.lookedUp.length, window.explored.length]), before);

  // A clock or calculation drill from a game names it, so the board it opens stays local.
  await page.evaluate(() => { window.allGamesAreShots = true; });
  for (const trainer of ['calculation', 'clock']) {
    await page.goto(`${base}#/train/${trainer}`);
    await page.locator('[data-action=open-analysis]:visible').click();
    await page.waitForURL(/#\/analysis\?.*game=/);
    const game = new URLSearchParams(page.url().split('?')[1]).get('game');
    await page.waitForFunction(id => window.provenanceAsked.at(-1) === id, game);
    await page.waitForFunction(() => document.querySelector('#anExplorer')?.innerHTML === '');
  }
  await page.evaluate(() => { window.allGamesAreShots = false; });

  await page.goto(base + '#/import');
  await page.locator('#impText').focus();
  await page.evaluate(async bytes => {
    const blob = new Blob([Uint8Array.from(bytes)], { type: 'image/png' });
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
  }, Array.from(await readFile('fixtures/board-empty.png')));
  await page.keyboard.press('Control+v');
  await ready();
  assert.equal(await fen(), '8/8/8/8/8/8/8/8 w - - 0 1');
  assert.equal(await page.locator('#beApply').isDisabled(), true);
  await page.keyboard.press('Escape');

  await page.goto(base + '#/insights');
  await page.locator('[data-ins-filter=period]').selectOption('30d');
  await page.click('#insShare');
  await page.locator('#insRecap img').waitFor();
  await page.click('#insRecap [data-share=copy]');
  await page.getByText('Image copied.', { exact: false }).waitFor();
  const exportPng = page.waitForEvent('download');
  await page.click('#insRecap [data-share=save]');
  const file = await exportPng;
  assert.equal(file.suggestedFilename(), 'openply-recap-30d.png');
  const png = PNG.sync.read(await readFile(await file.path()));
  assert.deepEqual([png.width, png.height], [2400, 1600]);
  await page.keyboard.press('Escape');

  // A damaged download must never be passed to ONNX. Exercise the fallback
  // with an intentionally ambiguous mark in the middle of d4.
  await page.route('**/*.onnx', route => route.fulfill({ body: 'corrupted weights' }));
  await page.reload();
  await page.goto(base + '#/analysis');
  await page.click('[data-an=editBoard]');
  const merida = page.waitForEvent('filechooser');
  await page.click('[data-be=image]');
  await (await merida).setFiles('fixtures/board-merida.png');
  await ready();
  assert.match(await page.locator('#beStatus').innerText(), /templates/);
  assert.equal(await fen(), 'r1bqk2r/pppp1ppp/2n2n2/4p3/2B1P3/3P1N2/PPP2PPP/RNBQK2R w - - 0 1');

  const tile = PNG.sync.read(await readFile('fixtures/board-empty.png'));
  for (let y = 101; y < 115; y++) {
    for (let x = 81; x < 87; x++) tile.data.set([0, 0, 0, 255], (y * tile.width + x) * 4);
  }
  const retry = page.waitForEvent('filechooser');
  await page.click('[data-be=image]');
  await (await retry).setFiles({ name: 'mark.png', mimeType: 'image/png', buffer: PNG.sync.write(tile) });
  await ready();
  assert.match(await page.locator('#beStatus').innerText(), /templates/);
  const old = await fen();
  const flag = page.locator('#beFlags button[data-index="35"]');
  await flag.click();
  assert.notEqual(await fen(), old);
  assert.equal(await flag.count(), 0);
  assert.deepEqual(errors, []);
  console.log('Board import, correction controls, local analysis and recap export passed.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
