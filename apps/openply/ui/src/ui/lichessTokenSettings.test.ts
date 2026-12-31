import { afterEach, describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { setLanguage } from '../i18n';
import { SAVED_TOKEN } from '../data/tauriSource';
import { lichessTokenSection, validateLichessSyncToken } from './lichessTokenSettings';

afterEach(() => {
  setLanguage('en');
});

describe('lichessTokenSection', () => {
  it('stays collapsed by default, explains no permissions are needed and what it brings, and disables Remove when empty', () => {
    const html = lichessTokenSection(DEFAULT_SETTINGS, { open: false, msg: null });
    expect(html).toContain('data-lichess-token-details');
    expect(html).not.toContain('data-lichess-token-details open');
    expect(html).toContain('No Lichess token is stored.');
    expect(html).toContain('Permission needed: none.');
    expect(html).toContain('60 games per second');
    expect(html).toContain('https://lichess.org');
    expect(html).toMatch(/data-action="clearLichessSyncToken"[^>]*disabled/);
    expect(html).not.toContain('class="set-badge"');
  });

  it('shows stored state and enables Remove without ever rendering the raw token', () => {
    const html = lichessTokenSection(
      { ...DEFAULT_SETTINGS, lichess_sync_token: SAVED_TOKEN, secrets_in_keychain: true },
      { open: true, msg: null },
    );
    expect(html).toContain('data-lichess-token-details open');
    expect(html).toContain('Saved');
    expect(html).toContain('A Lichess token is stored in your system keychain.');
    expect(html).not.toMatch(/data-action="clearLichessSyncToken"[^>]*disabled/);
    expect(html).not.toContain(SAVED_TOKEN);
  });

  it('does not claim a keychain that is not confirmed', () => {
    const html = lichessTokenSection({ ...DEFAULT_SETTINGS, lichess_sync_token: SAVED_TOKEN }, { open: true, msg: null });
    expect(html).toContain('A Lichess token is saved.');
    expect(html).not.toContain('is stored in your system keychain');
    expect(html).toMatch(/id="lichessSyncTokenInput"[^>]*disabled/);
  });

  it('disables saving and explains why when no system keychain is available', () => {
    const html = lichessTokenSection(
      { ...DEFAULT_SETTINGS, secrets_in_keychain: false },
      { open: true, msg: null },
    );
    expect(html).toContain('No system keychain is available');
    expect(html).toMatch(/id="lichessSyncTokenInput"[^>]*disabled/);
    expect(html).toMatch(/type="submit"[^>]*disabled/);
  });

  it('renders plain translations in German and Spanish', () => {
    setLanguage('de');
    const de = lichessTokenSection(DEFAULT_SETTINGS, { open: true, msg: null });
    expect(de).toContain('Lichess-Token (optional)');
    expect(de).toContain('Benötigte Berechtigung: keine.');

    setLanguage('es');
    const es = lichessTokenSection(DEFAULT_SETTINGS, { open: true, msg: null });
    expect(es).toContain('Token de Lichess (opcional)');
    expect(es).toContain('Permiso necesario: ninguno.');
  });
});

describe('validateLichessSyncToken', () => {
  it('trims valid tokens and rejects empty, whitespace, or non-ASCII values', () => {
    expect(validateLichessSyncToken('  test-fake-token-123  ')).toEqual({ ok: true, token: 'test-fake-token-123' });
    expect(validateLichessSyncToken('   ').ok).toBe(false);
    expect(validateLichessSyncToken('test-bad token').ok).toBe(false);
    expect(validateLichessSyncToken('test-bad\ntoken').ok).toBe(false);
    expect(validateLichessSyncToken('test-bad\u200btoken').ok).toBe(false);
  });
});
