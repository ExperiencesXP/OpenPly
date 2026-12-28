import { describe, expect, it, vi } from 'vitest';
import type {
  AppSource,
  ConversionChallenge,
  PracticeLesson,
  TablebaseResponse,
} from '../data/appTypes';
import type { PositionEvaluation } from '../data/types';
import { PracticeSession } from './practice';

const FEN = '8/8/8/8/8/5k2/8/R5K1 w - - 0 1';
const LESSON: PracticeLesson = {
  id: 'king-rook-mate',
  category: 'basic_mates',
  title: 'King and rook mate',
  fen: FEN,
  goal: { kind: 'win' },
  lesson: 'Shrink the box.',
  success_check: 'Checkmate Black.',
};

function tablebase(): TablebaseResponse {
  const move = (uci: string, san: string, category: string, dtm: number | null) => ({
    uci,
    san,
    category,
    dtm,
    dtz: dtm,
    checkmate: false,
  });
  return {
    category: 'win',
    dtm: 25,
    dtz: 25,
    checkmate: false,
    stalemate: false,
    insufficient_material: false,
    moves: [move('a1e1', 'Re1', 'loss', -24), move('a1a2', 'Ra2', 'draw', 0)],
  };
}

function source(): AppSource {
  const initial = tablebase();
  const defence: TablebaseResponse = {
    ...initial,
    category: 'loss',
    dtm: -24,
    dtz: -24,
    moves: [{ uci: 'f3g3', san: 'Kg3', category: 'win', dtm: 24, dtz: 24, checkmate: false }],
  };
  return {
    practiceTablebase: vi.fn(async (fen: string) => fen === FEN ? initial : defence),
    practiceBestDefence: vi.fn(async (before: TablebaseResponse) => before.moves[0] ?? null),
    practiceJudge: vi.fn(async (before: TablebaseResponse, uci: string) => {
      const played = before.moves.find((move) => move.uci === uci)!;
      return {
        uci,
        san: played.san,
        keeps_result: played.category === 'loss',
        best_uci: 'a1e1',
        best_san: 'Re1',
        drawing_move: played.category === 'draw' ? played.san : null,
        dtm_cost: 0,
        dtz_cost: 0,
        feedback: played.category === 'draw' ? 'Ra2 throws away the win. Re1 keeps it.' : 'Re1 keeps the win.',
      };
    }),
    practiceChooseMove: vi.fn(async () => ({ uci: 'e7e5', probabilities: [1] })),
    analysePosition: vi.fn(async (fen: string): Promise<PositionEvaluation> => ({
      fen,
      depth: 12,
      lines: [{ uci: fen === FEN ? 'a1e1' : 'e2e4', score: { kind: 'cp', value: 20 }, pv: [], depth: 12, nodes: null }],
    })),
    practiceFinish: vi.fn(async () => ({ game_id: 'practice:1', accuracy: 91.2, mistakes: [], analysis: null as never })),
  } as unknown as AppSource;
}

describe('PracticeSession', () => {
  it('plays a correct tablebase move and the longest defence', async () => {
    const backend = source();
    const session = new PracticeSession(backend, { lesson: LESSON, exact: true });
    await session.start();
    const judgement = await session.play('a1e1');
    expect(judgement?.keeps_result).toBe(true);
    expect(session.moves).toHaveLength(1);
    expect(session.awaitingOpponent).toBe(true);
    await session.respond();
    expect(session.moves.map((move) => move.uci)).toEqual(['a1e1', 'f3g3']);
    expect(session.awaitingOpponent).toBe(false);
    expect(session.judging).toBe('exact');
  });

  it('keeps a result-changing move visible instead of pretending success', async () => {
    const session = new PracticeSession(source(), { lesson: LESSON, exact: true });
    await session.start();
    const judgement = await session.play('a1a2');
    expect(judgement?.keeps_result).toBe(false);
    expect(session.resultKept).toBe(false);
    expect(session.feedback).toContain('throws away the win');
    expect(session.succeeded).toBe(false);
  });

  it('takes back the opponent reply and the users last move', async () => {
    const session = new PracticeSession(source(), { lesson: LESSON, exact: true });
    await session.start();
    await session.play('a1e1');
    await session.respond();
    session.takeback();
    expect(session.moves).toHaveLength(0);
    expect(session.fen).toBe(FEN);
    expect(session.awaitingOpponent).toBe(false);
  });

  it('shows a best-move arrow on request without playing the hint', async () => {
    const session = new PracticeSession(source(), { lesson: LESSON, exact: true });
    await session.start();
    await session.hint();
    expect(session.hintArrow).toEqual({ orig: 'a1', dest: 'e1' });
    expect(session.moves).toHaveLength(0);
    session.flip();
    expect(session.orientation).toBe('b');
  });

  it('falls back to the shared engine if tablebase becomes unavailable mid-lesson', async () => {
    const backend = source();
    const fetch = backend.practiceTablebase;
    backend.practiceTablebase = vi.fn(async (fen: string) => {
      if (fen === FEN) return fetch(fen);
      throw new Error('offline');
    });
    backend.practiceChooseMove = vi.fn(async () => ({ uci: 'f3g3', probabilities: [1] }));
    const session = new PracticeSession(backend, { lesson: LESSON, exact: true });
    await session.start();
    await session.play('a1e1');
    await session.respond();
    expect(session.judging).toBe('approximate');
    expect(session.feedback).toContain('approximate');
    expect(session.moves.map((move) => move.uci)).toEqual(['a1e1', 'f3g3']);
  });

  it('labels engine judging approximate and returns a mini review', async () => {
    const session = new PracticeSession(source(), { fen: FEN, userColor: 'w', rating: 1_200 });
    await session.start();
    expect(session.judging).toBe('approximate');
    expect(session.feedback).toContain('approximate');
    await session.hint();
    expect(session.hintArrow).toEqual({ orig: 'a1', dest: 'e1' });
    await session.play('a1e1');
    const review = await session.finish();
    expect(review.accuracy).toBe(91.2);
    expect(session.review).toBe(review);
  });

  it('plays the move when the engine fails after the clock was charged', async () => {
    const backend = source();
    backend.analysePosition = vi.fn(async () => { throw new Error('engine stopped'); });
    let now = 0;
    const session = new PracticeSession(backend, {
      clockNow: () => now,
      conversionChallenge: {
        fen: FEN, user_color: 'w', white_clock_ms: 60_000, black_clock_ms: 60_000, increment_ms: 0, eval_before: '+5',
      } as unknown as ConversionChallenge,
    });
    await session.start();
    now = 5_000;
    await session.play('a1e1');
    expect(session.moves).toMatchObject([{ uci: 'a1e1', clock_ms: 55_000, think_ms: 5_000 }]);
    expect(session.awaitingOpponent).toBe(true);
    expect(session.feedback).toBe('Re1 played.');
  });

  it('leaves the opponent\'s first move on the board when there is nothing to take back', async () => {
    const backend = source();
    backend.practiceChooseMove = vi.fn(async () => ({ uci: 'e2e4', probabilities: [1] }));
    const session = new PracticeSession(backend, { userColor: 'b' });
    await session.start();
    await session.respond();
    session.takeback();
    expect(session.moves.map((move) => move.uci)).toEqual(['e2e4']);
    expect(session.turn).toBe('b');
    await session.play('e7e5');
    session.takeback();
    expect(session.moves.map((move) => move.uci)).toEqual(['e2e4']);
    expect(session.turn).toBe('b');
  });
});
