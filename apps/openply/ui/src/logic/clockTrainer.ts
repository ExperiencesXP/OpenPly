import type { TrainingResult } from '../data/trainingResults';
import { t as tr } from '../i18n';
import { Chess, type Move } from 'chess.js';
import type { AppSource } from '../data/appTypes';
import type { Color, Game, GameAnalysis, MoveClass, PositionEvaluation, Pressure, Score, Speed } from '../data/types';
import { clocksAtPly, describeTimeControl, evenPaceBudget, formatClock, formatThink, hasClockData } from './clock';
import { scoreToEp, toWhitePov } from './evalmath';
import { classPoints, tiesForBest } from './grading';
import { materialClass } from './materialGrade';
import { grade } from './mistakeDrills';

export type ClockDrillCategory = 'time_trouble' | 'excessive_think' | 'impulsive';
export type ClockDrillSourceKind = 'game' | 'curated';
export type PositionCriticality = 'routine' | 'moderate' | 'critical';
export type MoveQualityLabel = Capitalize<MoveClass>;
export type TimeVerdict = 'well_paced' | 'too_fast' | 'too_slow' | 'flagged';

export interface ClockDrillTimeControl {
  raw: string;
  initialMs: number;
  incrementMs: number;
  speed: Speed | null;
}

export interface ClockDrillOrigin {
  gameId: string;
  ply: number;
  opponent: string;
}

export interface ClockDrill {
  id: string;
  title: string;
  fen: string;
  lastMoveUci: string | null;
  sideToMove: Color;
  category: ClockDrillCategory;
  source: ClockDrillSourceKind;
  criticality: PositionCriticality;
  timeControl: ClockDrillTimeControl;
  userClockBeforeMs: number;
  opponentClockBeforeMs: number;
  evenPaceBudgetMs: number;
  pressure: Pressure;
  originalMoveSan: string;
  originalMoveUci: string;
  originalThinkMs: number;
  originalClass: MoveClass;
  originalEpLoss: number;
  bestUci: string;
  bestSan: string;
  bestPvUci: string[];
  /** Mover-POV score before the move. */
  scoreBefore: Score;
  /** The mover's rating as Review graded the game with it; absent in curated drills. */
  rating?: number | null;
  idealBudgetRangeMs: [number, number];
  contextNote: string;
  coachingHint: string;
  origin?: ClockDrillOrigin;
}

export interface BudgetPreset {
  id: 'quick' | 'normal' | 'deep' | 'critical';
  label: string;
  ms: number;
  description: string;
}

export interface ClockAttemptReport {
  drillId: string;
  chosenMoveUci: string;
  chosenMoveSan: string;
  chosenBudgetMs: number;
  resultingClockMs: number;
  flagged: boolean;
  moveQualityScore: number;
  moveLabel: MoveQualityLabel;
  cpLoss: number;
  epLoss: number;
  timeAllocationScore: number;
  timeVerdict: TimeVerdict;
  combinedScore: number;
  idealBudgetRangeMs: [number, number];
  usedExactEngine: boolean;
  moveFeedback: string;
  timeFeedback: string;
  comparisonNote: string;
}

export function moveQualityText(label: MoveQualityLabel): string {
  return tr(`class.${label.toLowerCase() as Lowercase<MoveQualityLabel>}`);
}

const ENGINE_DEPTH = 14;
const FORCED_MS = 3_000;
const LOW_MS = 60_000;
const SCRAMBLE_FLOOR_MS = 10_000;
const SCRAMBLE_CAP_MS = 15_000;

/** Mirror OpenPly's pressure bands from `crates/openply-analysis/src/clock.rs`. */
export function pressureForClock(clockMs: number, initialMs: number, incrementMs: number): Pressure {
  const scrambleMs = Math.max(SCRAMBLE_FLOOR_MS, Math.min(10 * incrementMs, SCRAMBLE_CAP_MS));
  if (clockMs <= FORCED_MS) return 'forced';
  if (clockMs <= scrambleMs) return 'scramble';
  if (clockMs <= LOW_MS) return 'low';
  const budget = (initialMs + 40 * incrementMs) / 40;
  if (budget > 0 && clockMs < 3 * budget) return 'moderate';
  return 'comfortable';
}

export function categoryLabel(category: ClockDrillCategory): string {
  if (category === 'time_trouble') return tr('training.clockTrainer.timeTrouble');
  if (category === 'excessive_think') return tr('training.clockTrainer.spentTooLong');
  return tr('training.clockTrainer.impulsiveMove');
}

export function criticalityLabel(criticality: PositionCriticality): string {
  if (criticality === 'critical') return tr('training.clockTrainer.criticalDecision');
  if (criticality === 'moderate') return tr('training.clockTrainer.activeMiddlegame');
  return tr('training.clockTrainer.routinePractical');
}

export function pressureLabel(pressure: Pressure): string {
  switch (pressure) {
    case 'forced':
      return 'Forced (<3s)';
    case 'scramble':
      return tr('training.clockTrainer.timeScramble');
    case 'low':
      return tr('training.clockTrainer.lowClock');
    case 'moderate':
      return tr('training.clockTrainer.moderate');
    case 'comfortable':
      return tr('training.clockTrainer.comfortable');
  }
}

/**
 * Compute an ideal time-budget window `[minMs, maxMs]` for a position given remaining clock,
 * increment, even-pace budget, pressure band, and position criticality.
 */
export function computeIdealBudgetRange(args: {
  clockBeforeMs: number;
  incrementMs: number;
  evenPaceBudgetMs: number;
  criticality: PositionCriticality;
  pressure: Pressure;
}): [number, number] {
  const clock = Math.max(1_000, args.clockBeforeMs);
  const inc = Math.max(0, args.incrementMs);
  const pace = Math.max(1_500, args.evenPaceBudgetMs);

  let minMs: number;
  let maxMs: number;

  if (args.pressure === 'forced') {
    minMs = 500;
    maxMs = Math.max(1_000, Math.min(clock * 0.45, Math.max(1_500, inc)));
  } else if (args.pressure === 'scramble') {
    minMs = 500;
    const cap = Math.max(2_000, inc * 1.4, clock * 0.22);
    maxMs = Math.min(clock * 0.35, args.criticality === 'critical' ? cap * 1.25 : cap);
  } else if (args.pressure === 'low') {
    if (args.criticality === 'critical') {
      minMs = Math.min(clock * 0.08, Math.max(3_000, pace * 0.55));
      maxMs = Math.min(clock * 0.24, Math.max(7_000, pace * 1.35 + inc));
    } else if (args.criticality === 'moderate') {
      minMs = Math.min(clock * 0.05, Math.max(2_000, pace * 0.35));
      maxMs = Math.min(clock * 0.16, Math.max(5_000, pace * 0.85 + inc));
    } else {
      minMs = 1_000;
      maxMs = Math.min(clock * 0.1, Math.max(3_000, pace * 0.45 + inc * 0.5));
    }
  } else {
    // Comfortable or moderate clock
    if (args.criticality === 'critical') {
      minMs = Math.max(5_000, pace * 1.0);
      maxMs = Math.min(clock * 0.28, Math.max(minMs * 1.8, pace * 2.5));
    } else if (args.criticality === 'moderate') {
      minMs = Math.max(3_000, pace * 0.55);
      maxMs = Math.min(clock * 0.2, Math.max(minMs * 1.7, pace * 1.35));
    } else {
      minMs = 1_000;
      maxMs = Math.min(clock * 0.12, Math.max(4_000, pace * 0.6));
    }
  }

  const roundedMin = Math.max(500, Math.round(minMs / 500) * 500);
  const roundedMax = Math.max(roundedMin + 1_000, Math.min(clock - 500, Math.round(maxMs / 500) * 500));
  return [roundedMin, Math.max(roundedMin, roundedMax)];
}

/** Generate 4 practical time-budget presets scaled to the drill's remaining clock & pace. */
export function budgetPresetsForDrill(drill: ClockDrill): BudgetPreset[] {
  const clock = Math.max(2_000, drill.userClockBeforeMs);
  const pace = Math.max(2_000, drill.evenPaceBudgetMs);
  const clamp = (ms: number) => Math.max(1_000, Math.min(Math.floor((clock * 0.85) / 1000) * 1000 || 1_000, Math.round(ms / 1000) * 1000));

  const quick = clamp(Math.min(pace * 0.3, clock * 0.06, 5_000));
  const normal = clamp(Math.max(quick + 1_000, Math.min(pace * 0.9, clock * 0.14)));
  const deep = clamp(Math.max(normal + 2_000, Math.min(pace * 1.8, clock * 0.26)));
  const critical = clamp(Math.max(deep + 3_000, Math.min(pace * 3.0, clock * 0.42)));

  return [
    { id: 'quick', label: tr('training.clockTrainer.quick'), ms: quick, description: tr('training.clockTrainer.instinctiveSaveClock') },
    { id: 'normal', label: tr('voiceSettings.normal'), ms: normal, description: tr('training.clockTrainer.evenPaceCheck') },
    { id: 'deep', label: tr('settings.deepLabel'), ms: deep, description: tr('training.clockTrainer.concreteCalculation') },
    { id: 'critical', label: tr('training.clockTrainer.critical'), ms: critical, description: tr('training.clockTrainer.majorThinkInvestment') },
  ];
}

function uciToMove(chess: Chess, uci: string): Move | null {
  const clean = uci.trim().toLowerCase();
  if (!/^[a-h][1-8][a-h][1-8][qrbn]?$/.test(clean)) return null;
  try {
    return chess.move({
      from: clean.slice(0, 2),
      to: clean.slice(2, 4),
      promotion: clean[4] as 'q' | 'r' | 'b' | 'n' | undefined,
    });
  } catch {
    return null;
  }
}

function sanForUci(fen: string, uci: string): string {
  const chess = new Chess(fen);
  return uciToMove(chess, uci)?.san ?? uci;
}

function curatedClockDrill(spec: {
  id: string;
  title: string;
  fen: string;
  lastMoveUci: string | null;
  category: ClockDrillCategory;
  criticality: PositionCriticality;
  rawTc: string;
  initialMs: number;
  incrementMs: number;
  speed: Speed;
  userClockBeforeMs: number;
  opponentClockBeforeMs: number;
  originalMoveUci: string;
  originalThinkMs: number;
  originalClass: MoveClass;
  originalEpLoss: number;
  bestUci: string;
  bestPvUci: string[];
  scoreBefore: Score;
  contextNote: string;
  coachingHint: string;
}): ClockDrill {
  const sideToMove = (spec.fen.split(' ')[1] === 'b' ? 'b' : 'w') as Color;
  const cushion = Math.min(60_000, spec.initialMs * 0.5);
  const evenPaceBudgetMs = (spec.initialMs - cushion) / 40 + spec.incrementMs;
  const pressure = pressureForClock(spec.userClockBeforeMs, spec.initialMs, spec.incrementMs);
  const idealBudgetRangeMs = computeIdealBudgetRange({
    clockBeforeMs: spec.userClockBeforeMs,
    incrementMs: spec.incrementMs,
    evenPaceBudgetMs,
    criticality: spec.criticality,
    pressure,
  });

  return {
    id: spec.id,
    get title() { return spec.title; },
    fen: spec.fen,
    lastMoveUci: spec.lastMoveUci,
    sideToMove,
    category: spec.category,
    source: 'curated',
    criticality: spec.criticality,
    timeControl: {
      raw: spec.rawTc,
      initialMs: spec.initialMs,
      incrementMs: spec.incrementMs,
      speed: spec.speed,
    },
    userClockBeforeMs: spec.userClockBeforeMs,
    opponentClockBeforeMs: spec.opponentClockBeforeMs,
    evenPaceBudgetMs,
    pressure,
    originalMoveSan: sanForUci(spec.fen, spec.originalMoveUci),
    originalMoveUci: spec.originalMoveUci,
    originalThinkMs: spec.originalThinkMs,
    originalClass: spec.originalClass,
    originalEpLoss: spec.originalEpLoss,
    bestUci: spec.bestUci,
    bestSan: sanForUci(spec.fen, spec.bestUci),
    bestPvUci: spec.bestPvUci,
    scoreBefore: spec.scoreBefore,
    idealBudgetRangeMs,
    get contextNote() { return spec.contextNote; },
    get coachingHint() { return spec.coachingHint; },
  };
}

/** Built-in scenarios covering time trouble, excessive thinks, and impulsive blunders. */
export const CURATED_CLOCK_DRILLS: readonly ClockDrill[] = [
  curatedClockDrill({
    id: 'curated:clock-scramble-backrank',
    get title() { return tr('training.clockTrainer.scrambleSurvivalOn14Seconds'); },
    fen: '3r1rk1/5ppp/8/8/8/8/4QPPP/3RR1K1 w - - 0 28',
    lastMoveUci: 'f8d8',
    category: 'time_trouble',
    criticality: 'critical',
    rawTc: '180+2',
    initialMs: 180_000,
    incrementMs: 2_000,
    speed: 'blitz',
    userClockBeforeMs: 14_200,
    opponentClockBeforeMs: 38_500,
    originalMoveUci: 'e2f1',
    originalThinkMs: 9_400,
    originalClass: 'miss',
    originalEpLoss: 0.45,
    bestUci: 'd1d8',
    bestPvUci: ['d1d8', 'f8d8', 'e2e8', 'd8e8', 'e1e8'],
    scoreBefore: { kind: 'mate', value: 3 },
    get contextNote() { return tr('training.clockTrainer.move28Blitz32Down'); },
    coachingHint:
      tr('training.clockTrainer.inAScrambleWith2sIncrement'),
  }),
  curatedClockDrill({
    id: 'curated:clock-low-endgame-conversion',
    get title() { return tr('training.clockTrainer.lowClockEndgameSimplification'); },
    fen: '6k1/5ppp/8/4p3/4P3/2R2P2/5KPP/2r5 w - - 0 36',
    lastMoveUci: 'c8c1',
    category: 'time_trouble',
    criticality: 'routine',
    rawTc: '300+0',
    initialMs: 300_000,
    incrementMs: 0,
    speed: 'blitz',
    userClockBeforeMs: 28_000,
    opponentClockBeforeMs: 41_000,
    originalMoveUci: 'c3a3',
    originalThinkMs: 13_500,
    originalClass: 'mistake',
    originalEpLoss: 0.22,
    bestUci: 'c3c1',
    bestPvUci: ['c3c1', 'g8f8', 'c1c7'],
    scoreBefore: { kind: 'cp', value: 480 },
    get contextNote() { return tr('training.clockTrainer.move36Blitz50No'); },
    coachingHint:
      tr('training.clockTrainer.withZeroIncrementAndUnder30s'),
  }),
  curatedClockDrill({
    id: 'curated:clock-overthought-recapture',
    get title() { return tr('training.clockTrainer.overthinkingAnAutomaticRecapture'); },
    fen: 'r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/2NP1N2/PPP2PPP/R1BQK2R b KQkq - 0 5',
    lastMoveUci: 'b1c3',
    category: 'excessive_think',
    criticality: 'routine',
    rawTc: '600+0',
    initialMs: 600_000,
    incrementMs: 0,
    speed: 'rapid',
    userClockBeforeMs: 565_000,
    opponentClockBeforeMs: 572_000,
    originalMoveUci: 'd7d6',
    originalThinkMs: 74_000,
    originalClass: 'good',
    originalEpLoss: 0.02,
    bestUci: 'd7d6',
    bestPvUci: ['d7d6', 'e1g1', 'e8g8'],
    scoreBefore: { kind: 'cp', value: 15 },
    get contextNote() { return tr('training.clockTrainer.move5Rapid100Opening'); },
    coachingHint:
      tr('training.clockTrainer.spendingOverAMinuteOnStandard'),
  }),
  curatedClockDrill({
    id: 'curated:clock-overthought-quiet-castle',
    get title() { return tr('training.clockTrainer.timeSinkInABalancedMiddlegame'); },
    fen: 'r2q1rk1/pppb1ppp/2np1n2/2b1p3/2B1P3/2NP1N1P/PPP2PP1/R1BQ1RK1 w - - 0 8',
    lastMoveUci: 'c8d7',
    category: 'excessive_think',
    criticality: 'moderate',
    rawTc: '600+5',
    initialMs: 600_000,
    incrementMs: 5_000,
    speed: 'rapid',
    userClockBeforeMs: 495_000,
    opponentClockBeforeMs: 530_000,
    originalMoveUci: 'c1e3',
    originalThinkMs: 112_000,
    originalClass: 'excellent',
    originalEpLoss: 0.01,
    bestUci: 'c1e3',
    bestPvUci: ['c1e3', 'c5b6', 'a2a3'],
    scoreBefore: { kind: 'cp', value: 25 },
    get contextNote() { return tr('training.clockTrainer.move8Rapid1058'); },
    coachingHint:
      tr('training.clockTrainer.evenWhenYouFindAGood'),
  }),
  curatedClockDrill({
    id: 'curated:clock-impulsive-tactic',
    get title() { return tr('training.clockTrainer.snapMoveMissingAForcedBreakthrough'); },
    fen: '8/5ppp/8/5PPP/8/8/1k6/4K3 w - - 0 42',
    lastMoveUci: 'c2b2',
    category: 'impulsive',
    criticality: 'critical',
    rawTc: '600+0',
    initialMs: 600_000,
    incrementMs: 0,
    speed: 'rapid',
    userClockBeforeMs: 310_000,
    opponentClockBeforeMs: 195_000,
    originalMoveUci: 'e1d2',
    originalThinkMs: 1_800,
    originalClass: 'blunder',
    originalEpLoss: 0.42,
    bestUci: 'g5g6',
    bestPvUci: ['g5g6', 'f7g6', 'f5f6', 'g7f6', 'h5h6'],
    scoreBefore: { kind: 'cp', value: 650 },
    get contextNote() { return tr('training.clockTrainer.move42Rapid1005'); },
    coachingHint:
      tr('training.clockTrainer.youHadOver5MinutesLeft'),
  }),
  curatedClockDrill({
    id: 'curated:clock-impulsive-queen-hang',
    get title() { return tr('training.clockTrainer.impulsiveRecaptureIntoABackRank'); },
    fen: '2r3k1/5ppp/4p3/3p4/3P4/1Q2P3/5PPP/2R3K1 w - - 0 24',
    lastMoveUci: 'a8c8',
    category: 'impulsive',
    criticality: 'critical',
    rawTc: '300+3',
    initialMs: 300_000,
    incrementMs: 3_000,
    speed: 'blitz',
    userClockBeforeMs: 165_000,
    opponentClockBeforeMs: 142_000,
    originalMoveUci: 'b3b7',
    originalThinkMs: 1_400,
    originalClass: 'blunder',
    originalEpLoss: 0.65,
    bestUci: 'c1c8',
    bestPvUci: ['c1c8'],
    scoreBefore: { kind: 'mate', value: 1 },
    get contextNote() { return tr('training.clockTrainer.move24Blitz532'); },
    coachingHint:
      tr('training.clockTrainer.movingIn14sWith2'),
  }),
];

/** Static material + terminal evaluation in White's POV for offline fallback. */
function heuristicWhiteScore(fen: string): Score {
  const chess = new Chess(fen);
  if (chess.isCheckmate()) {
    return chess.turn() === 'w' ? { kind: 'mate', value: -1 } : { kind: 'mate', value: 1 };
  }
  if (chess.isDraw() || chess.isStalemate() || chess.isInsufficientMaterial()) {
    return { kind: 'cp', value: 0 };
  }
  const values: Record<string, number> = { p: 100, n: 320, b: 330, r: 500, q: 900, k: 0 };
  let cp = 0;
  for (const row of chess.board()) {
    for (const sq of row) {
      if (!sq) continue;
      const v = values[sq.type] ?? 0;
      cp += sq.color === 'w' ? v : -v;
    }
  }
  return { kind: 'cp', value: cp };
}

function scoreToClampedCp(score: Score): number {
  if (score.kind === 'mate') return score.value > 0 ? 1000 : score.value < 0 ? -1000 : 0;
  return Math.max(-1000, Math.min(1000, score.value));
}

function fromWhitePov(white: Score, color: Color): Score {
  return color === 'w' ? white : { kind: white.kind, value: -white.value };
}

/** The engine's lines around a move, to see what it costs in material. */
export interface GradeLines {
  fen: string;
  uci: string;
  /** The engine's best line before the move, starting with its best move. */
  bestPv: readonly string[];
  /** The engine's best line after the move, starting with the reply. */
  replyPv: readonly string[];
}

/**
 * Review's grade for a move, from the mover's scores before and after it in separate searches.
 * Without `lines` (no engine) only the scores count.
 */
export function reviewGrade(before: Score, after: Score, rating: number | null, lines?: GradeLines): MoveClass {
  const points = classPoints(after, rating);
  const pointsBefore = classPoints(before, rating);
  const loss = Math.max(0, pointsBefore - points);
  const band = tiesForBest(before, after, false) ? 'best' : grade(before, after, loss, points);
  if (!lines || before.kind !== 'cp' || after.kind !== 'cp') return band;
  const cap = (cp: number) => Math.max(-1500, Math.min(1500, cp));
  return materialClass({ ...lines, band, loss, pointsBefore, cpLost: cap(before.value) - cap(after.value), rating }) ?? band;
}

function qualityLabel(cls: MoveClass): MoveQualityLabel {
  return (cls[0]!.toUpperCase() + cls.slice(1)) as MoveQualityLabel;
}

/** Score a chosen time budget (0..100) against the position's ideal budget window and remaining clock. */
export function scoreTimeAllocation(args: {
  chosenBudgetMs: number;
  clockBeforeMs: number;
  idealRangeMs: [number, number];
  criticality: PositionCriticality;
  pressure: Pressure;
}): { score: number; verdict: TimeVerdict; feedback: string } {
  const [minIdeal, maxIdeal] = args.idealRangeMs;
  const chosen = Math.max(0, args.chosenBudgetMs);

  if (chosen >= args.clockBeforeMs) {
    return {
      score: 0,
      verdict: 'flagged',
      feedback: tr('training.clockTrainer.spendingWithRemainingFlagsYourClock', { value: formatThink(chosen), value2: formatClock(args.clockBeforeMs) }),
    };
  }

  if (chosen >= minIdeal && chosen <= maxIdeal) {
    return {
      score: 100,
      verdict: 'well_paced',
      feedback: tr('training.clockTrainer.wellPacedSitsInsideTheIdeal', { value: formatThink(chosen), value2: formatThink(minIdeal), value3: formatThink(maxIdeal), value4: criticalityLabel(args.criticality).toLowerCase() }),
    };
  }

  if (chosen < minIdeal) {
    const ratio = chosen / Math.max(500, minIdeal);
    const score = Math.max(15, Math.min(92, Math.round(30 + ratio * 65)));
    return {
      score,
      verdict: 'too_fast',
      feedback: tr('training.clockTrainer.tooFastThisWarrantedToVerify', { value: formatThink(chosen), value2: criticalityLabel(args.criticality).toLowerCase(), value3: formatThink(minIdeal), value4: formatThink(maxIdeal) }),
    };
  }

  // chosen > maxIdeal
  const overRatio = (chosen - maxIdeal) / Math.max(5_000, maxIdeal);
  const clockShare = chosen / Math.max(1_000, args.clockBeforeMs);
  const pressurePenalty = args.pressure === 'low' || args.pressure === 'scramble' || args.pressure === 'forced' ? 18 : 0;
  const score = Math.max(
    10,
    Math.min(92, Math.round(92 - overRatio * 45 - Math.max(0, clockShare - 0.25) * 80 - pressurePenalty)),
  );
  return {
    score,
    verdict: 'too_slow',
    feedback: tr('training.clockTrainer.overAllocatedTargetHereToPreserve', { value: formatThink(chosen), value2: formatThink(minIdeal), value3: formatThink(maxIdeal) }),
  };
}

/**
 * Evaluate the user's chosen move alongside their chosen time budget.
 * Uses local engine analysis (`evaluateFen`) when available, with graceful fallback to
 * stored best-move/original-move evaluations and static heuristic scoring.
 */
export async function scoreClockDecision(
  drill: ClockDrill,
  chosenMoveUci: string,
  chosenBudgetMs: number,
  evaluateFen?: (fen: string, depth: number) => Promise<PositionEvaluation | null>,
): Promise<ClockAttemptReport> {
  const chess = new Chess(drill.fen);
  const move = uciToMove(chess, chosenMoveUci);
  if (!move) {
    throw new Error(tr('training.clockTrainer.illegalMoveForThisPosition', { value: chosenMoveUci }));
  }
  const normalizedUci = `${move.from}${move.to}${move.promotion ?? ''}`;
  const fenAfter = chess.fen();

  const checkmate = chess.isCheckmate();
  const matchedBest = normalizedUci === drill.bestUci || checkmate;
  const matchedOriginal = normalizedUci === drill.originalMoveUci;

  let usedExactEngine = false;
  let cpLoss = 0;
  let epLoss = 0;
  // The move from the game keeps the grade it has in Review.
  let cls: MoveClass = matchedBest ? 'best' : drill.originalClass;

  if (matchedBest) {
    cpLoss = 0;
    epLoss = 0;
  } else {
    let afterEval: PositionEvaluation | null = null;
    if (evaluateFen) {
      try {
        afterEval = await evaluateFen(fenAfter, ENGINE_DEPTH);
      } catch {
        afterEval = null;
      }
    }

    const beforeWhite = toWhitePov(drill.scoreBefore, drill.sideToMove);
    const beforeMover = fromWhitePov(beforeWhite, drill.sideToMove);

    if (afterEval && afterEval.lines[0]) {
      usedExactEngine = true;
      const turnAfter = (fenAfter.split(' ')[1] === 'b' ? 'b' : 'w') as Color;
      const afterWhite = toWhitePov(afterEval.lines[0].score, turnAfter);
      const afterMover = fromWhitePov(afterWhite, drill.sideToMove);
      cpLoss = Math.max(0, scoreToClampedCp(beforeMover) - scoreToClampedCp(afterMover));
      epLoss = Math.max(0, scoreToEp(beforeMover) - scoreToEp(afterMover));
      if (!matchedOriginal) {
        cls = reviewGrade(beforeMover, afterMover, drill.rating ?? null, {
          fen: drill.fen, uci: normalizedUci, bestPv: drill.bestPvUci, replyPv: afterEval.lines[0].pv,
        });
      }
    } else if (matchedOriginal) {
      epLoss = Math.max(0, drill.originalEpLoss);
      cpLoss = Math.round(epLoss * 600);
    } else {
      const afterWhite = heuristicWhiteScore(fenAfter);
      const afterMover = fromWhitePov(afterWhite, drill.sideToMove);
      cpLoss = Math.max(20, scoreToClampedCp(beforeMover) - scoreToClampedCp(afterMover));
      epLoss = Math.max(0.02, scoreToEp(beforeMover) - scoreToEp(afterMover));
      // Counting material cannot tell that a move is as good as the best one.
      cls = reviewGrade(beforeMover, afterMover, drill.rating ?? null);
      if (cls === 'best') cls = 'excellent';
    }
  }

  const moveLabel = qualityLabel(cls);
  // Lichess's accuracy curve, as in Review.
  const moveQualityScore = matchedBest
    ? 100
    : Math.max(0, Math.min(100, Math.round(103.1668 * Math.exp(-4.354 * epLoss) - 3.1669)));

  const timeResult = scoreTimeAllocation({
    chosenBudgetMs,
    clockBeforeMs: drill.userClockBeforeMs,
    idealRangeMs: drill.idealBudgetRangeMs,
    criticality: drill.criticality,
    pressure: drill.pressure,
  });

  const flagged = timeResult.verdict === 'flagged';
  const resultingClockMs = flagged
    ? 0
    : Math.max(0, drill.userClockBeforeMs - chosenBudgetMs + drill.timeControl.incrementMs);

  // Combined score weights Move Quality (60%) + Time Allocation (40%), capped at 20 if flagged.
  const rawCombined = Math.round(moveQualityScore * 0.6 + timeResult.score * 0.4);
  const combinedScore = flagged ? Math.min(20, rawCombined) : rawCombined;

  const moveFeedback = checkmate
    ? tr('lineStudy.checkmate', { detail: move.san })
    : matchedBest
      ? tr('training.clockTrainer.isTheEngineSTopChoice', { value: move.san })
      : tr('training.clockTrainer.isGradedPawnsVsBestMove', { value: move.san, value2: moveQualityText(moveLabel), value3: (cpLoss / 100).toFixed(2), value4: drill.bestSan });

  const comparisonNote = tr('training.clockTrainer.originallyPlayedInHereYouChose', { value: drill.originalMoveSan, value2: tr(`class.${drill.originalClass}`).toLowerCase(), value3: formatThink(drill.originalThinkMs), value4: move.san, value5: moveQualityText(moveLabel).toLowerCase(), value6: formatThink(chosenBudgetMs) });

  return {
    drillId: drill.id,
    chosenMoveUci: normalizedUci,
    chosenMoveSan: move.san,
    chosenBudgetMs,
    resultingClockMs,
    flagged,
    moveQualityScore,
    moveLabel,
    cpLoss,
    epLoss,
    timeAllocationScore: timeResult.score,
    timeVerdict: timeResult.verdict,
    combinedScore,
    idealBudgetRangeMs: drill.idealBudgetRangeMs,
    usedExactEngine,
    moveFeedback,
    timeFeedback: timeResult.feedback,
    comparisonNote,
  };
}

/**
 * Mine clock-management training positions from an analysed user game with clock data:
 * positions where the user got into time trouble, spent excessively long, or moved impulsively.
 */
export function mineClockDrillsFromGame(game: Game, analysis: GameAnalysis): ClockDrill[] {
  if (!hasClockData(game)) return [];
  const pace = evenPaceBudget(game);
  if (pace <= 0) return [];

  const drills: ClockDrill[] = [];
  const chess = new Chess(game.initial_fen);
  const tcDesc = describeTimeControl(game.time_control) || game.time_control.raw;

  for (let i = 0; i < game.moves.length; i++) {
    const move = game.moves[i]!;
    const prevMove = i > 0 ? game.moves[i - 1] : null;
    const fenBefore = chess.fen();
    const plyAnalysis = analysis.plies[i];

    const applied = uciToMove(chess, move.uci);
    if (!applied) break;
    if (!plyAnalysis) continue;
    if (game.user_color && plyAnalysis.color !== game.user_color) continue;

    const clocksBefore = clocksAtPly(game, move.ply - 1);
    const userClockBefore = plyAnalysis.color === 'w' ? clocksBefore.w : clocksBefore.b;
    const oppClockBefore = plyAnalysis.color === 'w' ? clocksBefore.b : clocksBefore.w;
    if (userClockBefore == null || userClockBefore <= 0) continue;

    const derivedThink =
      move.think_ms ??
      plyAnalysis.think_ms ??
      (move.clock_ms != null
        ? Math.max(0, userClockBefore + game.time_control.increment_ms - move.clock_ms)
        : null);
    if (derivedThink == null) continue;

    const pressure =
      plyAnalysis.pressure ??
      pressureForClock(userClockBefore, game.time_control.initial_ms, game.time_control.increment_ms);

    const bestUci = plyAnalysis.best_uci ?? plyAnalysis.best_pv[0] ?? move.uci;
    const bestSan = sanForUci(fenBefore, bestUci);

    const isTimeTrouble =
      pressure === 'forced' ||
      pressure === 'scramble' ||
      (pressure === 'low' && (userClockBefore <= 45_000 || plyAnalysis.ep_loss >= 0.05 || derivedThink >= 8_000));

    const isExcessiveThink =
      derivedThink >= Math.max(pace * 2.2, 15_000) ||
      derivedThink >= userClockBefore * 0.25 ||
      ((plyAnalysis.class === 'book' || plyAnalysis.class === 'forced') && derivedThink >= 10_000);

    const isImpulsive =
      derivedThink <= Math.min(pace * 0.35, 3_500) &&
      userClockBefore > 30_000 &&
      (plyAnalysis.ep_loss >= 0.07 ||
        plyAnalysis.class === 'inaccuracy' ||
        plyAnalysis.class === 'mistake' ||
        plyAnalysis.class === 'miss' ||
        plyAnalysis.class === 'blunder');

    let category: ClockDrillCategory | null = null;
    if (isTimeTrouble) category = 'time_trouble';
    else if (isExcessiveThink) category = 'excessive_think';
    else if (isImpulsive) category = 'impulsive';

    if (!category) continue;

    const criticality: PositionCriticality =
      plyAnalysis.class === 'book' || plyAnalysis.class === 'forced'
        ? 'routine'
        : plyAnalysis.turning_point ||
            plyAnalysis.ep_loss >= 0.1 ||
            plyAnalysis.motifs.length > 0 ||
            plyAnalysis.class === 'blunder' ||
            plyAnalysis.class === 'miss'
          ? 'critical'
          : 'moderate';

    const idealBudgetRangeMs = computeIdealBudgetRange({
      clockBeforeMs: userClockBefore,
      incrementMs: game.time_control.increment_ms,
      evenPaceBudgetMs: pace,
      criticality,
      pressure,
    });

    const opponent = plyAnalysis.color === 'w' ? game.black.name : game.white.name;
    const moveNum = Math.ceil(move.ply / 2);

    const coachingHint =
      category === 'time_trouble'
        ? tr('training.clockTrainer.youWereInWithLeftPrioritize', { value: pressureLabel(pressure).toLowerCase(), value2: formatClock(userClockBefore), value3: formatThink(idealBudgetRangeMs[0]), value4: formatThink(idealBudgetRangeMs[1]) })
        : category === 'excessive_think'
          ? tr('training.clockTrainer.youSpentHereAgainstAnEven', { value: formatThink(derivedThink), value2: formatThink(pace), value3: formatThink(idealBudgetRangeMs[0]), value4: formatThink(idealBudgetRangeMs[1]) })
          : tr('training.clockTrainer.youMovedInWithRemainingAnd', { value: formatThink(derivedThink), value2: formatClock(userClockBefore), value3: formatThink(idealBudgetRangeMs[0]), value4: formatThink(idealBudgetRangeMs[1]) });

    drills.push({
      id: `game:${game.id}:clock:${move.ply}`,
      title: tr('training.clockTrainer.moveVs', { value: moveNum, value2: opponent }),
      fen: fenBefore,
      lastMoveUci: prevMove?.uci ?? null,
      sideToMove: plyAnalysis.color,
      category,
      source: 'game',
      criticality,
      timeControl: {
        raw: game.time_control.raw,
        initialMs: game.time_control.initial_ms,
        incrementMs: game.time_control.increment_ms,
        speed: game.time_control.speed,
      },
      userClockBeforeMs: userClockBefore,
      opponentClockBeforeMs: oppClockBefore ?? userClockBefore,
      evenPaceBudgetMs: pace,
      pressure,
      originalMoveSan: move.san,
      originalMoveUci: move.uci,
      originalThinkMs: derivedThink,
      originalClass: plyAnalysis.class,
      originalEpLoss: plyAnalysis.ep_loss,
      bestUci,
      bestSan,
      bestPvUci: plyAnalysis.best_pv.length > 0 ? [...plyAnalysis.best_pv] : [bestUci],
      scoreBefore: plyAnalysis.score_before,
      rating: plyAnalysis.color === 'w' ? analysis.grading.white_rating : analysis.grading.black_rating,
      idealBudgetRangeMs,
      contextNote: tr('training.clockTrainer.moveVsMore', { value: moveNum, value2: tcDesc, value3: opponent }),
      coachingHint,
      origin: {
        gameId: game.id,
        ply: move.ply,
        opponent,
      },
    });
  }

  // Sort most instructive moments first (higher ep_loss or bigger clock deviation)
  drills.sort((a, b) => b.originalEpLoss - a.originalEpLoss || b.originalThinkMs - a.originalThinkMs);
  return drills;
}

/** Load clock-management drills from analysed games with clocks + curated scenarios. */
export async function loadClockDrills(source: AppSource): Promise<ClockDrill[]> {
  const seen = new Set<string>();
  const result: ClockDrill[] = [];

  const pushUnique = (drill: ClockDrill) => {
    const key = `${drill.fen.split(' ').slice(0, 4).join(' ')}:${drill.category}`;
    if (seen.has(key)) return;
    seen.add(key);
    result.push(drill);
  };

  try {
    const rows = await source.listLibrary({ analysed_only: true, sort: 'newest_first', limit: 30 });
    for (const row of rows) {
      if (result.length >= 24) break;
      try {
        const [game, analysis] = await Promise.all([source.getGame(row.id), source.getAnalysis(row.id)]);
        const mined = mineClockDrillsFromGame(game, analysis);
        for (const drill of mined.slice(0, 3)) pushUnique(drill);
      } catch {
        // Skip games whose analysis isn't ready
      }
    }
  } catch {
    // Archive may be unavailable in minimal test sources
  }

  for (const drill of CURATED_CLOCK_DRILLS) {
    pushUnique(drill);
  }

  return result;
}

export function clockResult(drill: ClockDrill, report: ClockAttemptReport): TrainingResult {
  return {
    id: crypto.randomUUID(),
    section: 'clock',
    drill_id: drill.id,
    game_id: drill.origin?.gameId ?? null,
    ply: drill.origin?.ply ?? null,
    solved: null,
    score: report.combinedScore,
    elapsed_ms: null,
    details: { move: report.moveQualityScore, time: report.timeAllocationScore },
    finished_at: Date.now(),
  };
}
