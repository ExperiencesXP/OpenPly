// Drive the packaged webview with its native automation transport. No server, mocks or IPC calls.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const [, , exe, scenario] = process.argv;
const data = process.env.OPENPLY_DATA_DIR;
assert(process.env.RUNNER_ENVIRONMENT === 'github-hosted' && data && process.env.OPENPLY_NO_KEYCHAIN === '1');

async function until(label, probe, timeout = 30_000) {
  const end = Date.now() + timeout;
  do {
    const value = await probe();
    if (value) return value;
    await sleep(250);
  } while (Date.now() < end);
  throw new Error(`Timed out waiting for ${label}`);
}

async function windows() {
  const require = createRequire(new URL('../../apps/openply/ui/package.json', import.meta.url));
  const { chromium } = require('playwright');
  const app = spawn(exe, [], { stdio: 'inherit' });
  app.unref();
  const url = 'http://127.0.0.1:9222';
  await until('WebView2', async () => {
    if (app.exitCode !== null) throw new Error(`OpenPly exited with ${app.exitCode}`);
    return fetch(url + '/json/version').then(r => r.ok, () => false);
  }, 45_000);
  const browser = await chromium.connectOverCDP(url);
  const page = await until('app window', () => browser.contexts()[0]?.pages()[0]);
  // CDP can attach to about:blank before WebView2 loads the embedded application.
  await page.locator('#shell[data-ready="true"]').waitFor();
  return {
    evaluate: (fn, arg) => page.evaluate(fn, arg),
    async close() {
      await browser.close().catch(() => {});
      execFileSync('pwsh', ['-NoProfile', '-Command', `(Get-Process -Id ${app.pid}).CloseMainWindow()`], { timeout: 30_000 });
      await until('app exit', () => app.exitCode !== null);
      assert.equal(app.exitCode, 0);
      // WebView2 and engine children tear down asynchronously after openply-app.exe exits.
      // Wait for them to release handles on OPENPLY_DATA_DIR\webview and port 9222 before restart or uninstall.
      const lingering = () => execFileSync('pwsh', ['-NoProfile', '-Command',
        '$dir = $env:OPENPLY_DATA_DIR; ' +
        'Get-CimInstance Win32_Process | Where-Object { ' +
        '($_.Name -eq "msedgewebview2.exe" -and $_.CommandLine -and $_.CommandLine.IndexOf($dir, [StringComparison]::OrdinalIgnoreCase) -ge 0) -or ' +
        '($_.Name -eq "stockfish.exe") } | ' +
        'ForEach-Object { "$($_.ProcessId) $($_.Name)" }',
      ], { encoding: 'utf8', timeout: 15_000 }).trim();
      const deadline = Date.now() + 15_000;
      let leftover = '';
      while (Date.now() < deadline) {
        try {
          leftover = lingering();
        } catch (error) {
          console.warn(`${scenario}: could not check child teardown: ${error.message}`);
          break;
        }
        if (!leftover) break;
        await sleep(250);
      }
      if (leftover) console.warn(`${scenario}: lingering processes after app exit:\n${leftover}`);
    },
  };
}

async function linux() {
  const driver = spawn('WebKitWebDriver', ['--port=4444'], {
    stdio: 'inherit',
    env: { ...process.env, TAURI_WEBVIEW_AUTOMATION: 'true', XDG_DATA_HOME: join(data, 'xdg') },
  });
  driver.unref();
  const url = 'http://127.0.0.1:4444';
  async function request(path, body) {
    const response = await fetch(url + path, {
      method: body ? 'POST' : 'DELETE',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(JSON.stringify(value));
    return value;
  }
  await until('WebKitWebDriver', () => fetch(url + '/status').then(r => r.ok, () => false));
  const { sessionId } = await request('/session', {
    capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: exe, args: [] } } },
  });
  const session = '/session/' + sessionId;
  return {
    evaluate: (fn, arg = null) => request(session + '/execute/sync', {
      script: `return (${fn})(arguments[0])`, args: [arg],
    }),
    async close() {
      try {
        await request(session);
      } finally {
        driver.kill();
      }
    },
  };
}

const pgn = `[Event "Desktop smoke"]
[Site "Local"]
[Date "2026.12.20"]
[Round "1"]
[TimeControl "300+0"]
[White "Quinn"]
[Black "Robin"]
[Result "0-1"]

1. f3 e5 2. g4 Qh4# 0-1`;

async function test({ evaluate }) {
  // Resolve the element again on every attempt since the virtual list replaces its rows.
  function control(selector, action = 'see', value = null, timeout) {
    console.log(scenario, action, selector);
    return until(selector, () => evaluate(([css, op, input]) => {
      const element = document.querySelector(css);
      if (!element?.getClientRects().length || element.disabled) return false;
      if (op === 'click') element.click();
      if (op === 'text') return element.textContent.trim();
      if (op === 'fill') {
        element.value = input;
        element.dispatchEvent(new Event(element.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
      }
      return true;
    }, [selector, action, value]), timeout);
  }
  const click = selector => control(selector, 'click');
  const nav = route => click(`[data-nav-route="${route}"]`);
  await control('#shell[data-ready="true"]');
  if (scenario === 'upgrade' || scenario === 'final') {
    if (scenario === 'upgrade') {
      const backup = await control('#unText b', 'text');
      assert.match(backup, /openply-before-upgrade-.*\.sqlite$/);
      assert(existsSync(backup), 'The notice must point to an existing backup');
      await click('[data-notice="ok"]');
      await until('upgrade notice to close', () => evaluate(() => !document.querySelector('#unTitle')));
    }
    await control('.lib-row a.lr-main');
    assert.equal(await evaluate(() => !!document.querySelector('#unTitle')), false);
    return;
  }

  if (scenario === 'fresh') {
    await click('.state-card [data-action="goImport"]');
    await control('#impText', 'fill', pgn);
    await click('#impGo');
    await click('#impResult [data-act="library"]');
    await control('.lib-row [aria-label*="Quinn"]');
    await click('.lib-row [data-action="analyseRow"]');
  } else {
    assert.equal(scenario, 'restart');
    await control('html[lang="de"] #shell');
    assert.equal(await control('[data-nav-route="library"] span', 'text'), 'Bibliothek');
  }
  await control('.lib-row .st-done', 'see', null, 180_000);
  await click('.lib-row a.lr-main');
  await control('#appRoot[data-state="ready"][data-screen="summary"] #summary');
  // Insights only counts games with an unambiguous owner. A pasted PGN has none.
  const white = '#summary [data-action="markSelf"][data-color="w"]';
  if (scenario === 'fresh') await click(white);
  await control(white + '[aria-pressed="true"]');
  if (scenario === 'restart') {
    await click('#appRoot .controls [data-action="startReview"]');
    await control('#appRoot[data-screen="review"] .ml-cell[data-ply="3"]');
  }
  await nav('insights');
  await control('#insBody .ins-sec');
  await nav('settings');
  await click('[data-jump="appearance"]');
  if (scenario === 'fresh') {
    await control('select[data-language]', 'fill', 'de');
    await control('html[lang="de"] #shell');
    // Exercise another route before exit to allow the webview to persist local storage.
    await nav('library');
    // The deeper pass may still be running; the restart below needs a finished game.
    await control('.lib-row .st-done', 'see', null, 180_000);
  } else {
    await control('select[data-language]');
    assert.equal(await evaluate(() => document.querySelector('[data-language]').value), 'de');
  }
}

const view = await (process.platform === 'win32' ? windows() : linux());
try {
  await test(view);
} catch (error) {
  console.error(await view.evaluate(() => document.body.innerText.slice(0, 2500)).catch(String));
  throw error;
} finally {
  await view.close();
}
