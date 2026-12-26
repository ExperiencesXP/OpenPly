import { describe, expect, it, vi } from 'vitest';
import type { AppSource, ConversionChallenge, PracticeCoachFeedback, PracticeMiniReview } from '../data/appTypes';
import type { Game, GameAnalysis, ReviewBundle } from '../data/types';
import { MaiaClient } from '../maia/client';
import { createMockMaiaPolicy } from '../maia/codec';
import {
  conversionChallengeFromBundle,
  extractConversionChallenges,
  gradeConversionAttempt,
} from './conversionChallenge';
import { PracticeSession } from './practice';
import { PracticeClock } from './practiceClock';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

function stubSource(overrides: Partial<AppSource> = {}): AppSource {
  return {
    kind: 'preview',
    practiceLessons: vi.fn(async () => []),
    practiceOverview: vi.fn(async () => ({ progress: [], categories: [], current_streak: 0 })),
    practiceTablebase: vi.fn(async () => { throw new Error('offline'); }),
    practiceJudge: vi.fn(async () => { throw new Error('offline'); }),
    practiceBestDefence: vi.fn(async () => null),
    practiceTablebaseEnabled: vi.fn(async () => false),
    practiceSetTablebase: vi.fn(async (v) => v),
    practiceRecordLesson: vi.fn(async () => ({
      lesson_id: '', attempts: 1, completions: 1, best_result: null,
      current_streak: 1, best_streak: 1, last_played_at: 0, last_completed_at: 0,
    })),
    practiceMineRepertoire: vi.fn(async () => { throw new Error('unused'); }),
    practiceImportRepertoire: vi.fn(async () => { throw new Error('unused'); }),
    practiceRepertoires: vi.fn(async () => []),
    practiceOpeningStats: vi.fn(async () => []),
    practiceReviewMove: vi.fn(async () => ({ due_at: 0, interval_days: 1, ease: 2.5, repetitions: 1, lapses: 0 })),
    practiceDueReviews: vi.fn(async () => []),
    practiceChooseMove: vi.fn(async () => ({ uci: 'e7e5', probabilities: [1] })),
    practiceFromGame: vi.fn(async () => { throw new Error('unused'); }),
    practiceFinish: vi.fn(async (input) => ({
      game_id: `practice:test:${input.started_at}`,
      accuracy: 92.5,
      mistakes: [],
      analysis: {
        game_id: `practice:test:${input.started_at}`,
        plies: [],
      } as unknown as GameAnalysis,
    })),
    analysePosition: vi.fn(async (fen) => ({
      fen,
      depth: 12,
      lines: [{ uci: 'e2e4', score: { kind: 'cp', value: 20 }, pv: ['e2e4'], depth: 12, nodes: null }],
    })),
    ...overrides,
  } as unknown as AppSource;
}

describe('Play Coach sparring mode', () => {
  it('pauses on a blunder with a coach nudge, supports Show hint, Retry move, and Keep playing', async () => {
    let callCount = 0;
    const blunderFeedback: PracticeCoachFeedback = {
      class: 'blunder',
      is_nudge: true,
      ep_loss: 0.35,
      best_uci: 'e2e4',
      best_san: 'e4',
      note: {
        ply: 1,
        class: 'blunder',
        headline: [{ kind: 'text', text: 'f3 is a blunder.' }],
        why: [{ kind: 'text', text: 'It weakens the e1-h4 diagonal.' }],
        better: [{ kind: 'text', text: 'Play ' }, { kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' to control the center.' }],
        time: [],
        deeper: [],
        arrows: [{ from: 'e2', to: 'e4', color: 'green' }],
        buttons: [],
        retry_available: true,
      },
      before_eval: { fen: START, depth: 12, lines: [{ uci: 'e2e4', score: { kind: 'cp', value: 25 }, pv: ['e2e4'], depth: 12, nodes: null }] },
      after_eval: { fen: 'rnbqkbnr/pppppppp/8/8/8/5P2/PPPPP1PP/RNBQKBNR b KQkq - 0 1', depth: 12, lines: [{ uci: 'e7e5', score: { kind: 'cp', value: 150 }, pv: ['e7e5'], depth: 12, nodes: null }] },
    };
    const goodFeedback: PracticeCoachFeedback = {
      class: 'best',
      is_nudge: false,
      ep_loss: 0,
      best_uci: 'e2e4',
      best_san: 'e4',
      note: null,
      before_eval: blunderFeedback.before_eval,
      after_eval: { fen: 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1', depth: 12, lines: [{ uci: 'e7e5', score: { kind: 'cp', value: -20 }, pv: ['e7e5'], depth: 12, nodes: null }] },
    };
    const source = stubSource({
      practiceCoachMove: vi.fn(async () => {
        callCount += 1;
        return callCount === 1 ? blunderFeedback : goodFeedback;
      }),
    });

    const session = new PracticeSession(source, { fen: START, userColor: 'w', rating: 1500, coachMode: true });
    await session.start();

    // 1. User blunders with f2f3 -> Play Coach pauses before opponent responds.
    await session.play('f2f3');
    expect(session.coachNudge).not.toBeNull();
    expect(session.coachNudge?.class).toBe('blunder');
    expect(session.coachNudge?.whyText).toContain('e1-h4');
    expect(session.awaitingOpponent).toBe(false);

    // 2. Show hint draws arrow and reveals hint text.
    session.revealCoachHint();
    expect(session.coachNudge?.hintShown).toBe(true);
    expect(session.hintArrow).toEqual({ orig: 'e2', dest: 'e4' });
    expect(session.coachNudge?.hintText).toContain('e4');

    // 3. Retry move restores start position and lets user play e2e4 cleanly.
    session.retryCoachMove();
    expect(session.coachNudge).toBeNull();
    expect(session.fen).toBe(START);
    expect(session.moves.length).toBe(0);

    await session.play('e2e4');
    expect(session.coachNudge).toBeNull();
    expect(session.awaitingOpponent).toBe(true);

    // 4. Keep playing dismisses a nudge and lets opponent respond.
    callCount = 0;
    const session2 = new PracticeSession(source, { fen: START, userColor: 'w', rating: 1500, coachMode: true });
    await session2.start();
    await session2.play('f2f3');
    expect(session2.coachNudge).not.toBeNull();
    session2.dismissCoachNudge();
    expect(session2.coachNudge).toBeNull();
    expect(session2.awaitingOpponent).toBe(true);
    await session2.respond();
    expect(session2.moves.length).toBe(2);
  });
});

describe('Maia opponent in PracticeSession', () => {
  it('uses local Maia policy when installed and falls back to Stockfish otherwise', async () => {
    const source = stubSource();
    const maia = new MaiaClient({ store: null, policy: createMockMaiaPolicy({ e2e4: 8 }) });
    const session = new PracticeSession(source, {
      fen: START,
      userColor: 'w',
      rating: 1400,
      maia,
      useMaia: true,
      seed: 42,
    });
    await session.start();
    await session.play('e2e4');
    const reply = await session.respond();
    // Black mirrors e2e4 -> e7e5.
    expect(reply).toBe('e7e5');
    expect(session.lastOpponentSource).toBe('mock_policy');
    expect(source.practiceChooseMove).not.toHaveBeenCalled();

    // Without Maia, uses zero-download Stockfish fallback.
    const fallbackSession = new PracticeSession(source, { fen: START, userColor: 'w', rating: 1400, maia: null });
    await fallbackSession.start();
    await fallbackSession.play('e2e4');
    await fallbackSession.respond();
    expect(fallbackSession.lastOpponentSource).toBe('engine_fallback');
    expect(source.practiceChooseMove).toHaveBeenCalledTimes(1);
  });
});

describe('Clock-Restored Conversion Challenge', () => {
  it('extracts +3.0 missed wins with exact pre-ply White/Black clocks and increment', () => {
    const game: Game = {
      id: 'lichess:conv1',
      platform: 'lichess',
      external_id: null,
      url: null,
      white: { name: 'Hero', rating: 1700, title: null },
      black: { name: 'Rival', rating: 1680, title: null },
      user_color: 'w',
      result: '1/2-1/2',
      termination: 'draw',
      time_control: {
        raw: '180+2',
        initial_ms: 180_000,
        increment_ms: 2_000,
        delay_ms: 0,
        delay_kind: 'none',
        periods: [],
        daily_seconds_per_move: null,
        speed: 'blitz',
        speed_origin: 'derived',
      },
      rated: true,
      started_at: 1_700_000_000_000,
      initial_fen: START,
      moves: [
        { ply: 1, san: 'e4', uci: 'e2e4', fen_after: '', clock_ms: 176_000, think_ms: 4_000 },
        { ply: 2, san: 'e5', uci: 'e7e5', fen_after: '', clock_ms: 174_000, think_ms: 6_000 },
        { ply: 3, san: 'Nf3', uci: 'g1f3', fen_after: '', clock_ms: 34_000, think_ms: 144_000 },
        { ply: 4, san: 'Nc6', uci: 'b8c6', fen_after: '', clock_ms: 61_000, think_ms: 115_000 },
        { ply: 5, san: 'Bc4', uci: 'f1c4', fen_after: '', clock_ms: 28_000, think_ms: 8_000 },
      ],
      opening: null,
      tags: [],
      favourite: false,
    };

    const analysis = {
      game_id: game.id,
      plies: [
        // Below +3.0 -> excluded from archive conversion challenges.
        { ply: 3, color: 'w', san: 'Nf3', uci: 'g1f3', score_before: { kind: 'cp', value: 240 }, score_after: { kind: 'cp', value: 0 }, ep_before: 0.78, ep_after: 0.48, best_uci: 'd2d4' },
        // +4.1 thrown away -> included! Pre-ply clocks are White 34_000, Black 61_000.
        { ply: 5, color: 'w', san: 'Bc4', uci: 'f1c4', score_before: { kind: 'cp', value: 410 }, score_after: { kind: 'cp', value: -10 }, ep_before: 0.89, ep_after: 0.47, best_uci: 'f1b5' },
      ],
    } as unknown as GameAnalysis;

    const list = extractConversionChallenges(game, analysis, true);
    expect(list).toHaveLength(1);
    const ch = list[0]!;
    expect(ch.ply).toBe(5);
    expect(ch.white_clock_ms).toBe(34_000);
    expect(ch.black_clock_ms).toBe(61_000);
    expect(ch.increment_ms).toBe(2_000);
    expect(ch.opponent_rating).toBe(1680);
    expect(ch.eval_before).toBe('+4.1');
    expect(ch.origin.ply).toBe(4);

    // Direct launch from Summary bundle also restores exact clocks.
    const bundle = {
      game,
      analysis,
      positions: [
        { ply: 1, fen_before: START, fen_after: '' },
        { ply: 2, fen_before: '', fen_after: '' },
        { ply: 3, fen_before: '', fen_after: '' },
        { ply: 4, fen_before: '', fen_after: '' },
        { ply: 5, fen_before: ch.fen, fen_after: '' },
      ],
    } as unknown as ReviewBundle;
    const fromBundle = conversionChallengeFromBundle(bundle, 5);
    expect(fromBundle?.white_clock_ms).toBe(34_000);
    expect(fromBundle?.black_clock_ms).toBe(61_000);
    expect(fromBundle?.increment_ms).toBe(2_000);
  });

  it('tracks real clock pressure with Fischer increment, detects flags, and auto-grades', async () => {
    let fakeNow = 1000;
    const clock = new PracticeClock({
      whiteMs: 10_000,
      blackMs: 15_000,
      incrementMs: 2_000,
      active: 'w',
      now: () => fakeNow,
    });
    clock.start('w');
    fakeNow += 3_000;
    const m1 = clock.commitMove('w');
    expect(m1.flagged).toBe(false);
    expect(m1.thinkMs).toBe(3_000);
    expect(m1.remainingMs).toBe(9_000); // 10_000 - 3_000 + 2_000

    fakeNow += 16_000;
    const snap = clock.tick();
    expect(snap.flagged).toBe('b');
    expect(snap.blackMs).toBe(0);

    // Mate-in-1 conversion challenge auto-grades as converted with remaining clock preserved.
    let sessionNow = 5_000;
    const challenge: ConversionChallenge = {
      id: 'lichess:m1:45',
      game_id: 'lichess:m1',
      ply: 45,
      fen: '7k/8/5KQ1/8/8/8/8/8 w - - 0 40',
      user_color: 'w',
      played_san: 'Qg5',
      best_uci: 'g6g7',
      eval_before: 'M1',
      eval_after: '0.0',
      cp_before: 100_000,
      white_clock_ms: 12_000,
      black_clock_ms: 25_000,
      increment_ms: 2_000,
      time_control_raw: '180+2',
      opponent_rating: 1650,
      label: 'Hero vs Rival',
      started_at: 1_700_000_000_000,
      recovered: false,
      origin: { game_id: 'lichess:m1', ply: 44, label: 'Hero vs Rival' },
    };
    const slow = new PracticeSession(stubSource(), {
      conversionChallenge: { ...challenge, fen: START },
      clockNow: () => sessionNow,
    });
    await slow.start();
    const move = slow.play('e2e4');
    sessionNow += 30_000;
    expect(slow.tickClock()?.flagged).toBeNull();
    await move;
    const reply = slow.respond();
    sessionNow += 30_000;
    await reply;
    expect(slow.moves[1]?.clock_ms).toBe(27_000);
    sessionNow += 500;
    expect(slow.tickClock()?.whiteMs).toBe(13_500);

    const source = stubSource();
    const session = new PracticeSession(source, {
      conversionChallenge: challenge,
      clockNow: () => sessionNow,
    });
    await session.start();
    sessionNow += 2_500;
    await session.play('g6g7'); // Qg7#
    expect(session.isGameOver).toBe(true);
    expect(session.moves[0]?.clock_ms).toBe(11_500); // 12_000 - 2_500 + 2_000
    expect(session.moves[0]?.think_ms).toBe(2_500);
    await Promise.all([session.finish(), session.finish()]);
    expect(source.practiceFinish).toHaveBeenCalledTimes(1);
    expect(session.conversionGrade?.outcome).toBe('converted');
    expect(session.conversionGrade?.converted).toBe(true);
    expect(session.conversionGrade?.timeRemainingMs).toBe(11_500);

    // Flagging grades as flagged.
    const flaggedGrade = gradeConversionAttempt({
      userColor: 'w',
      result: '0-1',
      flaggedColor: 'w',
      finalUserClockMs: 0,
      miniReview: { game_id: 'x', accuracy: 70, mistakes: [], analysis: { plies: [] } as never } as PracticeMiniReview,
      userMovesPlayed: 3,
    });
    expect(flaggedGrade.outcome).toBe('flagged');
    expect(flaggedGrade.converted).toBe(false);
  });
});
