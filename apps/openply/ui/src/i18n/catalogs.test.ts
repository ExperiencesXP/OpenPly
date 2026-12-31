import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { classLabel, spansToHtml, spansToPlain } from '../ui/format';
import { appearanceSection } from '../ui/settings';
import { renderFilters } from '../ui/insightsRender';
import { catalogs, en, loadLanguage, registerCatalog, t, tn, type MessageKey } from './messages';
import { platformLabel } from './findings';
import { DEFAULT_LOCALE, documentLanguage, getLocale, languageFor, languages, setLanguage, setLocale } from './locale';

afterEach(() => {
  registerCatalog('es');
  setLanguage('auto');
  setLocale(DEFAULT_LOCALE);
  vi.unstubAllGlobals();
});

describe('bundled catalogs', () => {
  const holes = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map(m => m[1]).sort();
  for (const [language, catalog] of Object.entries(catalogs)) {
    it(`${language} has every key, plural form and interpolation parameter`, () => {
      expect(Object.keys(catalogs).sort()).toEqual(Object.keys(languages).sort());
      expect(Object.keys(catalog).sort()).toEqual(Object.keys(en).sort());
      for (const key of Object.keys(en) as MessageKey[]) {
        const original = en[key];
        const translated = catalog[key];
        const context = `${language}.${key}`;
        expect(typeof translated, context).toBe(typeof original);
        const source = typeof original === 'string' ? original : original.other;
        if (typeof translated !== 'string') {
          expect(translated.other, context).toBeTruthy();
          expect(translated.one, context).toBeTruthy();
        }
        for (const form of typeof translated === 'string' ? [translated] : Object.values(translated)) {
          expect(form.trim(), context).toBeTruthy();
          expect(holes(form), context).toEqual(holes(source));
          expect(form.replace(/\{\w+\}/g, ''), context).not.toMatch(/[{}]/);
        }
      }
    });
  }

  it('updates the document and views while keeping regional number formatting independent', () => {
    const setItem = vi.fn();
    vi.stubGlobal('localStorage', { setItem });
    vi.stubGlobal('document', { documentElement: { lang: '' } });
    setLocale('de-DE');
    expect(documentLanguage()).toBe('de');
    setLanguage('es');
    expect(setItem).toHaveBeenCalledWith('openply.language', 'es');
    expect(document.documentElement.lang).toBe('es');
    expect(getLocale()).toBe('de-DE');
    expect(tn('count.games', 1200)).toBe('1.200 partidas');
    expect(appearanceSection(DEFAULT_SETTINGS)).toContain('Apariencia');
    expect(renderFilters({ speed: '', colour: '', period: 'all' })).toContain('Cualquier ritmo');
    setLanguage('de');
    expect(appearanceSection(DEFAULT_SETTINGS)).toContain('Darstellung');
    expect(renderFilters({ speed: '', colour: '', period: 'all' })).toContain('Alle Tempi');
    expect(document.documentElement.lang).toBe('de');
  });

  it('falls back per key and on unknown locales', () => {
    expect(languageFor('es-MX')).toBe('es');
    expect(languageFor('zz')).toBe('en');
    registerCatalog('es', { 'nav.library': 'Biblioteca' });
    setLanguage('es');
    expect(t('nav.library')).toBe('Biblioteca');
    expect(t('nav.review')).toBe('Review');
    expect(tn('count.games', 2)).toBe('2 games');
  });

  it('localizes coach headlines and preserves interactive moves and escaped custom names', () => {
    setLanguage('es');
    const spans = [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is {a:class}' }] as const;
    expect(spansToPlain([...spans], 'mistake', DEFAULT_SETTINGS)).toBe('e4 · Error');
    const custom = { ...DEFAULT_SETTINGS, class_labels: { mistake: '<error>' } };
    expect(classLabel(custom, 'mistake')).toBe('<error>');
    const html = spansToHtml([...spans], 'mistake', custom);
    expect(html).toContain('data-hover-uci="e2e4"');
    expect(html).toContain('&lt;error&gt;');
    const stored = [{ kind: 'text' as const, text: en['coach.copy.mateNext'] }];
    expect(spansToPlain(stored, 'blunder', custom)).toBe('Hay mate en la siguiente jugada.');
    expect(spansToHtml([{ kind: 'text', text: 'Original <note>' }], 'good', custom)).toBe('Original &lt;note&gt;');
  });

  it('keeps cached platformLabel and plural rules in sync across language switches', async () => {
    expect(await loadLanguage('de')).toBe(false);
    setLanguage('en');
    expect(platformLabel('over the board')).toBe('over the board');
    expect(tn('count.games', 1)).toBe('1 game');
    setLanguage('de');
    expect(platformLabel('over the board')).not.toBe('over the board');
    expect(tn('count.games', 1)).toBe('1 Partie');
    expect(tn('count.games', 2)).toBe('2 Partien');
    setLanguage('es');
    expect(tn('count.games', 1)).toBe('1 partida');
    expect(tn('count.games', 2)).toBe('2 partidas');
  });
});
