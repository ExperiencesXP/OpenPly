import { describe, expect, it } from 'vitest';
import type { Puzzle } from '../data/puzzleTypes';
import { playPuzzleMove, puzzleDests, puzzleHint, retryPuzzle, showPuzzleSolution, startPuzzle } from './puzzles';

export function puzzle(overrides: Partial<Puzzle> = {}): Puzzle {
  return {
    id: 'test', fen: '6k1/5ppp/8/8/8/8/8/RR4K1 w - - 0 1', moves: ['a1a8'], convention: 'solver-first',
    rating: 1500, rating_deviation: 80, popularity: 90, plays: 10, themes: ['mateIn1', 'backRankMate'],
    game_url: null, opening_tags: [], source: 'lichess_starter', origin: null, accepted_moves: [], daily_date: null,
    ...overrides,
  };
}

describe('puzzle solving', () => {
  const multiMove = puzzle({
    fen: '4k3/8/8/8/8/8/4P3/4K3 w - - 0 1',
    moves: ['e2e3', 'e8d8', 'e3e4'],
    convention: 'solver-first',
  });

  it('counts a complete two-move solution as one attempt', () => {
    const middle = playPuzzleMove(startPuzzle(multiMove), 'e2e3');
    expect(middle.status).toBe('active');
    expect(middle.attempts).toBe(1);

    const solved = playPuzzleMove(middle, 'e3e4');
    expect(solved.status).toBe('solved');
    expect(solved.attempts).toBe(1);
    expect(solved.message).toBe('Solved in 1 attempt.');
  });

  it('counts a mistake later in the line and a successful retry as two attempts', () => {
    const middle = playPuzzleMove(startPuzzle(multiMove), 'e2e3');
    const failed = playPuzzleMove(middle, 'e1f1');
    expect(failed.status).toBe('failed');
    expect(failed.attempts).toBe(1);

    const retried = playPuzzleMove(retryPuzzle(failed), 'e2e3');
    const solved = playPuzzleMove(retried, 'e3e4');
    expect(solved.status).toBe('solved');
    expect(solved.attempts).toBe(2);
    expect(solved.message).toBe('Solved in 2 attempts.');
  });

  it('plays the opponent setup before the solver and orients to the side to move', () => {
    const state = startPuzzle(puzzle({
      fen: '4k3/8/8/8/8/8/4P3/4K3 w - - 0 1', moves: ['e2e3', 'e8d8', 'e3e4'], convention: 'opponent-first',
    }));
    expect(state.startFen).toBe('4k3/8/8/8/8/4P3/8/4K3 b - - 0 1');
    expect(state.fen).toContain(' b ');
    expect(state.setupMove).toEqual({ from: 'e2', to: 'e3' });
    expect(state.orientation).toBe('black');
    expect(puzzleDests(state.fen)?.color).toBe('b');
  });

  it('accepts the correct move and marks a legal wrong move red without moving the board', () => {
    const started = startPuzzle(puzzle());
    const solved = playPuzzleMove(started, 'a1a8');
    expect(solved.status).toBe('solved');
    expect(solved.feedback).toBe('correct');
    expect(solved.played.map((move) => move.uci)).toEqual(['a1a8']);

    const failed = playPuzzleMove(started, 'a1a2');
    expect(failed.status).toBe('failed');
    expect(failed.feedback).toBe('wrong');
    expect(failed.fen).toBe(started.fen);
    expect(retryPuzzle(failed).status).toBe('active');
  });

  it('accepts any mate in one, not only the PV move', () => {
    const solved = playPuzzleMove(startPuzzle(puzzle()), 'b1b8');
    expect(solved.status).toBe('solved');
    expect(solved.message).toContain('Solved');
  });

  it('requires and applies a promotion piece', () => {
    const started = startPuzzle(puzzle({ fen: '4k3/P7/8/8/8/8/8/4K3 w - - 0 1', moves: ['a7a8q'] }));
    expect(playPuzzleMove(started, 'a7a8').status).toBe('failed');
    const promoted = playPuzzleMove(started, 'a7a8q');
    expect(promoted.status).toBe('solved');
    expect(promoted.fen.split(' ')[0]).toContain('Q');
  });

  it('shows a piece hint then the move, and can reveal the whole solution', () => {
    const started = startPuzzle(puzzle());
    expect(puzzleHint(started).hint).toBe('piece');
    expect(puzzleHint(puzzleHint(started)).hint).toBe('move');
    const revealed = showPuzzleSolution(started);
    expect(revealed.status).toBe('revealed');
    expect(revealed.fen).toContain('R');
  });
});
