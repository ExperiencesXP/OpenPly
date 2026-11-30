import { describe, expect, it } from 'vitest';
import type { MoveClass, PlyAnalysis } from '../data/types';
import { thinkFact } from './thinkFacts';

/** White thinks (seconds) on odd plies; Black always takes 3 s. */
function game(whiteThinks: number[], classes: Record<number, MoveClass> = {}): PlyAnalysis[] {
  const plies: PlyAnalysis[] = [];
  whiteThinks.forEach((secs, i) => {
    const w = i * 2 + 1;
    plies.push({ ply: w, color: 'w', think_ms: secs * 1000, class: classes[w] ?? 'good' } as PlyAnalysis);
    plies.push({ ply: w + 1, color: 'b', think_ms: 3000, class: 'good' } as PlyAnalysis);
  });
  return plies;
}

describe('thinkFact', () => {
  it('names the side’s longest think', () => {
    const plies = game([4, 6, 30, 5, 7, 4]);
    expect(thinkFact(plies, 5)).toEqual({ kind: 'longest', text: 'White’s longest think of the game.' });
  });

  it('names one of the three longest thinks in a longer game', () => {
    const plies = game([4, 6, 30, 5, 7, 4, 25, 4, 5, 6, 4, 5]);
    expect(thinkFact(plies, 13)?.kind).toBe('top3');
  });

  it('calls an error rushed against the side’s own median', () => {
    const plies = game([8, 9, 10, 1, 8, 9], { 7: 'blunder' });
    expect(thinkFact(plies, 7)).toEqual({ kind: 'rushed', text: 'Much faster than White’s usual 8.5s a move.' });
  });

  it('does not call a good fast move rushed, nor a short game’s longest think', () => {
    expect(thinkFact(game([8, 9, 10, 1, 8, 9]), 7)).toBeNull();
    expect(thinkFact(game([1, 2, 3, 2, 1, 2]), 5)).toBeNull();
  });

  it('ignores book and forced moves and games without enough thinking moves', () => {
    const plies = game([30, 6, 5, 5, 7, 4], { 1: 'book' });
    expect(thinkFact(plies, 1)).toBeNull();
    expect(thinkFact(game([30, 6, 5]), 1)).toBeNull();
  });
});
