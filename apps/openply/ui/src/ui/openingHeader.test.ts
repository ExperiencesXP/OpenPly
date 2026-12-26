import { afterEach, describe, expect, it } from 'vitest';
import type { Opening } from '../data/types';
import { setLanguage } from '../i18n';
import { openingAtPly, openingDescription } from '../logic/opening';
import { renderAnalysisOpeningPanel, renderOpeningHeader } from './openingHeader';

afterEach(() => setLanguage('auto'));

const BARNES: Opening = {
  eco: 'A00',
  name: 'Barnes Opening',
  family: 'Barnes Opening',
  variation: null,
  book_plies: 1,
  book_version: 'test-book',
};
const NAJDORF: Opening = {
  eco: 'B90',
  name: 'Sicilian Defense: Najdorf Variation',
  family: 'Sicilian Defense',
  variation: 'Najdorf Variation',
  book_plies: 10,
  book_version: 'test-book',
};

describe('the opening review header', () => {
  it('uses the exact book position and keeps the last name after the book ends', () => {
    const history = [null, BARNES, null, null];
    expect(openingAtPly(history, 1)).toEqual({ opening: BARNES, ply: 1, exact: true });
    expect(openingAtPly(history, 2)).toEqual({ opening: BARNES, ply: 1, exact: false });
    expect(openingAtPly(history, 0)).toEqual({ opening: null, ply: null, exact: false });
  });

  it('ships original descriptions for common families and a graceful fallback', () => {
    expect(openingDescription(NAJDORF)).toContain('Sicilian');
    expect(openingDescription(BARNES)).not.toContain('Wikibooks');
  });

  it('renders the name, ECO, description and explorer affordance in loaded and empty states', () => {
    const loaded = renderOpeningHeader({ history: [null, BARNES, null], ply: 1, explorerOpen: false });
    expect(loaded).toContain('Barnes Opening');
    expect(loaded).toContain('A00');
    expect(loaded).toContain('data-action="toggleOpeningExplorer"');
    const afterBook = renderOpeningHeader({ history: [null, BARNES, null], ply: 2, explorerOpen: false });
    expect(afterBook).toContain('Book ended after ply 1');
    const empty = renderOpeningHeader({ history: [null, null], ply: 1, explorerOpen: false });
    expect(empty).toContain('Opening not identified yet');
    expect(empty).toContain('data-action="toggleOpeningExplorer"');
  });

  it('does not claim the position is out of book before a line is named', () => {
    const start = renderOpeningHeader({ history: [null, BARNES, null], ply: 0, explorerOpen: false });
    expect(start).toContain('<h2>Opening not identified yet</h2>');
    expect(start).toContain('No named book position has been reached yet.');
    expect(start).not.toContain('outside the embedded opening book');
    expect(start).not.toContain('opening-description');
    expect(start).not.toContain('Book ended');
  });

  it('moves from unidentified to named to past the book, and back again', () => {
    const history = [null, BARNES, null];
    const at = (ply: number): string => renderOpeningHeader({ history, ply, explorerOpen: false });
    const [start, named, past] = [at(0), at(1), at(2)];
    expect(start).toContain('Opening not identified yet');
    expect(named).toContain('Barnes Opening');
    expect(named).toContain('In opening book');
    expect(named).not.toContain('not identified');
    expect(past).toContain('Barnes Opening');
    expect(past).toContain('Book ended after ply 1');
    expect([at(1), at(0)]).toEqual([named, start]);
  });

  it('names a practice origin and links to the source game at its ply', () => {
    const origin = renderOpeningHeader({
      history: undefined,
      ply: 0,
      explorerOpen: false,
      origin: { game_id: 'lichess:abc', ply: 17, label: 'Alice vs Bob' },
    });
    expect(origin).toContain('Ply 17 from');
    expect(origin).toContain('data-action="openOrigin"');
    expect(origin).toContain('data-game="lichess:abc"');
    expect(origin).toContain('data-ply="17"');
    expect(origin).toContain('Alice vs Bob');
    expect(origin).not.toContain('Opening not identified yet');
  });

  it('ships rich original descriptions for newly covered families and iconic variations', () => {
    const scotch: Opening = { eco: 'C45', name: 'Scotch Game', family: 'Scotch Game', variation: null, book_plies: 5 };
    const najdorfSub: Opening = {
      eco: 'B90',
      name: 'Sicilian Defense: Najdorf Variation, English Attack',
      family: 'Sicilian Defense',
      variation: 'Najdorf Variation, English Attack',
      book_plies: 11,
    };
    const qidComma: Opening = {
      eco: 'E12',
      name: "Queen's Indian Defense, with e3",
      family: "Queen's Indian Defense, with e3",
      variation: null,
      book_plies: 6,
    };
    expect(openingDescription(scotch)).toContain('3.d4');
    expect(openingDescription(najdorfSub)).toContain('Najdorf');
    expect(openingDescription(najdorfSub)).toContain('Sicilian');
    expect(openingDescription(qidComma)).toContain('fianchettoes');
  });
});

describe('the collapsible analysis opening panel', () => {
  it('renders ECO, name, description, aria-expanded and keeps the name visible when collapsed without aria-live', () => {
    const snapshot = {
      opening: NAJDORF,
      ply: 10,
      exact: true,
      standardStart: true,
      currentPly: 10,
      pending: false,
      wikibooks: null,
    };
    const expanded = renderAnalysisOpeningPanel({ snapshot, collapsed: false });
    expect(expanded).toContain('B90');
    expect(expanded).toContain('Sicilian Defense: Najdorf Variation');
    expect(expanded).toContain('aria-expanded="true"');
    expect(expanded).toContain('aria-controls="anOpeningBody"');
    expect(expanded).not.toContain('aria-live');
    expect(expanded).toContain('In opening book');
    expect(expanded).not.toContain('id="anOpeningBody" hidden');

    const collapsed = renderAnalysisOpeningPanel({ snapshot, collapsed: true });
    expect(collapsed).toContain('B90');
    expect(collapsed).toContain('Sicilian Defense: Najdorf Variation');
    expect(collapsed).toContain('aria-expanded="false"');
    expect(collapsed).toContain('id="anOpeningBody" hidden');
  });

  it('renders clean neutral copy for starting position, custom FEN miss, and left book from FEN', () => {
    const start = renderAnalysisOpeningPanel({
      snapshot: { opening: null, ply: null, exact: false, standardStart: true, currentPly: 0, pending: false, wikibooks: null },
      collapsed: false,
    });
    expect(start).toContain('Starting position');
    expect(start).toContain('Play a move or load a line to identify the opening.');

    const fenMiss = renderAnalysisOpeningPanel({
      snapshot: { opening: null, ply: null, exact: false, standardStart: false, currentPly: 0, pending: false, wikibooks: null },
      collapsed: false,
    });
    expect(fenMiss).toContain('No named opening');
    expect(fenMiss).toContain('does not match a named opening');

    const fenLeft = renderAnalysisOpeningPanel({
      snapshot: { opening: BARNES, ply: 0, exact: false, standardStart: false, currentPly: 2, pending: false, wikibooks: null },
      collapsed: false,
    });
    expect(fenLeft).toContain('Left the opening book');
    expect(fenLeft).not.toContain('ply 0');
  });

  it('marks Wikibooks excerpts as English with attribution, translates surrounding labels, and rejects unsafe URLs', () => {
    const baseSnapshot = {
      opening: NAJDORF,
      ply: 10,
      exact: true,
      standardStart: true,
      currentPly: 10,
      pending: false,
      wikibooks: {
        text: 'Invented English fixture excerpt about 5...a6.',
        page_url: 'https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5',
        license: 'CC BY-SA 4.0',
        license_url: 'https://creativecommons.org/licenses/by-sa/4.0/',
      },
    };

    setLanguage('de');
    const deHtml = renderAnalysisOpeningPanel({ snapshot: baseSnapshot, collapsed: false });
    expect(deHtml).toContain('lang="en"');
    expect(deHtml).toContain('Invented English fixture excerpt about 5...a6.');
    expect(deHtml).toContain('Quelle (Englisch):');
    expect(deHtml).toContain('CC BY-SA 4.0');
    expect(deHtml).toContain('target="_blank" rel="noopener noreferrer"');

    setLanguage('es');
    const esHtml = renderAnalysisOpeningPanel({ snapshot: baseSnapshot, collapsed: false });
    expect(esHtml).toContain('lang="en"');
    expect(esHtml).toContain('Fuente (inglés):');

    // Hostile URL is rejected and falls back cleanly to OpenPly's own description
    setLanguage('en');
    const unsafeHtml = renderAnalysisOpeningPanel({
      snapshot: {
        ...baseSnapshot,
        wikibooks: {
          ...baseSnapshot.wikibooks,
          page_url: 'javascript:alert(1)',
        },
      },
      collapsed: false,
    });
    expect(unsafeHtml).not.toContain('javascript:');
    expect(unsafeHtml).not.toContain('an-opening-source');
    expect(unsafeHtml).toContain('Najdorf');
  });
});
