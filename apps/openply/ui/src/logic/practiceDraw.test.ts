import { describe, expect, it, vi } from 'vitest';
import type { AppSource, PracticeLesson, PracticeMoveJudgement, TablebaseResponse } from '../data/appTypes';
import { HELD_DRAW_MOVES, PracticeSession, type PracticeSessionOptions } from './practice';

/** White holds with king and rook; both sides can shuffle without a capture or a pawn move. */
const FEN = '4k2r/8/8/8/8/8/8/R3K3 w - - 0 1';
const lesson = (kind: 'draw' | 'win'): PracticeLesson => ({
  id: 'test', category: 'rook_endings', title: 'Test', fen: FEN, goal: { kind }, lesson: '', success_check: '',
});

/** `replies` are Black's moves in order. Exact judging answers `keeps` for each move of White. */
function setup(replies: string[], options: PracticeSessionOptions, keeps: (uci: string) => boolean = () => true) {
  const next = () => replies.shift() ?? null;
  const source = {
    analysePosition: vi.fn(async (fen: string) => ({ fen, depth: 12, lines: [] })),
    practiceTablebase: vi.fn(async () => ({ category: 'draw', moves: [] }) as unknown as TablebaseResponse),
    practiceJudge: vi.fn(async (_: unknown, uci: string) => ({ uci, keeps_result: keeps(uci), feedback: '' }) as PracticeMoveJudgement),
    practiceBestDefence: vi.fn(async () => { const uci = next(); return uci ? { uci } : null; }),
    practiceChooseMove: vi.fn(async () => ({ uci: next(), probabilities: [1] })),
    practiceFinish: vi.fn(async () => ({ game_id: 'practice:1', accuracy: 90, mistakes: [], analysis: null })),
    practiceRecordLesson: vi.fn(async () => ({})),
  };
  const session = new PracticeSession(source as unknown as AppSource, options);
  return { source, session };
}

async function playAll(session: PracticeSession, moves: string[]): Promise<void> {
  for (const uci of moves) {
    await session.play(uci);
    if (session.awaitingOpponent) await session.respond();
  }
}

const SHUFFLE = ['a1b1', 'b1a1'];
const REPLIES = ['h8g8', 'g8h8'];
/** A walk of both rooks that repeats no position within ten moves. */
const WALK = ['a1a2', 'a2a3', 'a3a4', 'a4a5', 'a5a6', 'a6b6', 'b6b5', 'b5b4', 'b4b3', 'b3b2'];
const WALK_REPLIES = ['h8h7', 'h7g7', 'g7h7', 'h7g7', 'g7h7', 'h7g7', 'g7h7', 'h7g7', 'g7h7', 'h7g7'];

describe('claiming a draw', () => {
  it('offers threefold repetition, which the board alone does not notice, and never ends the game by itself', async () => {
    const { session, source } = setup([...REPLIES, ...REPLIES], { fen: FEN, userColor: 'w', rating: 1500 });
    await session.start();
    expect(session.drawClaim).toBeNull();
    await playAll(session, SHUFFLE);
    expect(session.drawClaim).toBeNull();
    expect(session.claimDraw()).toBe(false);
    await playAll(session, SHUFFLE);
    expect(session.drawClaim).toBe('threefold');
    expect(session.isGameOver).toBe(false);
    expect(session.result).toBe('*');
    expect(session.claimDraw()).toBe(true);
    expect(session.isGameOver).toBe(true);
    await session.finish();
    expect(source.practiceFinish).toHaveBeenCalledWith(expect.objectContaining({ result: '1/2-1/2' }), expect.anything());
    expect(session.drawClaim).toBeNull();
  });

  it('forgets repetitions that were taken back', async () => {
    const { session } = setup([...REPLIES, ...REPLIES], { fen: FEN, userColor: 'w', rating: 1500 });
    await session.start();
    await playAll(session, [...SHUFFLE, ...SHUFFLE]);
    session.takeback();
    expect(session.drawClaim).toBeNull();
  });

  it('ends the game at the fifth repetition', async () => {
    const { session } = setup([...REPLIES, ...REPLIES, ...REPLIES, ...REPLIES], { fen: FEN, userColor: 'w', rating: 1500 });
    await session.start();
    await playAll(session, [...SHUFFLE, ...SHUFFLE, ...SHUFFLE, ...SHUFFLE]);
    expect(session.isGameOver).toBe(true);
    expect(session.result).toBe('1/2-1/2');
  });

  it('offers the 50-move rule and ends the game at 75 moves', async () => {
    const at = (clock: number) => FEN.replace(' 0 1', ` ${clock} 80`);
    const early = setup(['h8g8'], { fen: at(97), userColor: 'w', rating: 1500 }).session;
    await early.start();
    await playAll(early, ['a1b1']);
    expect(early.drawClaim).toBeNull();
    const { session } = setup(['h8g8'], { fen: at(98), userColor: 'w', rating: 1500 });
    await session.start();
    await playAll(session, ['a1b1']);
    expect(session.drawClaim).toBe('fifty');
    expect(session.isGameOver).toBe(false);
    const late = setup(['h8g8'], { fen: at(148), userColor: 'w', rating: 1500 }).session;
    await late.start();
    await playAll(late, ['a1b1']);
    expect(late.isGameOver).toBe(true);
    expect(late.result).toBe('1/2-1/2');
  });

  it('lets the defender claim 50 moves where the lesson has to be won', async () => {
    const won = { ...lesson('win'), fen: FEN.replace(' 0 1', ' 98 80') };
    const { session, source } = setup(['h8g8'], { lesson: won, userColor: 'w' });
    await session.start();
    await playAll(session, ['a1b1']);
    expect(session.isGameOver).toBe(true);
    await session.finish();
    expect(source.practiceRecordLesson).toHaveBeenCalledWith('test', false, 2);
  });

  it('counts a repeated position as the goal of a drawn lesson without the tablebase', async () => {
    const { session, source } = setup([...REPLIES, ...REPLIES], { lesson: lesson('draw'), userColor: 'w' });
    await session.start();
    await playAll(session, [...SHUFFLE, ...SHUFFLE]);
    expect(session.heldDrawMovesLeft).toBeNull();
    session.claimDraw();
    await session.finish();
    expect(source.practiceRecordLesson).toHaveBeenCalledWith('test', true, 8);
  });
});

describe('claiming a drawn lesson that was held', () => {
  it('needs ten own moves that the tablebase confirmed', async () => {
    const { session, source } = setup([...WALK_REPLIES], { lesson: lesson('draw'), exact: true, userColor: 'w' });
    await session.start();
    expect(session.drawClaim).toBeNull();
    expect(session.heldDrawMovesLeft).toBe(HELD_DRAW_MOVES);
    await playAll(session, WALK.slice(0, 9));
    expect(session.heldDrawMovesLeft).toBe(1);
    expect(session.drawClaim).toBeNull();
    await playAll(session, WALK.slice(9));
    expect(session.drawClaim).toBe('held');
    session.claimDraw();
    await session.finish();
    expect(session.succeeded).toBe(true);
    expect(source.practiceRecordLesson).toHaveBeenCalledWith('test', true, 20);
  });

  it('is not offered after a move that lost the draw, and a draw by the rules does not hide that move', async () => {
    const lost = setup([...WALK_REPLIES], { lesson: lesson('draw'), exact: true, userColor: 'w' }, (uci) => uci !== 'a4a5').session;
    await lost.start();
    await playAll(lost, WALK);
    expect(lost.drawClaim).toBeNull();
    expect(lost.heldDrawMovesLeft).toBeNull();

    const { session } = setup([...REPLIES, ...REPLIES], { lesson: lesson('draw'), exact: true, userColor: 'w' }, (uci) => uci !== 'a1b1');
    await session.start();
    await playAll(session, [...SHUFFLE, ...SHUFFLE]);
    expect(session.claimDraw()).toBe(true);
    expect(session.succeeded).toBe(false);
  });

  it('is not offered when the tablebase stopped answering', async () => {
    const { session, source } = setup([...WALK_REPLIES], { lesson: lesson('draw'), exact: true, userColor: 'w' });
    await session.start();
    await playAll(session, WALK.slice(0, 9));
    source.practiceJudge.mockRejectedValueOnce(new Error('offline'));
    await playAll(session, WALK.slice(9));
    expect(session.judging).toBe('approximate');
    expect(session.drawClaim).toBeNull();
  });
});

describe('a Stockfish opponent whose strength the player set', () => {
  it('plays instead of Maia, is saved under its own name and never judges the player', async () => {
    const strengths = [
      { strength: { kind: 'elo', value: 2400 }, name: 'Stockfish 2400', rating: 2400 },
      { strength: { kind: 'skill', value: 7 }, name: 'Stockfish Skill Level 7', rating: null },
      { strength: { kind: 'full' }, name: 'Stockfish', rating: null },
    ] as const;
    for (const { strength, name, rating } of strengths) {
      const opponent = { strength, thinking: { kind: 'time_ms', value: 500 } } as const;
      const maia = { chooseMove: vi.fn() };
      const { session, source } = setup(['h8g8'], { fen: FEN, userColor: 'w', rating: 1500, opponent, maia: maia as never });
      await session.start();
      await playAll(session, ['a1b1']);
      expect(maia.chooseMove).not.toHaveBeenCalled();
      expect(source.practiceChooseMove).toHaveBeenCalledWith(expect.any(String), null, 1, opponent);
      await session.finish();
      // The only evaluation handed over is the full-strength one of the player's own move.
      expect(source.practiceFinish).toHaveBeenCalledWith(
        expect.objectContaining({ opponent_name: name, opponent_rating: rating }),
        [expect.objectContaining({ fen: FEN })],
      );
    }
  });
});
