import { describe, expect, it } from 'vitest';
import type { LinkBrowserStatus, LinkHostReport } from '../data/appTypes';
import {
  checkFacts,
  chromiumInstallId,
  isLinkBrowserId,
  joinLabels,
  knownChromiumExtensionId,
  linkBadge,
  validateChromiumExtensionId,
  visibleLinkBrowsers,
} from './linkBrowsers';

const ID = 'abcdefghijklmnopabcdefghijklmnop';

function status(browser: LinkBrowserStatus['browser'], over: Partial<LinkBrowserStatus> = {}): LinkBrowserStatus {
  return {
    browser,
    label: browser,
    format: browser === 'firefox' ? 'firefox' : 'chromium',
    detected: false,
    installed: false,
    manifest_path: `/x/${browser}.json`,
    registry_key: null,
    extension_id: null,
    problem: null,
    ...over,
  };
}

function report(browsers: LinkBrowserStatus[], pinned: string | null = null): LinkHostReport {
  return { installed: false, host: 'openply_link', manifest_path: '', registry_key: null, browsers, pinned_chromium_extension_id: pinned };
}

const ALL = (['firefox', 'chrome', 'edge', 'brave', 'chromium'] as const).map((b) => status(b));

describe('Chromium extension id validation', () => {
  it('accepts exactly 32 letters a to p, trimmed', () => {
    expect(validateChromiumExtensionId(ID)).toEqual({ id: ID });
    expect(validateChromiumExtensionId(`  ${ID}\n`)).toEqual({ id: ID });
  });

  it.each([
    ['', 'Enter an extension ID'],
    ['*', 'Wildcards'],
    [`chrome-extension://${ID}/`, 'without chrome-extension://'],
    ['chrome-extension://*/', 'without chrome-extension://'],
    [ID.slice(1), 'This one has 31'],
    [`${ID}a`, 'This one has 33'],
    [`${ID.slice(1)}q`, 'a to p'],
    [ID.toUpperCase(), 'a to p'],
    ['0123456789abcdef0123456789abcdef', 'a to p'],
    ['openskak@experiencesxp.github.io', 'a to p'], // the Gecko id happens to be 32 characters
  ])('refuses %j', (text, message) => {
    const checked = validateChromiumExtensionId(text);
    expect('error' in checked && checked.error).toContain(message);
  });
});

describe('chromiumInstallId', () => {
  it('uses the typed id, or the pinned one when nothing is typed', () => {
    expect(chromiumInstallId(ID, null)).toEqual({ id: ID });
    expect(chromiumInstallId('', ID)).toEqual({ id: undefined });
    expect(chromiumInstallId(' ', ID)).toEqual({ id: undefined });
    expect('error' in chromiumInstallId('', null)).toBe(true);
    expect('error' in chromiumInstallId('*', ID)).toBe(true);
  });
});

describe('browser listing', () => {
  it('always lists Firefox, Chrome, Edge and Brave; Chromium only when present', () => {
    expect(visibleLinkBrowsers(report(ALL)).map((b) => b.browser)).toEqual(['firefox', 'chrome', 'edge', 'brave']);
    for (const over of [{ detected: true }, { installed: true }, { problem: 'broken' }]) {
      const browsers = ALL.map((b) => (b.browser === 'chromium' ? { ...b, ...over } : b));
      expect(visibleLinkBrowsers(report(browsers)).map((b) => b.browser)).toContain('chromium');
    }
  });

  it('badges installed, broken, detected and missing browsers differently', () => {
    expect(linkBadge(status('chrome', { installed: true }))).toEqual({ tone: 'ok', label: 'link.badgeInstalled' });
    expect(linkBadge(status('chrome', { problem: 'x', detected: true }))).toEqual({ tone: 'warn', label: 'link.badgeRepair' });
    expect(linkBadge(status('chrome', { detected: true }))).toEqual({ tone: 'idle', label: 'link.badgeNotInstalled' });
    expect(linkBadge(status('chrome'))).toEqual({ tone: 'muted', label: 'link.badgeNotDetected' });
  });

  it('prefills only a second extension, never OpenPly’s own', () => {
    expect(knownChromiumExtensionId(null)).toBe('');
    expect(knownChromiumExtensionId(report(ALL))).toBe('');
    expect(knownChromiumExtensionId(report(ALL, 'pinnedpinnedpinnedpinnedpinnedpi'))).toBe('');
    const own = ALL.map((b) => (b.browser === 'edge' ? { ...b, installed: true, extension_id: 'pinnedpinnedpinnedpinnedpinnedpi' } : b));
    expect(knownChromiumExtensionId(report(own, 'pinnedpinnedpinnedpinnedpinnedpi'))).toBe('');
    const installed = ALL.map((b) => (b.browser === 'edge' ? { ...b, installed: true, extension_id: ID } : b));
    expect(knownChromiumExtensionId(report(installed, 'pinnedpinnedpinnedpinnedpinnedpi'))).toBe(ID);
  });

  // Every code of `Problem::code` and `CheckResult` in crates/openply-link, except `ok`.
  it.each(['not_installed', 'unreadable', 'other_host', 'extension_missing', 'extension_unknown', 'program_missing', 'registry', 'start_failed', 'no_answer', 'bad_answer', 'archive_unavailable'])(
    'explains %s and says how to fix it',
    (code) => {
      const { cause, fix } = checkFacts(code);
      expect(cause).not.toBe(code);
      expect(fix).not.toBe('');
    },
  );

  it('passes an unknown code through', () => {
    expect(checkFacts('new_code')).toEqual({ cause: 'new_code', fix: '' });
  });

  it('knows its browser ids and joins labels in prose', () => {
    expect(isLinkBrowserId('brave')).toBe(true);
    expect(isLinkBrowserId('vivaldi')).toBe(false);
    expect(isLinkBrowserId(undefined)).toBe(false);
    expect(joinLabels([])).toBe('');
    expect(joinLabels(['Firefox'])).toBe('Firefox');
    expect(joinLabels(['Firefox', 'Brave'])).toBe('Firefox and Brave');
    expect(joinLabels(['Firefox', 'Google Chrome', 'Brave'])).toBe('Firefox, Google Chrome and Brave');
  });
});
