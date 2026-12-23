// Drives Firefox through geckodriver: the extension is loaded as a temporary add-on, and its toolbar
// button is clicked in the browser's own window, so `activeTab` is granted by a real click.
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';

const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf';
const WIDGET = 'openply-link_experiencesxp_github_io-browser-action';

export async function launch({ env, extension, proxyPort }) {
  const port = 20_000 + (process.pid % 20_000);
  const driver = spawn(process.env.GECKODRIVER ?? 'geckodriver', ['--port', String(port), '--allow-system-access'], { env, stdio: ['ignore', 'ignore', process.env.DEBUG ? 'inherit' : 'ignore'] });
  let base = `http://127.0.0.1:${port}`;
  const call = async (method, path, body) => {
    const response = await fetch(base + path, { method, headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`${path}: ${value.message}`);
    return value;
  };
  for (let i = 0; i < 50 && !(await call('GET', '/status').catch(() => null)); i++) await new Promise((r) => setTimeout(r, 100));
  const session = await call('POST', '/session', {
    capabilities: {
      alwaysMatch: {
        acceptInsecureCerts: true,
        proxy: { proxyType: 'manual', sslProxy: `127.0.0.1:${proxyPort}`, httpProxy: `127.0.0.1:${proxyPort}` },
        'moz:firefoxOptions': { binary: process.env.FIREFOX, args: ['-headless'], prefs: { 'intl.locale.requested': 'en-US' } },
      },
    },
  });
  base += `/session/${session.sessionId}`;
  await call('POST', '/moz/addon/install', { path: extension, temporary: true });
  const chrome = (script, ...args) => call('POST', '/execute/async', { script: `const done = arguments[arguments.length - 1]; (async (...args) => { ${script} })(...arguments).then(done, (e) => done({ failed: String(e) }));`, args });
  // The popup runs in its own process; a frame script is how the browser window can look into it.
  const inPopup = (code) => chrome(`
    const view = document.querySelector('browser.webextension-popup-browser[src*="popup.html"], .webextension-popup-browser');
    if (!view?.messageManager) return null;
    const name = 'openply-e2e-' + Math.random();
    return await new Promise((resolve) => {
      // A popup that is just closing never answers; the caller looks again.
      setTimeout(() => resolve(null), 2000);
      view.messageManager.addMessageListener(name, function listener(message) {
        view.messageManager.removeMessageListener(name, listener);
        resolve(message.data);
      });
      const code = '{ const document = content.document; sendAsyncMessage(' + JSON.stringify(name) + ', (() => {' + args[0] + '})()); }';
      view.messageManager.loadFrameScript('data:,' + encodeURIComponent(code), false);
    });`, code);
  await call('POST', '/moz/context', { context: 'chrome' });
  await chrome(`CustomizableUI.addWidgetToArea(${JSON.stringify(WIDGET)}, 'nav-bar');`);
  return {
    version: session.capabilities.browserVersion,
    async open(url) {
      await chrome(`for (const panel of document.querySelectorAll('panel')) panel.hidePopup?.();`);
      await call('POST', '/moz/context', { context: 'content' });
      await call('POST', '/url', { url });
      await call('POST', '/moz/context', { context: 'chrome' });
      const button = await call('POST', '/element', { using: 'css selector', value: `#${WIDGET} .unified-extensions-item-action-button` });
      await call('POST', `/element/${button[ELEMENT]}/click`, {});
    },
    async popup(done) {
      let seen = null;
      for (let i = 0; i < 100; i++) {
        seen = await inPopup(`
          const text = (id) => document.getElementById(id)?.textContent ?? '';
          return { title: text('title'), text: text('text'), action: document.getElementById('action')?.hidden ? '' : text('action'), host: text('host') };`);
        if (seen && done(seen)) break;
        await new Promise((r) => setTimeout(r, 100));
      }
      return seen ?? {};
    },
    press: () => inPopup(`document.getElementById('action').click();`),
    shot: async (path) => writeFileSync(path, Buffer.from(await call('GET', '/screenshot'), 'base64')),
    async close() {
      await call('DELETE', '').catch(() => {});
      driver.kill();
    },
  };
}
