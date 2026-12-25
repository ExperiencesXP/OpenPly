import { mkdir, writeFile } from 'node:fs/promises';
import { basename, join } from 'node:path';
import { chromium } from 'playwright';

export const launch = () => chromium.launch({ executablePath: process.env.CHROMIUM_PATH });

// Save every live viewport before teardown, including concurrent coach checks.
export async function saveFailure(browser, error) {
  const dir = join('target', 'smoke', basename(process.argv[1], '.mjs'));
  await mkdir(dir, { recursive: true });
  const log = [error.stack ?? String(error)];
  for (const [i, page] of (browser?.contexts() ?? []).flatMap(context => context.pages()).entries()) {
    const file = `page-${i}.png`;
    log.push(`${file} ${JSON.stringify(page.viewportSize())} ${page.url()}`);
    try {
      await page.screenshot({ path: join(dir, file), timeout: 5000 });
      for (const message of await page.consoleMessages()) log.push(message.text());
      for (const exception of await page.pageErrors()) log.push(exception.stack);
    } catch (captureError) {
      log.push(String(captureError));
    }
  }
  await writeFile(join(dir, 'failure.log'), log.join('\n'));
  console.error(`Diagnostics saved in ${dir}`);
}
