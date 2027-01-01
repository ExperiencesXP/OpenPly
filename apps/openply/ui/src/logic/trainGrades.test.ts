import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppSource, PracticeCoachFeedback } from '../data/appTypes';
import type { Puzzle } from '../data/puzzleTypes';
import type { MoveClass } from '../data/types';
import { PracticeSession } from './practice';
import { nearMiss, pieceHint, playPuzzleMove, startPuzzle, withGrade } from './puzzles';
import { gradeTrainMove, isNearMiss, nearMissMessage } from './trainGrades';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const graded = (cls: MoveClass) => ({ practiceCoachMove: vi.fn(async () => ({ class: cls }) as PracticeCoachFeedback) });
const puzzle = {
  id: 'p', fen: START, moves: ['e2e4', 'e7e5', 'g1f3'], accepted_moves: [], convention: 'solver-first', rating: 1500, themes: [], source: 'lichess_starter',
} as unknown as Puzzle;

afterEach(() => vi.useRealTimers());

describe('move grades in Train', () => {
  it('asks the engine for the side that moved and survives every kind of failure', async () => {
    const source = graded('excellent');
    expect(await gradeTrainMove(source, START, 'd2d4')).toBe('excellent');
    expect(source.practiceCoachMove).toHaveBeenCalledWith({ fenBefore: START, uci: 'd2d4', userColor: 'w', beforeEval: null });
    expect(await gradeTrainMove({}, START, 'd2d4')).toBeNull();
    expect(await gradeTrainMove({ practiceCoachMove: async () => { throw new Error('no engine'); } }, START, 'd2d4')).toBeNull();
    vi.useFakeTimers();
    const stuck = gradeTrainMove({ practiceCoachMove: () => new Promise(() => {}) }, START, 'd2d4');
    await vi.advanceTimersByTimeAsync(5000);
    expect(await stuck).toBeNull();
  });

  it('calls only moves about as strong as the answer a near miss', () => {
    const near = (['brilliant', 'great', 'best', 'excellent', 'good', 'inaccuracy', 'miss', 'mistake', 'blunder'] as const).filter(isNearMiss);
    expect(near).toEqual(['brilliant', 'great', 'best', 'excellent']);
    expect(isNearMiss(null)).toBe(false);
    expect(nearMissMessage(START, 'd2d4', 'excellent')).toBe('d4 is a strong move (Excellent), but not the one we are looking for. Try again.');
  });

  it('leaves the puzzle open after a near miss and puts the grade on a real one', () => {
    const state = startPuzzle(puzzle);
    const failed = playPuzzleMove(state, 'a2a3');
    expect(withGrade(failed, 'inaccuracy').played.at(-1)?.cls).toBe('inaccuracy');
    expect(withGrade(failed, null)).toBe(failed);
    const open = nearMiss(state, 'nearly');
    expect(open).toMatchObject({ status: 'active', index: 0, attempts: 0, played: [], message: 'nearly' });
    expect(playPuzzleMove(open, 'e2e4')).toMatchObject({ status: 'active', index: 1 });
  });

  it('gives one hint per move that names the piece and not the move', () => {
    const state = pieceHint(startPuzzle(puzzle));
    expect(state).toMatchObject({ hint: 'piece', moveShown: false });
    expect(state.message).toContain('e2');
    expect(state.message).not.toContain('e4');
    expect(pieceHint(state)).toBe(state);
    expect(playPuzzleMove(state, 'e2e4').hint).toBeNull();
  });

  it('keeps the badge on a practice move only while its piece stands there', async () => {
    const source = { ...graded('great'), practiceChooseMove: async () => ({ uci: 'd7d5' }) } as unknown as AppSource;
    const session = new PracticeSession(source, { fen: START, userColor: 'w', rating: 1200 });
    await session.start();
    await session.play('e2e4');
    await session.gradeLastMove();
    expect(session.badge).toMatchObject({ uci: 'e2e4', cls: 'great' });
    await session.respond();
    expect(session.badge).toMatchObject({ uci: 'e2e4' });
    await session.play('e4d5');
    expect(session.badge).toBeNull();
    session.takeback();
    expect(session.badge).toBeNull();
  });
});
