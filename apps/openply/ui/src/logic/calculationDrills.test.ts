import { Chess } from 'chess.js';
import { describe, expect, it } from 'vitest';
import type { Puzzle } from '../data/puzzleTypes';
import type { Game, GameAnalysis, PositionEvaluation } from '../data/types';
import {
  CURATED_CALCULATION_DRILLS,
  drillFromPuzzle,
  mineCalculationDrillsFromGame,
  parseVariationTokens,
  scoreCalculationVariation,
  validateVariation,
} from './calculationDrills';

describe('calculationDrills', () => {
  it('ships curated tactical and strategic drills with 100% legal FENs and reference PVs', () => {
    expect(CURATED_CALCULATION_DRILLS.length).toBeGreaterThanOrEqual(6);
    expect(CURATED_CALCULATION_DRILLS.some((d) => d.category === 'tactical')).toBe(true);
    expect(CURATED_CALCULATION_DRILLS.some((d) => d.category === 'strategic')).toBe(true);

    for (const drill of CURATED_CALCULATION_DRILLS) {
      const chess = new Chess(drill.fen);
      expect(chess.turn()).toBe(drill.sideToMove);
      expect(drill.referencePvUci.length).toBeGreaterThanOrEqual(3);
      for (const san of drill.referencePvSan) {
        expect(chess.move(san)).not.toBeNull();
      }
    }
  });

  it('parses numbered SAN, unnumbered SAN, UCI, comments, and annotations cleanly', () => {
    expect(
      parseVariationTokens('1. Rxd8! Rxd8 {forced} 2. Qe8+ Rxe8 3. Rxe8# 1-0'),
    ).toEqual(['Rxd8', 'Rxd8', 'Qe8+', 'Rxe8', 'Rxe8#']);

    expect(parseVariationTokens('12... d5xc4 13. Bxc4 $1 b6')).toEqual(['d5xc4', 'Bxc4', 'b6']);
    expect(parseVariationTokens('d1d8, f8d8, e2e8')).toEqual(['d1d8', 'f8d8', 'e2e8']);
  });

  it('validates legal variations and stops cleanly at the first illegal ply', () => {
    const drill = CURATED_CALCULATION_DRILLS.find((d) => d.id === 'curated:calc-back-rank-deflection')!;
    const ok = validateVariation(drill.fen, '1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#');
    expect(ok.legalPlies).toBe(5);
    expect(ok.totalEnteredPlies).toBe(5);
    expect(ok.firstIllegalIndex).toBeNull();
    expect(ok.plies.every((p) => p.legal)).toBe(true);

    const bad = validateVariation(drill.fen, '1. Rxd8 Rxd8 2. Qh8 Rxe8 3. Rxe8#');
    expect(bad.legalPlies).toBe(2);
    expect(bad.firstIllegalIndex).toBe(2);
    expect(bad.firstIllegalMessage).toContain('Qh8');
    expect(bad.plies[2]?.legal).toBe(false);
    expect(bad.plies[3]?.skippedAfterIllegal).toBe(true);
    expect(bad.plies[4]?.skippedAfterIllegal).toBe(true);
  });

  it('scores a complete accurate variation with 100% legality, 0 loss, and full depth', async () => {
    const drill = CURATED_CALCULATION_DRILLS.find((d) => d.id === 'curated:calc-back-rank-deflection')!;
    const report = await scoreCalculationVariation(drill, '1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#');

    expect(report.legalityScore).toBe(100);
    expect(report.evalScore).toBeGreaterThanOrEqual(95);
    expect(report.depthScore).toBe(100);
    expect(report.overallScore).toBeGreaterThanOrEqual(95);
    expect(report.accuratePlies).toBe(5);
    expect(report.avgUserCpLoss).toBe(0);
    expect(report.engineReplay.length).toBe(5);
    expect(report.engineReplay.some((s) => s.engineDeviated)).toBe(false);
  });

  it('penalizes evaluation loss and detects engine deviation during replay', async () => {
    const drill = CURATED_CALCULATION_DRILLS.find((d) => d.id === 'curated:calc-pawn-breakthrough')!;
    // User plays a weak first move (h5h6?) and assumes Black replies passively (g7g6) while engine prefers g7xh6.
    const mockEval = async (fen: string): Promise<PositionEvaluation | null> => {
      const turn = fen.split(' ')[1];
      if (fen === drill.fen) {
        return {
          fen,
          depth: 14,
          lines: [{ uci: 'g5g6', depth: 14, nodes: null, score: { kind: 'cp', value: 600 }, pv: ['g5g6', 'f7g6', 'f5f6'] }],
        };
      }
      // After White plays h5h6, Black's best reply is g7h6 with equal/winning score for Black
      if (turn === 'b') {
        return {
          fen,
          depth: 14,
          lines: [{ uci: 'g7h6', depth: 14, nodes: null, score: { kind: 'cp', value: 150 }, pv: ['g7h6', 'g5g6'] }],
        };
      }
      return {
        fen,
        depth: 14,
        lines: [{ uci: 'g5g6', depth: 14, nodes: null, score: { kind: 'cp', value: -150 }, pv: ['g5g6'] }],
      };
    };

    const report = await scoreCalculationVariation(drill, '1. h6 g6 2. f6', mockEval);
    expect(report.usedExactEngine).toBe(true);
    expect(report.legalityScore).toBe(100);
    expect(report.avgUserCpLoss).toBeGreaterThan(200);
    expect(report.evalScore).toBeLessThan(70);

    // Engine replay should show Black deviating with gxh6 instead of user's assumed g6
    const engineStep = report.engineReplay[1];
    expect(engineStep?.actor).toBe('engine');
    expect(engineStep?.san).toBe('gxh6');
    expect(engineStep?.userPlannedSan).toBe('g6');
    expect(engineStep?.engineDeviated).toBe(true);
  });

  it('counts a move as accurate only when Review would grade it Good or better', async () => {
    const drill = CURATED_CALCULATION_DRILLS.find((d) => d.id === 'curated:calc-pawn-breakthrough')!;
    const score = (after: number) => scoreCalculationVariation(drill, '1. h6', async (fen) => ({
      fen, depth: 14, lines: [fen === drill.fen
        ? { uci: 'g5g6', depth: 14, nodes: null, score: { kind: 'cp', value: 50 }, pv: ['g5g6'] }
        : { uci: 'g7h6', depth: 14, nodes: null, score: { kind: 'cp', value: -after }, pv: ['g7h6'] }],
    }));
    const good = await score(30);
    expect([good.accuratePlies, good.plies[0]!.accurate]).toEqual([1, true]);
    // Seven tenths of a pawn from +0.5 is a Mistake in Review; it passed the old limit.
    const bad = await score(-20);
    expect([bad.accuratePlies, bad.plies[0]!.accurate]).toEqual([0, false]);
  });

  it('mines critical tactical and strategic drills from analysed user games', () => {
    const startFen = '3r1rk1/5ppp/8/8/8/8/4QPPP/3RR1K1 w - - 0 1';
    const chess = new Chess(startFen);
    const m1 = chess.move('Kf1')!;
    const fenAfter = chess.fen();

    const game: Game = {
      id: 'game-calc-1',
      platform: 'lichess',
      external_id: null,
      url: null,
      white: { name: 'Hero', rating: 1700, title: null },
      black: { name: 'Rival', rating: 1710, title: null },
      user_color: 'w',
      result: '0-1',
      termination: null,
      time_control: {
        raw: '300+0',
        initial_ms: 300_000,
        increment_ms: 0,
        delay_ms: 0,
        delay_kind: 'none',
        periods: [],
        daily_seconds_per_move: null,
        speed: 'blitz',
        speed_origin: 'platform',
      },
      rated: true,
      started_at: 1_700_000_000_000,
      initial_fen: startFen,
      moves: [
        {
          ply: 1,
          san: m1.san,
          uci: `${m1.from}${m1.to}`,
          fen_after: fenAfter,
          clock_ms: 250_000,
          think_ms: 5000,
        },
      ],
      opening: null,
    };

    const analysis: GameAnalysis = {
      game_id: game.id,
      grading: { white_rating: 1700, black_rating: 1710, rules_version: '1' },
      status: 'complete',
      depth: 16,
      plies: [
        {
          ply: 1,
          color: 'w',
          san: m1.san,
          uci: `${m1.from}${m1.to}`,
          phase: 'middlegame',
          score_before: { kind: 'mate', value: 3 },
          score_after: { kind: 'cp', value: 0 },
          ep_before: 1,
          ep_after: 0.5,
          ep_loss: 0.5,
          class: 'miss',
          overridden_band: null,
          turning_point: true,
          best_uci: 'd1d8',
          best_pv: ['d1d8', 'f8d8', 'e2e8', 'd8e8', 'e1e8'],
          ep_if_best: 1,
          think_ms: 5000,
          pressure: 'comfortable',
          motifs: ['back_rank'],
          blunder_cause: 'mate',
          move_accuracy: 10,
        },
      ],
      accuracy: {
        method: 'lichess',
        white: { overall: 50, opening: null, middlegame: 50, endgame: null },
        black: { overall: 90, opening: null, middlegame: 90, endgame: null },
      },
      alt_accuracy: {
        method: 'chess_com_style',
        white: { overall: 50, opening: null, middlegame: 50, endgame: null },
        black: { overall: 90, opening: null, middlegame: 90, endgame: null },
      },
      ratings: { white: 1700, black: 1710, method: 'elo' },
      phase_starts: [1, null],
      created_at: 1_700_000_000_000,
    };

    const drills = mineCalculationDrillsFromGame(game, analysis);
    expect(drills).toHaveLength(1);
    expect(drills[0]?.category).toBe('tactical');
    expect(drills[0]?.source).toBe('game');
    expect(drills[0]?.referencePvSan).toEqual(['Rxd8', 'Rxd8', 'Qe8+', 'Rxe8', 'Rxe8#']);
    expect(drills[0]?.origin?.gameId).toBe('game-calc-1');
  });

  it('converts opponent-first puzzles into solver-to-move calculation drills', () => {
    const puzzle: Puzzle = {
      id: 'puz-1',
      fen: '3r1rk1/5ppp/8/8/8/8/4QPPP/2R1R1K1 b - - 0 1',
      moves: ['f8e8', 'e2e8', 'd8e8', 'e1e8'],
      convention: 'opponent-first',
      rating: 1550,
      rating_deviation: 80,
      popularity: 95,
      plays: 500,
      themes: ['backRankMate', 'sacrifice'],
      game_url: null,
      opening_tags: [],
      source: 'lichess_starter',
      origin: null,
      accepted_moves: [],
      daily_date: null,
    };

    const drill = drillFromPuzzle(puzzle);
    expect(drill).not.toBeNull();
    expect(drill?.sideToMove).toBe('w');
    expect(drill?.referencePvSan).toEqual(['Qxe8+', 'Rxe8', 'Rxe8#']);
  });
});
