// Writes the two folders the stores take into target/extension/{firefox,chromium}: the extension's
// own files without tests, and a manifest without the other browser's keys. Submits nothing.
//
//   node extension/tools/package.mjs
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const source = fileURLToPath(new URL('..', import.meta.url));
const target = fileURLToPath(new URL('../../target/extension/', import.meta.url));
const FILES = ['popup.html', 'popup.css', 'popup.js', 'games.js', 'link.js', 'icons', '_locales'];
// The Chrome Web Store assigns the key itself and refuses an upload that carries one.
const OTHER = { firefox: ['key', 'minimum_chrome_version'], chromium: ['key', 'browser_specific_settings'] };

for (const [browser, drop] of Object.entries(OTHER)) {
  const out = join(target, browser);
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  for (const file of FILES) cpSync(join(source, file), join(out, file), { recursive: true });
  const manifest = JSON.parse(readFileSync(join(source, 'manifest.json'), 'utf8'));
  for (const key of drop) delete manifest[key];
  writeFileSync(join(out, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  console.log(out);
}
