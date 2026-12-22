import { afterEach, expect, it } from 'vitest';
import { evalLabelText } from '../logic/decisionJournal';
import { analysisSummary, passLabel } from '../logic/refine';
import { motifLabel } from '../logic/whyNot';
import { renderOpeningHeader } from '../ui/openingHeader';
import { renderLoadError } from '../ui/pending';
import { setLanguage } from './index';

afterEach(() => setLanguage('auto'));

it('renders opening and pending review panels in the selected language', () => {
  const opening = { history: [], ply: 0, explorerOpen: false };
  setLanguage('de');
  expect(renderOpeningHeader(opening)).toContain('Eröffnung noch nicht bestimmt');
  expect(renderLoadError('a < b')).toContain('Zurück zur Bibliothek');
  expect(renderLoadError('a < b')).toContain('a &lt; b');
  expect(passLabel({ pass: 1, passes: 3 })).toBe('2 von 3');
  expect(evalLabelText('winning')).toBe('Gewonnen');
  expect(analysisSummary(null, { status: 'complete', depth: 30 }).text).toBe('Abgeschlossen · Tiefe 30');
  setLanguage('es');
  expect(renderOpeningHeader(opening)).toContain('Apertura aún sin identificar');
  expect(renderLoadError('')).toContain('Volver a la biblioteca');
  expect(motifLabel('fork')).toBe('ataque doble');
  expect(evalLabelText('winning')).toBe('Ganadora');
});

it('keeps new analysis, review, player and opening template labels in the catalogs', () => {
  const sources = import.meta.glob<string>(
    '../ui/{analysisBoard,analysisView,analysisPending,boardEditor,depthStability,engineCompare,playerView,openingView,openingExplorer,openingHeader,pending,reviewPanels,panels,reviewApp}.ts',
    { query: '?raw', import: 'default', eager: true },
  );
  expect(Object.keys(sources)).toHaveLength(14);
  for (const [file, source] of Object.entries(sources)) {
    const labels = source.match(/>[A-Z][A-Za-z ,!?.…-]+<|(?:aria-label|title|placeholder)="[A-Z][A-Za-z ,!?.…-]+"/g) ?? [];
    expect(labels.filter(label => !['>FEN<', '>ECO<', '>DTZ<', '>DTM<'].includes(label)), file).toEqual([]);
  }
});
