import { describe, expect, it } from 'vitest';
import type { Score } from '../data/types';
import { reviewGrade } from './clockTrainer';
import { shed } from './materialGrade';

// The cases of openply-analysis/material.rs. White: Ke1, Qd1, Nc3. Black: Ke8, Qd8, d5, e6.
const FEN = '3qk3/8/4p3/3p4/8/2N5/8/3QK3 w - - 0 1';
const TRADE = '3qk3/8/8/8/8/8/8/3QK3 w - - 0 1';
const cp = (value: number): Score => ({ kind: 'cp', value });

describe('materialGrade', () => {
  it('measures lost material as Review does', () => {
    expect(shed(FEN, ['c3d5', 'e6d5', 'e1e2', 'e8e7'])).toBe(2);
    expect(shed(FEN, ['c3d5', 'e6d5', 'd1d5'])).toBe(1);
    expect(shed(TRADE, ['d1d8', 'e8d8', 'e1e2'])).toBe(0);
    expect(shed(FEN, ['e1f1', 'e8f8', 'f1e1', 'f8e8', 'c3b1', 'd8a5', 'd1d2', 'a5d2'])).toBe(0);
    expect(shed(FEN, ['d1d2', 'd8a5', 'e1e2', 'a5c3', 'e2e1', 'c3d2', 'e1d2'])).toBe(3);
    expect(shed(FEN, ['c3d5'])).toBeNull();
    expect(shed(FEN, ['c3d5', 'a1a1'])).toBeNull();
  });

  it('calls a piece thrown away in a lost position a Mistake', () => {
    const lines = { fen: FEN, uci: 'c3d5', bestPv: ['e1f1', 'e8f8'], replyPv: ['e6d5', 'e1e2', 'e8e7'] };
    const [before, after] = [cp(-900), cp(-1100)];
    expect(reviewGrade(before, after, null)).toBe('excellent');
    expect(reviewGrade(before, after, null, lines)).toBe('mistake');
    // Not for beginners, a small drop, or when the best line costs as much.
    expect(reviewGrade(before, after, 900, lines)).not.toBe('mistake');
    expect(reviewGrade(before, cp(-930), null, lines)).toBe('excellent');
    expect(reviewGrade(before, after, null, { ...lines, bestPv: ['c3d5', 'e6d5', 'e1e2'] })).toBe('excellent');
  });

  it('calls a collapse that keeps the material a Mistake, not a Blunder', () => {
    const lines = { fen: FEN, uci: 'e1f1', bestPv: ['e1e2'], replyPv: ['e8f8', 'f1e1'] };
    expect(reviewGrade(cp(50), cp(-300), null)).toBe('blunder');
    expect(reviewGrade(cp(50), cp(-300), null, lines)).toBe('mistake');
    expect(reviewGrade(cp(50), cp(-300), null, { ...lines, uci: 'c3d5', replyPv: ['e6d5', 'e1e2', 'e8e7'] })).toBe('blunder');
  });
});
