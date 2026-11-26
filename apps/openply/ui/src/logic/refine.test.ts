import { describe, expect, it } from 'vitest';
import type { GameAnalysis } from '../data/types';
import { analysisRev, analysisSummary, changedPlies, cloudMarkerAt, isNotAnalysed, needsContinuing, needsRefinement, passLabel, positionSourceAt } from './refine';

const analysis = (classes: string[], over: Partial<GameAnalysis> = {}): GameAnalysis =>
  ({ game_id: 'g', status: 'partial', depth: 12, created_at: 1, plies: classes.map((c, i) => ({ ply: i + 1, class: c })), ...over }) as unknown as GameAnalysis;

describe('refine helpers', () => {
  it('recognises the backend not-analysed error in any wrapper', () => {
    expect(isNotAnalysed(new Error('game chesscom:1 has not been analysed yet'))).toBe(true);
    expect(isNotAnalysed('game x has not been analysed yet')).toBe(true);
    expect(isNotAnalysed(new Error('game not found: x'))).toBe(false);
  });

  it('lists the plies whose class changed between passes', () => {
    const a = analysis(['best', 'good', 'blunder', 'mistake']);
    const b = analysis(['best', 'excellent', 'blunder', 'blunder'], { depth: 18 });
    expect(changedPlies(a, b)).toEqual([2, 4]);
    expect(changedPlies(a, a)).toEqual([]);
  });

  it('ignores another game and unequal lengths safely', () => {
    expect(changedPlies(analysis(['best']), analysis(['good'], { game_id: 'other' }))).toEqual([]);
    expect(changedPlies(analysis(['best', 'good']), analysis(['good']))).toEqual([1]);
  });

  it('gives a stored analysis a revision that moves with each pass', () => {
    expect(analysisRev(analysis(['best']))).not.toBe(analysisRev(analysis(['best'], { depth: 18 })));
    expect(analysisRev(null)).toBe('none');
  });

  it('identifies a cloud evaluation at the displayed ply', () => {
    const positions = [{ source: 'desktop' as const }, { source: 'cloud' as const }, {}];
    expect(positionSourceAt(positions, 2)).toBe('cloud');
    expect(positionSourceAt(positions, 1)).toBe('desktop');
    expect(positionSourceAt(positions, 3)).toBeNull();
    expect(positionSourceAt(positions, 0)).toBe('desktop');
    expect(positionSourceAt([], 1)).toBeNull();
  });

  it('labels cloud providers with their real per-position depth', () => {
    const positions = [
      { source: 'lichess' as const, depth: 60 },
      { source: 'cdb' as const, depth: 32 },
      { source: 'cloud' as const, depth: 44 },
      { source: 'desktop' as const, depth: 18 },
    ];
    expect(cloudMarkerAt(positions, 1)).toEqual({ active: true, label: 'Cloud d60 (Lichess)', title: 'Lichess cloud evaluation · real depth 60' });
    expect(cloudMarkerAt(positions, 2)).toEqual({ active: true, label: 'CDB d32', title: 'chessdb.cn evaluation · real depth 32' });
    expect(cloudMarkerAt(positions, 3)).toEqual({ active: true, label: 'Cloud d44', title: 'Cloud evaluation · real depth 44' });
    expect(cloudMarkerAt(positions, 4)).toEqual({ active: false, label: '', title: '' });
  });

  it('words the indicator for each state', () => {
    const stored = analysis(['best']);
    expect(analysisSummary({ status: 'running', pass: 1, depth: 18, index: 29, total: 60 }, stored)).toEqual({ text: 'Refining · pass 2 of 3 · depth 18 · 50%', busy: true, tone: 'busy', resumable: false, deepenTo: null });
    expect(analysisSummary({ status: 'queued', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Queued · pass 1 of 3', busy: true, tone: 'busy', resumable: false, deepenTo: null });
    expect(analysisSummary({ status: 'partial', pass: 0, passes: 2, depth: 12, total: 60 }, stored).text).toBe('Refining · pass 1 of 2 · depth 12');
    expect(analysisSummary({ status: 'partial', pass: 1, depth: 18, total: 60 }, { status: 'complete', depth: 18 })).toEqual({ text: 'Refining · pass 2 of 3 · depth 18', busy: true, tone: 'busy', resumable: false, deepenTo: null });
    expect(analysisSummary(null, stored)).toEqual({ text: 'Depth 12 so far', busy: false, tone: 'idle', resumable: false, deepenTo: 24 });
    expect(analysisSummary(null, { status: 'complete', depth: 18 })).toEqual({ text: 'Depth 18', busy: false, tone: 'idle', resumable: false, deepenTo: 24 });
    expect(analysisSummary(null, { status: 'complete', depth: 24 })).toEqual({ text: 'Complete · depth 24', busy: false, tone: 'done', resumable: false, deepenTo: null });
    expect(analysisSummary({ status: 'failed', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Analysis failed at depth 12', busy: false, tone: 'warn', resumable: true, deepenTo: 24 });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Analysis stopped at depth 12', busy: false, tone: 'warn', resumable: true, deepenTo: 24 });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, { status: 'complete', depth: 18 })).toEqual({ text: 'Analysis stopped at depth 18', busy: false, tone: 'warn', resumable: true, deepenTo: 24 });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, { status: 'complete', depth: 24 }).resumable).toBe(false);
    expect(analysisSummary(null, null).text).toBe('');
  });

  it('offers deepen below the configured maximum and continues a stopped run only to the chosen depth', () => {
    const stored = { status: 'complete', depth: 18 } as const;
    expect(analysisSummary(null, stored, 24).deepenTo).toBe(24);
    expect(analysisSummary(null, stored, 18).deepenTo).toBeNull();
    expect(analysisSummary(null, stored, 30).deepenTo).toBe(30);
    // Setting is Deep (18): a run stopped at 18 has nothing left to continue, but can still deepen.
    const stopped = analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, stored, 24, 18);
    expect(stopped.resumable).toBe(false);
    expect(stopped.deepenTo).toBe(24);
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, { status: 'partial', depth: 12 }, 24, 18).resumable).toBe(true);
    // Busy: no deepen button while a run is in flight.
    expect(analysisSummary({ status: 'running', pass: 2, depth: 24, index: 1, total: 60 }, stored, 24).deepenTo).toBeNull();
  });

  it('carries on by itself only an unfinished analysis that is below the chosen depth', () => {
    expect(needsContinuing({ status: 'partial', depth: 12 }, 18)).toBe(true);
    expect(needsContinuing({ status: 'partial', depth: 12 }, 12)).toBe(false);
    expect(needsContinuing({ status: 'complete', depth: 18 }, 24)).toBe(false);
    expect(needsContinuing(null, 24)).toBe(false);
  });

  it('refines below the configured maximum without restarting a maximum-depth review', () => {
    expect(needsRefinement({ status: 'complete', depth: 18 }, 24)).toBe(true);
    expect(needsRefinement({ status: 'partial', depth: 12 }, 24)).toBe(true);
    expect(needsRefinement({ status: 'complete', depth: 24 }, 24)).toBe(false);
    expect(needsRefinement({ status: 'complete', depth: 30 }, 24)).toBe(false);
    expect(needsRefinement({ status: 'complete', depth: 18 }, 18)).toBe(false);
    expect(needsRefinement(null, 24)).toBe(false);
  });

  it('numbers passes out of three', () => {
    expect(passLabel({ pass: 0 })).toBe('1 of 3');
    expect(passLabel({ pass: 9 })).toBe('3 of 3');
  });
});
