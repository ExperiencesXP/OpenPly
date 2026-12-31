import { afterEach, describe, expect, it, vi } from 'vitest';

describe('loading a language', () => {
  afterEach(() => {
    vi.doUnmock('./de');
    vi.resetModules();
    vi.restoreAllMocks();
  });

  it('falls back to English when the texts cannot be read', async () => {
    vi.resetModules();
    vi.doMock('./de', () => { throw new Error('missing file'); });
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { en, loadLanguage, t } = await import('./messages');
    const { setLanguage } = await import('./locale');
    setLanguage('de');
    await expect(loadLanguage('de')).resolves.toBe(false);
    expect(t('settings.clear')).toBe(en['settings.clear']);
    expect(log).toHaveBeenCalled();
  });

  it('loads a language once and then has its texts', async () => {
    vi.resetModules();
    const { catalogs, en, loadLanguage, t } = await import('./messages');
    const { setLanguage } = await import('./locale');
    expect(catalogs.de).toBeUndefined();
    setLanguage('de');
    await loadLanguage('de');
    expect(await loadLanguage('de')).toBe(false);
    expect(t('settings.clear')).toBe(catalogs.de['settings.clear']);
    expect(t('settings.clear')).not.toBe(en['settings.clear']);
  });
});
