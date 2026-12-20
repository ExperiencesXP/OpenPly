import { describe, expect, it } from 'vitest';
import type { RegradeSummary } from '../logic/gradingUpdate';
import { gradingSummaryLines } from './gradingUpdate';

describe('gradingSummaryLines', () => {
  it('reports duration, every class delta, and games that were not updated', () => {
    const summary: RegradeSummary = {
      updated: 4,
      skipped: 2,
      failed: 1,
      changedPlies: 5,
      elapsedMs: 1400,
      brilliantDelta: 2,
      classDeltas: { brilliant: 2, good: -2, great: 1 },
    };
    const text = gradingSummaryLines(summary).join(' · ');
    expect(text).toContain('Updated 4 games in 1.4s');
    expect(text).toContain('2 more Brilliant moves');
    expect(text).toContain('+1 Great');
    expect(text).toContain('-2 Good');
    expect(text).toContain('5 moves changed class');
    expect(text).toContain('2 games need new engine analysis');
    expect(text).toContain('1 game could not be updated');
  });
});
