import { describe, expect, it } from 'vitest';
import type { GameAnalysis } from '../data/types';
import { analysisRev, analysisSummary, changedPlies, isNotAnalysed, passLabel } from './refine';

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
    expect(analysisSummary({ status: 'running', pass: 1, depth: 18, index: 29, total: 60 }, stored)).toEqual({ text: 'Refining \u00b7 depth 18 \u00b7 50%', busy: true, tone: 'busy' });
    expect(analysisSummary({ status: 'queued', pass: 0, depth: 0, total: 0 }, stored).busy).toBe(true);
    expect(analysisSummary(null, stored)).toEqual({ text: 'Fast pass \u00b7 depth 12', busy: false, tone: 'idle' });
    expect(analysisSummary(null, { status: 'complete', depth: 24 })).toEqual({ text: 'Depth 24', busy: false, tone: 'done' });
    expect(analysisSummary({ status: 'failed', pass: 0, depth: 0, total: 0 }, stored).tone).toBe('warn');
    expect(analysisSummary(null, null).text).toBe('');
  });

  it('numbers passes out of three', () => {
    expect(passLabel({ pass: 0 })).toBe('1 of 3');
    expect(passLabel({ pass: 9 })).toBe('3 of 3');
  });
});
