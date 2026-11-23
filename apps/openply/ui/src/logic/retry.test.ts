import { describe, expect, it } from 'vitest';
import type { PlyPosition } from '../data/types';
import { evaluateRetry, needsPromotion, retryHint } from './retry';

const lines: PlyPosition['lines'] = [
  { uci: 'e7e8q', score: { kind: 'cp', value: 900 }, pv_san: [], pv: [] },
  { uci: 'a1a2', score: { kind: 'cp', value: 890 }, pv_san: [], pv: [] },
  { uci: 'h1h2', score: { kind: 'cp', value: 100 }, pv_san: [], pv: [] },
];

describe('evaluateRetry', () => {
  it('accepts the best move by full UCI', () => {
    expect(evaluateRetry('e7e8q', 'e7e8q', lines)).toBe('best');
  });
  it('rejects an under-promotion even though from/to match', () => {
    expect(evaluateRetry('e7e8n', 'e7e8q', lines)).toBe('wrong');
    expect(evaluateRetry('e7e8', 'e7e8q', lines)).toBe('wrong');
  });
  it('is case-insensitive on the UCI string', () => {
    expect(evaluateRetry('E7E8Q', 'e7e8q', lines)).toBe('best');
  });
  it('accepts an engine alternative within 0.02 EP of the best', () => {
    expect(evaluateRetry('a1a2', 'e7e8q', lines)).toBe('good');
  });
  it('rejects an alternative that is clearly worse', () => {
    expect(evaluateRetry('h1h2', 'e7e8q', lines)).toBe('wrong');
  });
  it('rejects a move that is not among the engine lines', () => {
    expect(evaluateRetry('b2b3', 'e7e8q', lines)).toBe('wrong');
  });
  it('handles a missing best move', () => {
    expect(evaluateRetry('b2b3', null, [])).toBe('wrong');
  });
});

describe('retryHint / needsPromotion', () => {
  it('hints the origin square of the best move', () => {
    expect(retryHint('g1f3')).toBe('g1');
    expect(retryHint(null)).toBeNull();
  });
  it('asks for a promotion only for a pawn reaching the last rank', () => {
    expect(needsPromotion('p', 'w', 'e8')).toBe(true);
    expect(needsPromotion('p', 'b', 'a1')).toBe(true);
    expect(needsPromotion('p', 'w', 'e7')).toBe(false);
    expect(needsPromotion('q', 'w', 'e8')).toBe(false);
  });
});
