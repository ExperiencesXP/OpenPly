import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const manifest = JSON.parse(read('manifest.json'));

test('the public key gives the Chromium id the host allows', () => {
  // PINNED_CHROMIUM_EXTENSION_ID in crates/openply-link/src/manifest.rs.
  const digest = createHash('sha256').update(Buffer.from(manifest.key, 'base64')).digest('hex').slice(0, 32);
  const id = [...digest].map((c) => 'abcdefghijklmnop'[parseInt(c, 16)]).join('');
  assert.equal(id, 'bgoidknfdhghjoalddjpgemgnloibjde');
});

test('it asks for no site access and nothing that runs in the background', () => {
  assert.deepEqual(manifest.permissions, ['activeTab', 'scripting', 'nativeMessaging']);
  for (const key of ['host_permissions', 'optional_host_permissions', 'content_scripts', 'background', 'externally_connectable']) {
    assert.equal(key in manifest, false, key);
  }
});

test('no code or request goes to another server', () => {
  for (const file of ['popup.html', 'popup.js', 'popup.css', 'games.js', 'link.js']) {
    const text = read(file);
    assert.doesNotMatch(text, /(?:src|href)="https?:|import\(|eval\(|XMLHttpRequest|sendBeacon|WebSocket|innerHTML/, file);
    // The one fetch goes to the page's own origin.
    for (const [call] of text.matchAll(/fetch\([^)]*/g)) assert.match(call, /^fetch\(location\.origin \+ path/, file);
  }
});

test('every language has every message, and every message used exists', () => {
  const locales = readdirSync(new URL('../_locales', import.meta.url));
  const keys = (locale) => Object.keys(JSON.parse(read(`_locales/${locale}/messages.json`))).sort();
  const en = keys('en');
  for (const locale of locales) assert.deepEqual(keys(locale), en, locale);
  for (const [, key] of read('popup.js').matchAll(/\bt\('([a-z_]+)'/g)) assert.ok(en.includes(key), key);
  const pairs = {
    page: ['unfinished', 'variant', 'missing', 'unreadable', 'failed'],
    state: ['not_archived', 'archived', 'queued', 'review_ready'],
    error: ['not_registered', 'forbidden', 'stopped', 'silent', 'outdated', 'archive', 'refused', 'unexpected'],
  };
  for (const [prefix, names] of Object.entries(pairs)) {
    for (const name of names) for (const part of ['title', 'text']) assert.ok(en.includes(`${prefix}_${name}_${part}`), `${prefix}_${name}_${part}`);
  }
});
