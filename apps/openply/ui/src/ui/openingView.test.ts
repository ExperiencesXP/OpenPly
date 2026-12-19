import { describe, expect, it } from 'vitest';
import { openingHref, openingParents } from './openingView';

describe('opening profile header', () => {
  it('lists the broader openings a line sits under, broadest first', () => {
    expect(openingParents('Sicilian Defense')).toEqual([]);
    expect(openingParents('Sicilian Defense: Najdorf Variation')).toEqual(['Sicilian Defense']);
    expect(openingParents('Sicilian Defense: Najdorf Variation, English Attack, Anti-English')).toEqual([
      'Sicilian Defense', 'Sicilian Defense: Najdorf Variation', 'Sicilian Defense: Najdorf Variation, English Attack',
    ]);
    expect(openingHref("King's Pawn")).toBe("#/opening/King's%20Pawn");
  });
});
