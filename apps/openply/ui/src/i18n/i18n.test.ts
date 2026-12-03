import { afterEach, describe, expect, it } from 'vitest';
import {
  DEFAULT_LOCALE,
  formatDayMonth,
  formatMediumDate,
  formatNumber,
  formatPercent,
  formatShortDate,
  getLocale,
  onLocaleChange,
  registerCatalog,
  resolveLocale,
  setLocale,
  t,
  tn,
} from '.';
import { en } from './messages';

const NOV_30 = Date.UTC(2026, 10, 30, 12);

afterEach(() => {
  setLocale(DEFAULT_LOCALE);
  registerCatalog('de', {});
});

describe('locale resolution', () => {
  it('takes the first valid preference and canonicalises it', () => {
    expect(resolveLocale([null, 'not a locale!', 'de-de', 'fr'])).toBe('de-DE');
  });

  it('falls back to the default when nothing usable is offered', () => {
    expect(resolveLocale([])).toBe(DEFAULT_LOCALE);
    expect(resolveLocale([undefined, ''])).toBe(DEFAULT_LOCALE);
  });

  it('tells listeners when the locale changes, and only then', () => {
    const seen: string[] = [];
    const stop = onLocaleChange((l) => seen.push(l));
    setLocale('fr-FR');
    setLocale('fr-FR');
    stop();
    setLocale('de-DE');
    expect(seen).toEqual(['fr-FR']);
    expect(getLocale()).toBe('de-DE');
  });
});

describe('locale-aware formatting', () => {
  it('groups and separates numbers the way the locale does', () => {
    expect(formatNumber(2438640)).toBe('2,438,640');
    setLocale('de-DE');
    expect(formatNumber(2438640)).toBe('2.438.640');
    expect(formatPercent(0.425, 1)).toBe('42,5\u00a0%');
  });

  it('orders day and month the way the locale does', () => {
    expect(formatShortDate(NOV_30, NOV_30)).toBe('30 Nov');
    expect(formatMediumDate(NOV_30)).toBe('30 Nov 2026');
    setLocale('en-US');
    expect(formatShortDate(NOV_30, NOV_30)).toBe('Nov 30');
    expect(formatShortDate(NOV_30, Date.UTC(2027, 0, 5))).toBe('Nov 30, 2026');
    expect(formatDayMonth(NOV_30)).toBe('Nov 30');
  });
});

describe('messages', () => {
  it('fills placeholders and formats numbers in them', () => {
    expect(t('title.page', { page: 'Library' })).toBe('Library · OpenPly');
    expect(t('engine.hashValue', { mb: 1024 })).toBe('1,024 MB');
  });

  it('picks the plural form from Intl.PluralRules', () => {
    expect(tn('count.games', 1)).toBe('1 game');
    expect(tn('count.games', 0)).toBe('0 games');
    expect(tn('count.games', 1200)).toBe('1,200 games');
  });

  it('uses a registered translation and falls back to English for missing keys', () => {
    registerCatalog('de', { 'nav.library': 'Bibliothek', 'count.games': { one: '{count} Partie', other: '{count} Partien' } });
    setLocale('de-DE');
    expect(t('nav.library')).toBe('Bibliothek');
    expect(tn('count.games', 1500)).toBe('1.500 Partien');
    expect(t('nav.insights')).toBe('Insights');
  });

  it('every counted message has an `other` form and consistent placeholders', () => {
    for (const [key, message] of Object.entries(en)) {
      if (typeof message === 'string') continue;
      expect(message.other, key).toBeTypeOf('string');
      const holes = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join();
      for (const form of Object.values(message)) expect(holes(form), key).toBe(holes(message.other));
    }
  });
});
