// Drives Chromium. The toolbar button is pressed with the DevTools command `Extensions.triggerAction`,
// which grants `activeTab` exactly as a click does.
import { createRequire } from 'node:module';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

const require = createRequire(new URL('../../apps/openply/ui/package.json', import.meta.url));
const { chromium } = require('playwright');

export async function launch({ root, env, extension, proxyPort }) {
  // Chromium looks for per-user native hosts inside its user data directory.
  const context = await chromium.launchPersistentContext(join(root, 'config/chromium'), {
    executablePath: process.env.OPENPLY_CHROMIUM || chromium.executablePath(),
    env,
    locale: 'en-US',
    ignoreDefaultArgs: ['--disable-extensions'],
    args: ['--headless=new', '--lang=en-US', '--enable-unsafe-extension-debugging', '--ignore-certificate-errors', `--proxy-server=127.0.0.1:${proxyPort}`],
  });
  const browser = context.browser();
  const devtools = await browser.newBrowserCDPSession();
  const { id } = await devtools.send('Extensions.loadUnpacked', { path: extension });
  const tab = context.pages()[0];
  // Playwright does not list the popup as a page, so it is spoken to as a DevTools target.
  let popup = null;
  let next = 1;
  const waiting = new Map();
  devtools.on('Target.receivedMessageFromTarget', ({ message }) => {
    const answer = JSON.parse(message);
    waiting.get(answer.id)?.(answer.result);
    waiting.delete(answer.id);
  });
  const inPopup = (method, params) =>
    new Promise((resolve, reject) => {
      const call = next++;
      waiting.set(call, resolve);
      devtools.send('Target.sendMessageToTarget', { sessionId: popup.sessionId, message: JSON.stringify({ id: call, method, params }) }).catch(reject);
    });
  const evaluate = async (expression) => (await inPopup('Runtime.evaluate', { expression, returnByValue: true, userGesture: true }))?.result?.value;
  const targets = async (type) => (await devtools.send('Target.getTargets', { filter: [{ type }] })).targetInfos;
  return {
    version: browser.version(),
    async open(url) {
      if (popup) await devtools.send('Target.closeTarget', { targetId: popup.targetId }).catch(() => {});
      await tab.goto(url);
      const target = (await targets('tab')).find((info) => info.url === tab.url());
      await devtools.send('Extensions.triggerAction', { id, targetId: target.targetId });
      let info;
      for (let i = 0; i < 100 && !info; i++) {
        info = (await targets('page')).find((page) => page.url.endsWith('/popup.html') && page.targetId !== popup?.targetId);
        if (!info) await new Promise((r) => setTimeout(r, 50));
      }
      popup = { targetId: info.targetId };
      popup.sessionId = (await devtools.send('Target.attachToTarget', { targetId: info.targetId, flatten: false })).sessionId;
    },
    async popup(done) {
      let seen = null;
      for (let i = 0; i < 100; i++) {
        seen = await evaluate(`(() => {
          const text = (id) => document.getElementById(id)?.textContent ?? '';
          return { title: text('title'), text: text('text'), action: document.getElementById('action')?.hidden ? '' : text('action'), host: text('host') };
        })()`);
        if (seen && done(seen)) break;
        await new Promise((r) => setTimeout(r, 100));
      }
      return seen ?? {};
    },
    press: () => evaluate(`document.getElementById('action').click()`),
    shot: async (path) => writeFileSync(path, Buffer.from((await inPopup('Page.captureScreenshot', { format: 'png' })).data, 'base64')),
    close: () => context.close(),
  };
}
