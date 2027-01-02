import { Chess } from 'chess.js';
import { classPoints, lossBand } from './grading';
import { describe, expect, it } from 'vitest';
import type { Game, GameAnalysis, MoveRecord, PlyAnalysis, PositionEvaluation } from '../data/types';
import {
  budgetPresetsForDrill,
  computeIdealBudgetRange,
  CURATED_CLOCK_DRILLS,
  mineClockDrillsFromGame,
  pressureForClock,
  scoreClockDecision,
  scoreTimeAllocation,
} from './clockTrainer';

describe('clockTrainer', () => {
  it('gives full credit to a mating underpromotion even when the engine chose a queen', async () => {
    const drill = {
      ...CURATED_CLOCK_DRILLS[0]!,
      fen: '8/8/8/8/8/5k2/1p5P/7K b - - 0 1',
      sideToMove: 'b' as const,
      bestUci: 'b2b1q',
      bestSan: 'b1=Q#',
      bestPvUci: ['b2b1q'],
      scoreBefore: { kind: 'mate' as const, value: 1 },
    };
    const report = await scoreClockDecision(drill, 'b2b1r', 1000);
    expect(report.chosenMoveSan).toBe('b1=R#');
    expect(report).toMatchObject({ moveQualityScore: 100, moveLabel: 'Best', cpLoss: 0, epLoss: 0 });
  });

  it('ships playable clock lines with the right distance to checkmate', () => {
    for (const drill of CURATED_CLOCK_DRILLS) {
      const board = new Chess(drill.fen);
      for (const uci of drill.bestPvUci) board.move(uci);
      if (board.isCheckmate()) {
        expect(drill.scoreBefore).toEqual({ kind: 'mate', value: Math.ceil(drill.bestPvUci.length / 2) });
      }
    }
  });

  it('ships curated drills covering time trouble, excessive thinks, and impulsive moves with legal moves', () => {
    expect(CURATED_CLOCK_DRILLS.length).toBeGreaterThanOrEqual(6);
    const categories = new Set(CURATED_CLOCK_DRILLS.map((d) => d.category));
    expect(categories).toEqual(new Set(['time_trouble', 'excessive_think', 'impulsive']));

    for (const drill of CURATED_CLOCK_DRILLS) {
      const c1 = new Chess(drill.fen);
      expect(c1.turn()).toBe(drill.sideToMove);
      expect(
        c1.move({
          from: drill.originalMoveUci.slice(0, 2),
          to: drill.originalMoveUci.slice(2, 4),
          promotion: drill.originalMoveUci[4] as 'q' | 'r' | 'b' | 'n' | undefined,
        }),
      ).not.toBeNull();

      const c2 = new Chess(drill.fen);
      expect(
        c2.move({
          from: drill.bestUci.slice(0, 2),
          to: drill.bestUci.slice(2, 4),
          promotion: drill.bestUci[4] as 'q' | 'r' | 'b' | 'n' | undefined,
        }),
      ).not.toBeNull();

      const presets = budgetPresetsForDrill(drill);
      expect(presets).toHaveLength(4);
      for (const preset of presets) {
        expect(preset.ms).toBeGreaterThan(0);
        expect(preset.ms).toBeLessThan(drill.userClockBeforeMs);
      }
    }
  });

  it('classifies clock pressure bands matching OpenPly thresholds', () => {
    expect(pressureForClock(2_500, 180_000, 0)).toBe('forced');
    expect(pressureForClock(9_500, 180_000, 0)).toBe('scramble');
    expect(pressureForClock(14_000, 180_000, 2_000)).toBe('scramble');
    expect(pressureForClock(45_000, 300_000, 0)).toBe('low');
    expect(pressureForClock(250_000, 300_000, 0)).toBe('comfortable');
    // Three even-pace budgets of 90+30, as in Rust.
    expect(pressureForClock(490_000, 5_400_000, 30_000)).toBe('moderate');
    expect(pressureForClock(490_500, 5_400_000, 30_000)).toBe('comfortable');
  });

  it('computes tighter ideal budget windows in time trouble than in comfortable critical positions', () => {
    const scrambleRange = computeIdealBudgetRange({
      clockBeforeMs: 12_000,
      incrementMs: 2_000,
      evenPaceBudgetMs: 5_000,
      criticality: 'critical',
      pressure: 'scramble',
    });
    const comfortableCritical = computeIdealBudgetRange({
      clockBeforeMs: 420_000,
      incrementMs: 0,
      evenPaceBudgetMs: 13_500,
      criticality: 'critical',
      pressure: 'comfortable',
    });
    const comfortableRoutine = computeIdealBudgetRange({
      clockBeforeMs: 420_000,
      incrementMs: 0,
      evenPaceBudgetMs: 13_500,
      criticality: 'routine',
      pressure: 'comfortable',
    });

    expect(scrambleRange[1]).toBeLessThan(6_000);
    expect(comfortableCritical[0]).toBeGreaterThan(comfortableRoutine[1]);
  });

  it('scores move quality alongside time allocation and applies increment to resulting clock', async () => {
    const drill = CURATED_CLOCK_DRILLS.find((d) => d.id === 'curated:clock-scramble-backrank')!;
    const idealMid = Math.round((drill.idealBudgetRangeMs[0] + drill.idealBudgetRangeMs[1]) / 2);

    const great = await scoreClockDecision(drill, drill.bestUci, idealMid);
    expect(great.moveQualityScore).toBe(100);
    expect(great.moveLabel).toBe('Best');
    expect(great.timeAllocationScore).toBe(100);
    expect(great.timeVerdict).toBe('well_paced');
    expect(great.combinedScore).toBe(100);
    expect(great.flagged).toBe(false);
    expect(great.resultingClockMs).toBe(drill.userClockBeforeMs - idealMid + drill.timeControl.incrementMs);

    // Flagging on the clock caps the combined score even if the move was best
    const flagged = await scoreClockDecision(drill, drill.bestUci, drill.userClockBeforeMs + 1_000);
    expect(flagged.flagged).toBe(true);
    expect(flagged.timeAllocationScore).toBe(0);
    expect(flagged.timeVerdict).toBe('flagged');
    expect(flagged.combinedScore).toBeLessThanOrEqual(20);
  });

  it('uses engine evaluation when provided to penalize weak moves and impulsive budgets', async () => {
    const drill = CURATED_CLOCK_DRILLS.find((d) => d.id === 'curated:clock-impulsive-tactic')!;
    const mockEval = async (fen: string): Promise<PositionEvaluation | null> => ({
      fen,
      depth: 14,
      lines: [{ uci: 'b2c2', depth: 14, nodes: null, score: { kind: 'cp', value: 120 }, pv: ['b2c2'] }],
    });

    const report = await scoreClockDecision(drill, 'e1d2', 1_500, mockEval);
    expect(report.usedExactEngine).toBe(true);
    expect(report.moveQualityScore).toBeLessThan(40);
    expect(report.timeVerdict).toBe('too_fast');
    expect(report.timeAllocationScore).toBeLessThan(70);
    expect(report.combinedScore).toBeLessThan(55);
  });

  it('grades a move as Review does, for the rating of the game', async () => {
    const curated = CURATED_CLOCK_DRILLS.find((d) => d.id === 'curated:clock-overthought-quiet-castle')!;
    const label = async (after: number, rating: number | null, uci = 'a2a3') => (await scoreClockDecision(
      { ...curated, rating }, uci, 5_000,
      async (fen) => ({ fen, depth: 14, lines: [{ uci: 'a7a6', depth: 14, nodes: null, score: { kind: 'cp', value: -after }, pv: ['a7a6'] }] }),
    )).moveLabel;
    for (const after of [25, 10, 0, -20, -60, -150]) {
      for (const rating of [null, 1200]) {
        const loss = classPoints({ kind: 'cp', value: 25 }, rating) - classPoints({ kind: 'cp', value: after }, rating);
        // No material is lost, so a big loss is a Mistake, not a Blunder.
        const band = lossBand(loss);
        expect((await label(after, rating)).toLowerCase(), `${after} at ${rating}`).toBe(after === 25 ? 'best' : band === 'blunder' ? 'mistake' : band);
      }
    }
    // The old bands called half a pawn "Good".
    expect(await label(-30, null)).toBe('Inaccuracy');
    // The move played in the game keeps its grade from the review.
    const played = { ...curated, originalMoveUci: 'a2a3', originalClass: 'mistake' as const };
    expect((await scoreClockDecision(played, 'a2a3', 5_000)).moveLabel).toBe('Mistake');
  });

  it('penalizes over-allocated time budgets', () => {
    const res = scoreTimeAllocation({
      chosenBudgetMs: 90_000,
      clockBeforeMs: 300_000,
      idealRangeMs: [2_000, 8_000],
      criticality: 'routine',
      pressure: 'comfortable',
    });
    expect(res.verdict).toBe('too_slow');
    expect(res.score).toBeLessThan(50);
  });

  it('mines time_trouble, excessive_think, and impulsive positions from an analysed game with clocks', () => {
    const chess = new Chess();
    const moves: MoveRecord[] = [];
    const plies: PlyAnalysis[] = [];

    const seq: {
      san: string;
      clockMs: number;
      thinkMs: number;
      cls: PlyAnalysis['class'];
      epLoss: number;
      pressure: PlyAnalysis['pressure'];
      bestUci?: string;
    }[] = [
      // Ply 1 (W): Excessive think (45s on move 1 book!)
      { san: 'e4', clockMs: 255_000, thinkMs: 45_000, cls: 'book', epLoss: 0, pressure: 'comfortable' },
      // Ply 2 (B)
      { san: 'e5', clockMs: 298_000, thinkMs: 2_000, cls: 'book', epLoss: 0, pressure: 'comfortable' },
      // Ply 3 (W): Impulsive blunder (1.2s with 4+ min left)
      { san: 'Qh5', clockMs: 253_800, thinkMs: 1_200, cls: 'blunder', epLoss: 0.25, pressure: 'comfortable', bestUci: 'g1f3' },
      // Ply 4 (B)
      { san: 'Nc6', clockMs: 295_000, thinkMs: 3_000, cls: 'best', epLoss: 0, pressure: 'comfortable' },
      // Ply 5 (W): Time trouble (clock dropped to 12s before move) -> simulate previous clock was 12s by updating ply 3 clock
      { san: 'Bc4', clockMs: 9_000, thinkMs: 3_000, cls: 'mistake', epLoss: 0.14, pressure: 'scramble', bestUci: 'g1f3' },
    ];

    for (let i = 0; i < seq.length; i++) {
      const step = seq[i]!;
      const color = chess.turn();
      const m = chess.move(step.san)!;
      const uci = `${m.from}${m.to}`;
      moves.push({
        ply: i + 1,
        san: m.san,
        uci,
        fen_after: chess.fen(),
        clock_ms: i === 2 ? 12_000 : step.clockMs, // set clock after ply 3 to 12s so ply 5 starts in time trouble!
        think_ms: step.thinkMs,
      });
      plies.push({
        ply: i + 1,
        color,
        san: m.san,
        uci,
        phase: 'opening',
        score_before: { kind: 'cp', value: 25 },
        score_after: { kind: 'cp', value: Math.round(25 - step.epLoss * 400) },
        ep_before: 0.53,
        ep_after: Math.max(0.05, 0.53 - step.epLoss),
        ep_loss: step.epLoss,
        class: step.cls,
        overridden_band: null,
        turning_point: step.epLoss >= 0.15,
        best_uci: step.bestUci ?? uci,
        best_pv: [step.bestUci ?? uci],
        ep_if_best: 0.53,
        think_ms: step.thinkMs,
        pressure: step.pressure,
        motifs: [],
        blunder_cause: null,
        move_accuracy: Math.max(10, 100 - step.epLoss * 200),
      });
    }

    const game: Game = {
      id: 'game-clock-1',
      platform: 'lichess',
      external_id: null,
      url: null,
      white: { name: 'Hero', rating: 1650, title: null },
      black: { name: 'Rival', rating: 1640, title: null },
      user_color: 'w',
      result: '0-1',
      termination: 'time',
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
      initial_fen: new Chess().fen(),
      moves,
      opening: null,
    };

    const analysis: GameAnalysis = {
      game_id: game.id,
      grading: { white_rating: 1650, black_rating: 1640, rules_version: '1' },
      status: 'complete',
      depth: 16,
      plies,
      accuracy: {
        method: 'lichess',
        white: { overall: 70, opening: 70, middlegame: null, endgame: null },
        black: { overall: 92, opening: 92, middlegame: null, endgame: null },
      },
      alt_accuracy: {
        method: 'chess_com_style',
        white: { overall: 70, opening: 70, middlegame: null, endgame: null },
        black: { overall: 92, opening: 92, middlegame: null, endgame: null },
      },
      ratings: { white: 1650, black: 1640, method: 'elo' },
      phase_starts: [null, null],
      created_at: 1_700_000_000_000,
    };

    const mined = mineClockDrillsFromGame(game, analysis);
    const categories = new Set(mined.map((d) => d.category));
    expect(categories.has('excessive_think')).toBe(true);
    expect(categories.has('impulsive')).toBe(true);
    expect(categories.has('time_trouble')).toBe(true);
    expect(mined.find((d) => d.category === 'time_trouble')?.userClockBeforeMs).toBe(12_000);
  });
});
