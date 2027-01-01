import { afterEach, describe, expect, it } from 'vitest';
import type { Opening } from '../data/types';
import type { AnalysisOpeningSnapshot } from '../logic/analysisOpening';
import type { TranslationView } from '../logic/openingTranslator';
import { setLanguage } from '../i18n';
import { openingAtPly, openingDescription } from '../logic/opening';
import { analysisOpeningBody, analysisOpeningFrame, renderOpeningHeader } from './openingHeader';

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
    // The empty line keeps the box's height in the wide review.
    expect(start).toContain('<p class="opening-description"></p>');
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

describe('the analysis opening panel', () => {
  const NAMED: AnalysisOpeningSnapshot = {
    opening: NAJDORF, ply: 10, moves: [], exact: true, standardStart: true, currentPly: 10, pending: false, wikibooks: null,
  };
  const UNNAMED: AnalysisOpeningSnapshot = { ...NAMED, opening: null, ply: null, exact: false };

  it('keeps the name in the disclosure button, outside the part that collapses', () => {
    const frame = analysisOpeningFrame();
    const button = /<button.*?<\/button>/s.exec(frame)![0];
    expect(button).toContain('an-opening-name');
    expect(button).toContain('aria-controls="anOpeningBody"');
    expect(frame).not.toContain('aria-live');
  });

  it('describes the opening and says when the line has left the book', () => {
    expect(analysisOpeningBody(NAMED)).toContain('Najdorf');
    expect(analysisOpeningBody(NAMED)).toContain('In opening book');
    expect(analysisOpeningBody({ ...NAMED, exact: false, currentPly: 14 })).toContain('Book ended after ply 10');
    const fromFen = analysisOpeningBody({ ...NAMED, ply: 0, exact: false, standardStart: false });
    expect(fromFen).toContain('Left the opening book');
    expect(fromFen).not.toContain('ply 0');
  });

  it('has a neutral text for the start, a FEN without an opening and an unknown line', () => {
    expect(analysisOpeningBody({ ...UNNAMED, currentPly: 0 })).toContain('Play a move or load a line');
    expect(analysisOpeningBody({ ...UNNAMED, currentPly: 0, standardStart: false })).toContain('This position does not match');
    expect(analysisOpeningBody({ ...UNNAMED, currentPly: 2 })).toContain('No named opening matches this line');
  });

  it('credits a Wikibooks excerpt, marks it as English and escapes it', () => {
    const wikibooks = {
      text: 'Invented <b>fixture</b> excerpt.',
      page_url: 'https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5',
      license: 'CC BY-SA 4.0',
      license_url: 'https://creativecommons.org/licenses/by-sa/4.0/',
    };
    for (const [language, label] of [['en', 'Excerpt from'], ['es', 'Extracto en inglés de'], ['de', 'Englischer Auszug aus']] as const) {
      setLanguage(language);
      const html = analysisOpeningBody({ ...NAMED, wikibooks });
      expect(html).toContain('<p class="opening-description" lang="en">Invented &lt;b&gt;fixture&lt;/b&gt; excerpt.</p>');
      expect(html).toContain(label);
      expect(html).toContain(`href="${wikibooks.page_url}"`);
      expect(html).toContain(`href="${wikibooks.license_url}"`);
    }
    setLanguage('en');
    const hostile = analysisOpeningBody({ ...NAMED, wikibooks: { ...wikibooks, page_url: 'javascript:alert(1)' } });
    expect(hostile).not.toContain('javascript:');
    expect(hostile).not.toContain('Invented');
    expect(hostile).toContain('Najdorf');
  });

  describe('translations', () => {
    const wikibooks = {
      text: 'Invented English text.',
      page_url: 'https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5',
      license: 'CC BY-SA 4.0',
      license_url: 'https://creativecommons.org/licenses/by-sa/4.0/',
    };
    const named = { ...NAMED, wikibooks };
    const idle: TranslationView = { target: { model: 'tiny', language: 'Deutsch', typed: false }, busy: false, error: null, translation: null, original: false };
    const translation = { text: 'Erfundener <img src=x onerror=y> Text.', model: '<b>tiny</b>', source: wikibooks.text };
    const actions = (html: string) => [...html.matchAll(/data-translation="(\w+)"/g)].map((m) => m[1]);

    it('shows a button only beside a Wikibooks text that can be translated', () => {
      expect(actions(analysisOpeningBody(named, null))).toEqual([]);
      expect(actions(analysisOpeningBody(NAMED, idle))).toEqual([]);
      expect(actions(analysisOpeningBody(named, idle))).toEqual(['translate']);
      expect(actions(analysisOpeningBody(named, { ...idle, busy: true }))).toEqual(['cancel']);
    });

    it('labels a translation as made by a machine, with its model, source and licence, as plain text', () => {
      for (const [language, label] of [['en', 'Machine translated with'], ['es', 'Traducción automática con'], ['de', 'Maschinell übersetzt mit']] as const) {
        setLanguage(language);
        const html = analysisOpeningBody(named, { ...idle, translation });
        expect(html).toContain(`${label} &lt;b&gt;tiny&lt;/b&gt;`);
        expect(html).toContain('<p class="opening-description" dir="auto">Erfundener &lt;img src=x onerror=y&gt; Text.</p>');
        expect(html).toContain(wikibooks.page_url);
        expect(html).toContain(wikibooks.license_url);
        expect(actions(html)).toEqual(['toggle', 'translate']);
      }
      const back = analysisOpeningBody(named, { ...idle, translation, original: true });
      expect(back).toContain('lang="en">Invented English text.');
      expect(back).not.toContain('Maschinell');
    });

    it('names the target language, and does not pass a typed one off as the interface language', () => {
      setLanguage('en');
      const target = { model: 'tiny', language: '<i>العربية', typed: true };
      expect(analysisOpeningBody(named, { ...idle, target })).toContain('>Translate into \u2068&lt;i&gt;العربية\u2069</button>');
      expect(analysisOpeningBody(named, { ...idle, target, translation })).toContain('<p class="opening-description" lang="" dir="auto">');
      setLanguage('de');
      expect(analysisOpeningBody(named, idle)).toContain('>Übersetzen (\u2068Deutsch\u2069)</button>');
    });

    it('keeps the English text beside an error', () => {
      const html = analysisOpeningBody(named, { ...idle, error: 'Broken <b>.' });
      expect(html).toContain('role="alert">Broken &lt;b&gt;.');
      expect(html).toContain('lang="en">Invented English text.');
      expect(actions(html)).toEqual(['translate']);
    });
  });
});
