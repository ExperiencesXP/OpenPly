import { describe, expect, it } from 'vitest';
import type { Puzzle } from '../data/puzzleTypes';
import { parsePuzzleInput, playPuzzleMove, puzzleDests, puzzleHint, retryDecision, retryPuzzle, showPuzzleSolution, startPuzzle } from './puzzles';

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

  it('teaches the idea before the piece and move, and can reveal the whole solution', () => {
    const started = startPuzzle(puzzle());
    const idea = puzzleHint(started);
    expect(idea.hint).toBe('idea');
    expect(idea.message).toMatch(/mate in one/);
    const piece = puzzleHint(idea);
    expect(piece.hint).toBe('piece');
    expect(piece.message).toContain('rook on a1');
    const move = puzzleHint(piece);
    expect(move.hint).toBe('move');
    expect(move.message).toContain('Ra8#');
    expect(puzzleHint(move)).toBe(move);
    const revealed = showPuzzleSolution(started);
    expect(revealed.status).toBe('revealed');
    expect(revealed.fen).toContain('R');
  });

  it('keeps the missed position for review and retries only the last decision', () => {
    const middle = playPuzzleMove(puzzleHint(startPuzzle(multiMove)), 'e2e3');
    expect(middle.hint).toBeNull();
    expect(middle.played.map(step => step.cls)).toEqual(['best', null]);
    expect(middle.played[0]?.after).toContain(' b ');
    expect(middle.played[1]?.after).toEqual(middle.fen);
    const failed = playPuzzleMove(puzzleHint(middle), 'e1f1');
    expect(failed.played.at(-1)).toMatchObject({ cls: 'miss', san: 'Kf1' });
    expect(failed.played.at(-1)?.after).not.toEqual(failed.fen);
    expect(failed.hint).toBeNull();
    expect(puzzleHint(failed)).toBe(failed);
    const retry = retryDecision(failed);
    expect(retry.fen).toBe(middle.fen);
    expect(retry.played).toEqual(middle.played);
    expect(retry.index).toBe(1);
    expect(puzzleHint(puzzleHint(retry)).message).toContain('pawn on e3');
    const solved = playPuzzleMove(retry, 'e3e4');
    expect(solved.status).toBe('solved');
    expect(solved.attempts).toBe(2);
    expect(solved.played).toEqual(showPuzzleSolution(failed).played);
  });

  it('distinguishes accepted alternatives, mate and illegal submissions', () => {
    const state = startPuzzle(puzzle({ accepted_moves: ['a1a2'] }));
    expect(playPuzzleMove(state, 'a1a2').played[0]?.cls).toBe('good');
    expect(playPuzzleMove(state, 'b1b8').played[0]?.cls).toBe('best');
    expect(playPuzzleMove(state, 'a1b2').played).toHaveLength(0);
    expect(parsePuzzleInput(state.fen, '--')).toBeNull();
    expect(parsePuzzleInput(state.fen, 'Ra8#')).toBe('a1a8');
    expect(parsePuzzleInput(state.fen, 'a1a8')).toBe('a1a8');
    expect(parsePuzzleInput(state.fen, 'a1b2')).toBeNull();
  });

  it('accepts any immediate mate later in the line too', () => {
    const start = startPuzzle(puzzle({
      fen: '7k/5ppp/8/8/8/8/8/RR4K1 w - - 0 1', moves: ['g1f1', 'h8g8', 'a1a8'],
    }));
    const solved = playPuzzleMove(playPuzzleMove(start, 'g1f1'), 'b1b8');
    expect(solved.status).toBe('solved');
  });

  it('remembers that a hint showed a move until the next puzzle', () => {
    const piece = puzzleHint(puzzleHint(startPuzzle(multiMove)));
    expect(piece.moveShown).toBe(false);
    const shown = puzzleHint(piece);
    expect(shown.moveShown).toBe(true);
    const solved = playPuzzleMove(playPuzzleMove(shown, 'e2e3'), 'e3e4');
    expect(solved).toMatchObject({ status: 'solved', hint: null, moveShown: true });
    expect(retryPuzzle(shown).moveShown).toBe(true);
    expect(startPuzzle(multiMove).moveShown).toBe(false);
  });
});
