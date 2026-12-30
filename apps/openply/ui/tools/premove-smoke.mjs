// Calculation drills: the pieces stay locked until Premove is switched on. Then a line played on the
// board, for both sides, is written down, can be taken back and typed further, and is scored as usual.
// Run from the UI directory after npm run build.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
const shots = process.env.SHOTS;
let browser;

async function run(locale, viewport) {
  const context = await browser.newContext({ viewport, reducedMotion: 'reduce', locale });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto(`${base}?games=3#/train/calculation`);
  const input = page.locator('#calcVariationInput');
  const premove = page.locator('[data-action="premove"]');
  const written = (text) => page.waitForFunction((want) => document.querySelector('#calcVariationInput').value === want, text);
  await page.locator('.calc-board cg-board').waitFor();

  async function move(from, to) {
    await page.locator('.calc-board').evaluate((el) => el.scrollIntoView({ block: 'center' }));
    const box = await page.locator('.calc-board cg-board').boundingBox();
    const at = (square) => [
      box.x + (104 - square.charCodeAt(0) + 0.5) * box.width / 8,
      box.y + (Number(square[1]) - 0.5) * box.height / 8,
    ];
    await page.mouse.click(...at(from));
    await page.mouse.click(...at(to));
  }

  // The first preview drill has Black to move in a normal opening position, seen from Black's side.
  assert.equal(await premove.getAttribute('aria-pressed'), 'false', 'off by default');
  await move('g8', 'f6');
  assert.equal(await input.inputValue(), '', 'locked pieces do not move');
  await premove.click();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true');
  await move('g8', 'f6');
  await page.waitForFunction(() => /^\d+\.\.\. Nf6$/.test(document.querySelector('#calcVariationInput').value));
  const line = await input.inputValue();
  const next = `${Number.parseInt(line, 10) + 1}.`;
  await move('d2', 'd3');
  await written(`${line} ${next} d3`);
  if (shots) await page.screenshot({ path: join(shots, `premove-${locale}-${viewport.width}.png`) });
  await page.locator('[data-action="take-back"]').click();
  await written(line);
  await move('b1', 'c3');
  await written(`${line} ${next} Nc3`);
  // What is typed moves the pieces too, and a move that cannot be played goes once the board continues the line.
  await input.fill(`${line} ${next} d3 Qa1xx`);
  await move('g7', 'g6');
  await written(`${line} ${next} d3 g6`);

  await page.locator('[data-action="submit"]').click();
  await page.locator('.calc-replay-bar').waitFor();
  assert.equal(await premove.count(), 0, 'no premoves on a scored line');
  await page.locator('[data-action="retry"]').click();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true');
  await page.reload();
  await premove.waitFor();
  assert.equal(await premove.getAttribute('aria-pressed'), 'true', 'the choice is remembered');
  await premove.click();
  assert.equal(await page.locator('.calc-board').getAttribute('data-locked'), 'true');
  assert.deepEqual(errors, []);
  await context.close();
}

try {
  browser = await launch();
  if (shots) await mkdir(shots, { recursive: true });
  await Promise.all([run('en', { width: 1280, height: 800 }), run('de', { width: 390, height: 844 })]);
  console.log('Premoves in calculation drills write the line, take back, score and stay optional.');
} catch (error) {
  await saveFailure(browser, error).catch(console.error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
