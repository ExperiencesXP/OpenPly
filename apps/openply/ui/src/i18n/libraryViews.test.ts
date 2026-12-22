import { afterEach, expect, it } from 'vitest';
import { DEFAULT_FILTERS, filterChips, formatLibraryCount } from '../logic/library';
import { savedMessage } from '../ui/pgnEditDialog';
import { bindLabels } from './labels';
import { setLanguage, t, tn } from './index';

afterEach(() => setLanguage('auto'));

it('translates existing filters, confirmations, counts and import results on a language change', () => {
  const filters = { ...DEFAULT_FILTERS, result: '1-0' as const };
  setLanguage('de');
  expect(filterChips(filters)[0]?.label).toBe('Weiß hat gewonnen');
  expect(t('libraryView.library.deleteThisGame')).toBe('Diese Partie löschen?');
  expect(formatLibraryCount(2)).toBe('2 Partien');
  expect(tn('libraryView.import.pasted', 1)).toBe('1 eingefügte Partie');
  setLanguage('es');
  expect(filterChips(filters)[0]?.label).toBe('Ganaron las blancas');
  expect(formatLibraryCount(1)).toBe('1 partida');
  expect(tn('libraryView.import.pasted', 2)).toBe('2 partidas pegadas');
  expect(savedMessage({ original_pgn: null, analysis_invalidated: false })).toBe('PGN guardado.');
});

it('refreshes an input label without replacing the input or its value and releases its listener', () => {
  const input = {
    value: '1. e4 e5',
    label: '',
    getAttribute: () => 'libraryView.import.pgnText',
    setAttribute(name: string, value: string) {
      expect(name).toBe('aria-label');
      this.label = value;
    },
  };
  const host = { querySelectorAll: (s: string) => s === '[data-i18n-aria-label]' ? [input] : [] };
  setLanguage('en');
  const dispose = bindLabels(host as unknown as HTMLElement);
  expect(input.label).toBe('PGN text');
  setLanguage('es');
  expect(input.label).toBe(t('libraryView.import.pgnText'));
  expect(input.value).toBe('1. e4 e5');
  dispose();
  setLanguage('en');
  expect(input.label).not.toBe('PGN text');
});

it('keeps new Library and Import template labels in the catalogs', () => {
  const views = import.meta.glob<string>('../ui/{library,libraryTags,pgnEditDialog,importView,watchedFolder}.ts',
    { query: '?raw', import: 'default', eager: true });
  expect(Object.keys(views)).toHaveLength(5);
  for (const [file, source] of Object.entries(views)) {
    const labels = source.match(/>[A-Z][A-Za-z ,!?.…-]+<|(?:aria-label|title|placeholder)="[A-Z][A-Za-z ,!?.…-]+"/g) ?? [];
    expect(labels.filter(label => label !== '>Lichess<'), file).toEqual([]);
  }
});
