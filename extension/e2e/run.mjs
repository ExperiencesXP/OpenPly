// End to end: the unpacked extension, a real browser, the real host and a real archive, against a
// fake chess.com and Lichess. OpenSkak is not involved. See extension/README.md.
//
//   node extension/e2e/run.mjs chromium|firefox
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { startSite } from './site.mjs';

const browserName = process.argv[2];
const { launch } = await import(`./${browserName}.mjs`);
const extension = fileURLToPath(new URL('..', import.meta.url));
const link = resolve(process.env.OPENPLY_LINK ?? join(extension, '../target/debug/openply-link'));

const root = mkdtempSync(join(tmpdir(), 'openply-e2e-'));
const env = {
  ...process.env,
  HOME: join(root, 'home'),
  XDG_CONFIG_HOME: join(root, 'config'),
  OPENPLY_DATA_DIR: join(root, 'data'),
  PATH: `${join(root, 'bin')}:${process.env.PATH}`,
};
for (const dir of ['home', 'config', 'data', 'bin']) mkdirSync(join(root, dir));
// The host opens the app through xdg-open; this one writes the link down instead.
writeFileSync(join(root, 'bin/xdg-open'), `#!/bin/sh\necho "$1" >> '${root}/opened'\n`);
chmodSync(join(root, 'bin/xdg-open'), 0o755);

const host = (...args) => spawnSync(link, [...args, '--browser', browserName], { env, encoding: 'utf8' });
const stored = () => {
  const path = join(root, 'data/openply.sqlite');
  if (!existsSync(path)) return [];
  const db = new DatabaseSync(path);
  try {
    return db.prepare('SELECT id FROM games ORDER BY id').all().map((row) => row.id);
  } finally {
    db.close();
  }
};

const site = await startSite(root);
const browser = await launch({ root, env, extension, proxyPort: site.port });
let step = '';
const expect = async (name, wanted) => {
  step = name;
  const seen = await browser.popup((popup) => popup.title === wanted);
  assert.equal(seen.title, wanted, JSON.stringify(seen));
  console.log(`ok  ${name}: "${seen.title}"${seen.action ? ` [${seen.action}]` : ''}`);
  if (process.env.SHOTS) await browser.shot?.(join(process.env.SHOTS, `${browserName}-${name.replace(/\W+/g, '-')}.png`));
  return seen;
};
try {
  await browser.open('https://lichess.org/finish01');
  await expect('before Install', 'OpenPly is not connected');

  if (browserName === 'chromium') assert.fail('Lane P intentional extension gate probe');
  assert.equal(host('--install').status, 0);
  if (process.env.OPENPLY_HOST) {
    // Let another program act as the host, such as the desktop app itself.
    const file = execFileSync('grep', ['-rl', 'openply_link', join(root, 'home'), join(root, 'config'), '--include=openply_link.json'], { encoding: 'utf8' }).trim();
    writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, 'utf8')), path: resolve(process.env.OPENPLY_HOST) }));
  }
  const check = host('--check');
  assert.equal(check.status, 0, check.stderr);
  console.log(`ok  connection check: ${check.stderr.trim()}`);

  await browser.open('https://lichess.org/');
  await expect('no game', 'No game on this page');

  for (const [url, name] of [['https://lichess.org/running1', 'Lichess'], ['https://www.chess.com/game/live/7654321', 'Chess.com']]) {
    await browser.open(url);
    const seen = await expect(`${name} game in progress`, 'This game has no result yet');
    assert.equal(seen.action, '');
  }
  assert.ok(!site.requests.some((url) => /export\/running1.*moves=true/.test(url)), 'the moves of a running game were requested');
  assert.deepEqual(stored(), []);

  for (const [url, id, name] of [['https://lichess.org/finish01', 'lichess:finish01', 'Lichess'], ['https://www.chess.com/game/live/1234567', 'chesscom:1234567', 'Chess.com']]) {
    await browser.open(url);
    assert.equal((await expect(`${name} finished game`, 'Finished, not in OpenPly')).action, 'Send to OpenPly');
    assert.ok(!stored().includes(id), 'nothing is stored before Send');
    await browser.press();
    assert.equal((await expect(`${name} after Send`, 'In OpenPly')).action, 'Open in OpenPly');
    assert.ok(stored().includes(id));
    await browser.open(url);
    await expect(`${name} opened again`, 'In OpenPly');
    await browser.press();
    for (let i = 0; i < 50 && !(existsSync(join(root, 'opened')) && readFileSync(join(root, 'opened'), 'utf8').includes(id)); i++) await new Promise((r) => setTimeout(r, 100));
    assert.match(readFileSync(join(root, 'opened'), 'utf8'), new RegExp(`openply://game/${id}`));
    console.log(`ok  ${name} Open: openply://game/${id}`);
  }

  assert.equal(host('--uninstall').status, 0);
  await browser.open('https://lichess.org/finish01');
  await expect('after Remove', 'OpenPly is not connected');
  console.log(`archive: ${stored().join(', ')}\nhosts asked for: ${[...site.hosts].join(', ')}\nPASS ${browserName} ${browser.version}`);
} catch (error) {
  console.error(`FAILED at "${step}"\n`, error, '\nrequests:', site.requests);
  process.exitCode = 1;
} finally {
  await browser.close().catch(() => {});
  site.close();
  rmSync(root, { recursive: true, force: true });
}
