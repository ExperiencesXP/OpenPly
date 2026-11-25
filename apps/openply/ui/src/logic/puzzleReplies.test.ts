import { describe, expect, it } from 'vitest';
import type { Puzzle } from '../data/puzzleTypes';
import { playPuzzleMove, startPuzzle } from './puzzles';
import { puzzle } from './puzzles.test';

describe('solver-first replies', () => {
  it('uses the first stored reply after the first solver move', () => {
    const gamePuzzle: Puzzle = puzzle({
      fen: '4k3/8/8/8/8/8/4P3/4K3 w - - 0 1',
      moves: ['e2e3', 'e8d8', 'e3e4', 'd8c7'],
      convention: 'solver-first',
    });
    const first = playPuzzleMove(startPuzzle(gamePuzzle), 'e2e3');
    expect(first.status).toBe('active');
    expect(first.fen).toBe('3k4/8/8/8/8/4P3/8/4K3 w - - 1 2');
    const second = playPuzzleMove(first, 'e3e4');
    expect(second.status).toBe('solved');
  });
});
