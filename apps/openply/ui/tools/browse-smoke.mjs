// Desktop-style Browse buttons in the browser preview: hidden without a desktop picker, and when a
// picker is present a click or keyboard press fills the field without saving or running anything.
import assert from 'node:assert/strict';
import { preview } from 'vite';
import { launch, saveFailure } from './smoke-browser.mjs';

const server = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const base = server.resolvedUrls.local[0];
let browser;
try {
  browser = await launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 860 }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(30_000);
  await page.goto(`${base}?games=3&engine=missing#/settings?section=engine`);
  await page.waitForFunction(() => window.openply?.source && document.documentElement.dataset.ready === 'true');

  assert.equal(await page.locator('#set-engine [data-action="pickEngine"]').count(), 0);
  assert.equal(await page.locator('#set-engine [data-action="pickCompareEngine"]').count(), 0);
  assert.equal(await page.locator('#set-updates [data-action="pickUpdateBuildDir"]').count(), 0);
  assert.equal(await page.locator('#impWatch [data-browse-folder]').count(), 0);

  await page.evaluate(() => {
    const source = window.openply.source;
    window.settingsWrites = 0;
    const real = source.setSettings.bind(source);
    source.setSettings = async (...args) => { window.settingsWrites += 1; return real(...args); };
    source.pickEngineFile = async () => '/picked/stockfish';
    source.pickCompareEngineFile = async () => '/picked/lc0';
    source.pickUpdateBuildFolder = async () => '/picked/build';
    window.openply.settings.keys.clear();
    window.openply.settings.render();
  });

  const engine = page.locator('#set-engine [data-form="enginePath"] input');
  await engine.fill('/typed/engine');
  const pickEngine = page.locator('#set-engine [data-action="pickEngine"]');
  await pickEngine.focus();
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => document.querySelector('#set-engine [data-form="enginePath"] input')?.value === '/picked/stockfish');
  assert.equal(await page.evaluate(() => document.activeElement === document.querySelector('#set-engine [data-form="enginePath"] input')), true);
  assert.equal(await page.evaluate(() => window.settingsWrites), 0);

  await page.evaluate(() => { window.openply.source.pickEngineFile = async () => null; });
  await page.locator('#set-engine [data-action="pickEngine"]').click();
  assert.equal(await page.locator('#set-engine [data-form="enginePath"] input').inputValue(), '/picked/stockfish');
  await page.evaluate(() => { window.openply.source.pickEngineFile = async () => { throw new Error('no dialog'); }; });
  await page.locator('#set-engine [data-action="pickEngine"]').click();
  await page.locator('#set-engine [role="alert"]', { hasText: 'Could not open the file picker' }).waitFor();
  assert.equal(await page.locator('#set-engine [data-form="enginePath"] input').inputValue(), '/picked/stockfish');
  assert.equal(await page.evaluate(() => window.settingsWrites), 0);

  const compare = page.locator('#set-engine [data-form="compareEnginePath"] input');
  await compare.fill('/typed/lc0');
  await page.locator('#set-engine [data-action="pickCompareEngine"]').click();
  await page.waitForFunction(() => document.querySelector('#set-engine [data-form="compareEnginePath"] input')?.value === '/picked/lc0');
  assert.equal(await page.evaluate(() => document.activeElement === document.querySelector('#set-engine [data-form="compareEnginePath"] input')), true);
  assert.equal(await page.evaluate(() => window.settingsWrites), 0);

  await page.evaluate(() => { document.querySelector('#set-updates .upd-adv').open = true; });
  const build = page.locator('#set-updates [data-form="updateBuildDir"] input');
  await build.fill('/typed/build');
  await page.locator('#set-updates [data-action="pickUpdateBuildDir"]').click();
  await page.waitForFunction(() => document.querySelector('#set-updates [data-form="updateBuildDir"] input')?.value === '/picked/build');
  assert.equal(await page.evaluate(() => document.activeElement === document.querySelector('#set-updates [data-form="updateBuildDir"] input')), true);
  assert.equal(await page.evaluate(() => window.settingsWrites), 0);

  await page.evaluate(() => { window.openply.source.pickUpdateBuildFolder = async () => { throw new Error('no dialog'); }; });
  await page.locator('#set-updates [data-action="pickUpdateBuildDir"]').click();
  await page.locator('#set-updates [role="alert"]', { hasText: 'Could not open the folder picker' }).waitFor();
  assert.equal(await page.locator('#set-updates [data-form="updateBuildDir"] input').inputValue(), '/picked/build');
  assert.equal(await page.evaluate(() => window.settingsWrites), 0);

  // Looking for git makes a Mac offer to install developer tools: only building from a branch may.
  const fresh = await browser.newPage({ viewport: { width: 1280, height: 860 }, reducedMotion: 'reduce' });
  fresh.setDefaultTimeout(30_000);
  await fresh.goto(`${base}?games=3#/library`);
  await fresh.waitForFunction(() => window.openply?.source && document.documentElement.dataset.ready === 'true');
  await fresh.evaluate(() => {
    const source = window.openply.source;
    window.toolChecks = 0;
    window.updaterStatusDone = 0;
    const realStatus = source.updaterStatus?.bind(source);
    if (realStatus) {
      source.updaterStatus = async () => {
        try { return await realStatus(); }
        finally { window.updaterStatusDone += 1; }
      };
    }
    const real = source.updaterCheckPrerequisites.bind(source);
    source.updaterCheckPrerequisites = async () => { window.toolChecks += 1; return real(); };
    location.hash = '#/settings?section=updates';
  });
  const branchMode = fresh.locator('#set-updates [data-action="setUpdateMode"][data-value="branch"]').first();
  await branchMode.waitFor({ state: 'attached' });
  await fresh.waitForFunction(() => window.updaterStatusDone >= 1);
  await fresh.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  assert.equal(await fresh.evaluate(() => window.toolChecks), 0, 'opening Settings looks for no build tools');
  await branchMode.evaluate(button => button.click());
  await fresh.waitForFunction(() => window.toolChecks === 1);
  console.log('Browse buttons passed.');
} catch (error) {
  await saveFailure(browser, error);
  throw error;
} finally {
  await browser?.close();
  await server.close();
}
