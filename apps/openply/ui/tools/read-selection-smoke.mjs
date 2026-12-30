// Right-click on selected text: the menu, the bar while it is read, and where the platform's menu stays.
// Run from the UI directory after npm run build. CHROMIUM_PATH picks another installed Chromium;
// SHOTS=<dir> also saves screenshots. The system voice is a stand-in inside the page.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;

async function run(width, height) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(() => {
    window.said = [];
    const synth = new EventTarget();
    Object.assign(synth, {
      getVoices: () => [{ name: 'Test', lang: 'en-US', localService: true, default: true }],
      speak: u => { window.said.push(u.text); window.last = u; },
      cancel: () => { window.cancelled = (window.cancelled ?? 0) + 1; },
    });
    Object.defineProperty(window, 'speechSynthesis', { value: synth });
    window.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: async text => { window.copied = text; } } });
    // Whether the page left the platform's menu alone. After the page's own listeners.
    window.addEventListener('contextmenu', e => { window.native = !e.defaultPrevented; });
  });
  await page.goto(`${base}?games=3#/settings`);
  await page.waitForFunction(() => window.openply?.source);
  // Text of our own at a known place, so the check does not follow the wording of a screen.
  await page.evaluate(() => {
    const p = document.createElement('p');
    p.id = 'probe';
    p.style.cssText = 'position:fixed;left:20px;top:200px;z-index:80;margin:0;background:#fff;color:#000';
    p.innerHTML = 'After 1. e4 the reply Nf6 <span id="fr" lang="fr">bonjour</span> <span id="other" lang="tlh">nuqneH</span><input id="field" value="typed">';
    document.body.append(p);
  });
  const select = (sel, end) => page.evaluate(([s, n]) => {
    const node = document.querySelector(s).firstChild;
    getSelection().setBaseAndExtent(node, 0, node, n ?? node.length);
  }, [sel, end]);
  const menu = page.locator('.read-menu');
  const bar = page.locator('.read-bar');
  const at = { button: 'right', position: { x: 30, y: 8 } };

  await page.locator('#probe').click(at);
  assert.equal(await menu.count(), 0, 'no selection keeps the platform menu');
  assert.equal(await page.evaluate(() => window.native), true);

  await select('#probe');
  await page.locator('#probe').click(at);
  await menu.waitFor();
  assert.equal(await page.evaluate(() => window.native), false);
  const box = await menu.boundingBox();
  assert.ok(box.x >= 0 && box.x + box.width <= width && box.y + box.height <= height, 'the menu fits');
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Read aloud');
  assert.equal(await page.evaluate(() => getSelection().toString().trim()), 'After 1. e4 the reply Nf6', 'the text stays selected');
  if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `read-menu-${width}.png`) });
  await page.keyboard.press('Enter');
  await bar.waitFor();
  assert.deepEqual(await page.evaluate(() => window.said), ['After 1 e4 the reply knight f6.']);
  assert.equal(await bar.locator('[role=status]').textContent(), 'Reading aloud');
  const barBox = await bar.boundingBox();
  assert.ok(barBox.x >= 0 && barBox.x + barBox.width <= width && barBox.y + barBox.height <= height, 'the bar fits');
  if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `read-bar-${width}.png`) });
  await bar.locator('button').click();
  assert.equal(await bar.count(), 0, 'Stop ends it');

  // The bar leaves by itself at the end.
  await page.locator('#probe').click(at);
  await menu.locator('button').first().click();
  await bar.waitFor();
  await page.evaluate(() => window.last.onend());
  assert.equal(await bar.count(), 0);

  await page.locator('#probe').click(at);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  assert.equal(await page.evaluate(() => window.copied), 'After 1. e4 the reply Nf6');

  await page.locator('#probe').click(at);
  await menu.waitFor();
  await page.keyboard.press('Escape');
  assert.equal(await menu.count(), 0, 'Escape closes it');

  await page.locator('#probe').click({ ...at, modifiers: ['Shift'] });
  assert.equal(await menu.count(), 0, 'Shift keeps the platform menu');
  await page.locator('#field').click({ button: 'right' });
  assert.equal(await menu.count(), 0, 'text fields keep the platform menu');
  await select('#fr');
  await page.locator('#fr').click({ button: 'right' });
  await menu.waitFor();
  const said = await page.evaluate(() => window.said.length);
  await page.keyboard.press('Enter');
  await page.getByText('there is no voice for this language (Français)').waitFor();
  assert.equal(await page.evaluate(() => window.said.length), said, 'an English voice does not read French');
  await select('#other');
  await page.locator('#other').click({ button: 'right' });
  assert.equal(await menu.count(), 0, 'no voice could read Klingon');
  assert.equal(await page.evaluate(() => window.native), true);

  // A missing voice must still be reported above a modal, even with another dialog underneath.
  await page.evaluate(() => {
    for (let i = 0; i < 2; i++) {
      const dialog = document.createElement('dialog');
      dialog.innerHTML = '<p lang="es">hola</p>';
      document.body.append(dialog);
      dialog.showModal();
    }
  });
  const top = page.locator('dialog[open]').last();
  await top.locator('p').dblclick();
  await top.locator('p').click({ button: 'right', position: { x: 8, y: 8 } });
  await menu.waitFor();
  await page.keyboard.press('Enter');
  assert.equal(await top.locator('#toast.is-visible').count(), 1, 'the active modal contains the message');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');

  const language = page.locator('#voiceLanguage');
  await language.focus();
  await page.keyboard.press('ArrowDown');
  await page.waitForSelector('[data-panel="kokoro"]', { state: 'detached' });
  assert.ok(await language.evaluate(el => el === document.activeElement), 'the language picker keeps keyboard focus');
  await page.keyboard.press('ArrowDown');
  assert.equal(await language.inputValue(), 'de');

  assert.deepEqual(errors, []);
  await page.close();
}

try {
  browser = await launch();
  await Promise.all([[1280, 860], [360, 640]].map(size => run(...size)));
  console.log('Read selection: menu, bar, keyboard and platform menu checks passed.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
