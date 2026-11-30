import { describe, expect, it } from 'vitest';
import type { Opening } from '../data/types';
import { openingAtPly, openingDescription } from '../logic/opening';
import { renderOpeningHeader } from './openingHeader';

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
    expect(openingDescription(null)).toContain('outside the embedded opening book');
  });

  it('renders the name, ECO, description and explorer affordance in loaded and empty states', () => {
    const loaded = renderOpeningHeader({ history: [null, BARNES, null], ply: 1, explorerOpen: false });
    expect(loaded).toContain('Barnes Opening');
    expect(loaded).toContain('A00');
    expect(loaded).toContain('data-action="toggleOpeningExplorer"');
    const afterBook = renderOpeningHeader({ history: [null, BARNES, null], ply: 2, explorerOpen: false });
    expect(afterBook).toContain('Book ended after ply 1');
    const empty = renderOpeningHeader({ history: [null, null], ply: 1, explorerOpen: false });
    expect(empty).toContain('Opening not named');
    expect(empty).toContain('data-action="toggleOpeningExplorer"');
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
    expect(origin).not.toContain('Opening not named');
  });
});
