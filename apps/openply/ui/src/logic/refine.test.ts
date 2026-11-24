import { describe, expect, it } from 'vitest';
import type { GameAnalysis } from '../data/types';
import { analysisRev, analysisSummary, changedPlies, isNotAnalysed, needsRefinement, passLabel } from './refine';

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

  it('words the indicator for each state', () => {
    const stored = analysis(['best']);
    expect(analysisSummary({ status: 'running', pass: 1, depth: 18, index: 29, total: 60 }, stored)).toEqual({ text: 'Refining · pass 2 of 3 · depth 18 · 50%', busy: true, tone: 'busy', resumable: false });
    expect(analysisSummary({ status: 'queued', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Queued · pass 1 of 3', busy: true, tone: 'busy', resumable: false });
    expect(analysisSummary({ status: 'partial', pass: 1, depth: 18, total: 60 }, { status: 'complete', depth: 18 })).toEqual({ text: 'Refining · pass 2 of 3 · depth 18', busy: true, tone: 'busy', resumable: false });
    expect(analysisSummary(null, stored)).toEqual({ text: 'Depth 12 so far', busy: false, tone: 'idle', resumable: false });
    expect(analysisSummary(null, { status: 'complete', depth: 24 })).toEqual({ text: 'Complete · depth 24', busy: false, tone: 'done', resumable: false });
    expect(analysisSummary({ status: 'failed', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Analysis failed at depth 12', busy: false, tone: 'warn', resumable: true });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, stored)).toEqual({ text: 'Analysis stopped at depth 12', busy: false, tone: 'warn', resumable: true });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, { status: 'complete', depth: 18 })).toEqual({ text: 'Analysis stopped at depth 18', busy: false, tone: 'warn', resumable: true });
    expect(analysisSummary({ status: 'cancelled', pass: 0, depth: 0, total: 0 }, { status: 'complete', depth: 24 }).resumable).toBe(false);
    expect(analysisSummary(null, null).text).toBe('');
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
