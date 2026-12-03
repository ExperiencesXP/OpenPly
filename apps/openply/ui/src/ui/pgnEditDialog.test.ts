import { describe, expect, it } from 'vitest';
import { savedMessage } from './pgnEditDialog';

describe('savedMessage', () => {
  const base = { original_pgn: null };

  it('says nothing about the review when the analysis still holds', () => {
    expect(savedMessage({ ...base, analysis_invalidated: false })).toBe('PGN saved.');
  });

  it('reports a regrade when only clocks or ratings changed', () => {
    expect(savedMessage({ ...base, analysis_invalidated: false, analysis_regraded: true, preserved_plies: 40 }))
      .toBe('PGN saved. The review was regraded with the corrected details.');
  });

  it('names the unchanged moves that will not be searched again', () => {
    expect(savedMessage({ ...base, analysis_invalidated: true, preserved_plies: 45 }))
      .toBe('PGN saved. Analyse the game again to refresh its review; the unchanged first 22 moves are not searched again.');
    expect(savedMessage({ ...base, analysis_invalidated: true, preserved_plies: 3 }))
      .toBe('PGN saved. Analyse the game again to refresh its review; the unchanged first move is not searched again.');
  });

  it('falls back to the plain prompt when nothing was kept or the shell is older', () => {
    expect(savedMessage({ ...base, analysis_invalidated: true, preserved_plies: 1 }))
      .toBe('PGN saved. Analyse the game again to refresh its review.');
    expect(savedMessage({ ...base, analysis_invalidated: true }))
      .toBe('PGN saved. Analyse the game again to refresh its review.');
  });
});
