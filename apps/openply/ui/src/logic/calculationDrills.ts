import type { TrainingResult } from '../data/trainingResults';
import { t as tr } from '../i18n';
import { Chess, type Move } from 'chess.js';
import type { AppSource } from '../data/appTypes';
import type { Puzzle } from '../data/puzzleTypes';
import type { Color, Game, GameAnalysis, MoveClass, PositionEvaluation, Score } from '../data/types';
import { reviewGrade, type GradeLines } from './clockTrainer';
import { scoreToEp, toWhitePov } from './evalmath';
import { fromWhitePov, heuristicWhiteScore, scoreToClampedCp, uciToMove } from './drillCommon';

export { heuristicWhiteScore, uciToMove };

export type CalculationCategory = 'tactical' | 'strategic';
export type CalculationSourceKind = 'game' | 'puzzle' | 'curated';
export type CalculationDifficulty = 'club' | 'intermediate' | 'advanced';

export interface CalculationDrillOrigin {
  gameId: string;
  ply: number;
  opponent: string;
  playedSan?: string;
  mistakeClass?: MoveClass;
}

export interface CalculationDrill {
  id: string;
  title: string;
  prompt: string;
  fen: string;
  sideToMove: Color;
  category: CalculationCategory;
  source: CalculationSourceKind;
  difficulty: CalculationDifficulty;
  targetDepth: number;
  referencePvUci: string[];
  referencePvSan: string[];
  /** Engine score before the move, from the side-to-move's point of view. */
  referenceScore: Score | null;
  /** The mover's rating as Review graded the game with it; absent in other drills. */
  rating?: number | null;
  themes: string[];
  origin?: CalculationDrillOrigin;
}

export interface ParsedVariationPly {
  plyIndex: number;
  rawToken: string;
  color: Color;
  isUserMove: boolean;
  legal: boolean;
  skippedAfterIllegal?: boolean;
  san?: string;
  uci?: string;
  fenBefore: string;
  fenAfter?: string;
  error?: string;
}

export interface EvaluatedVariationPly extends ParsedVariationPly {
  /** Evaluation before this move, White's POV. */
  evalBefore?: Score;
  /** Evaluation after this move, White's POV. */
  evalAfter?: Score;
  /** Centipawns lost by the user on this move (>= 0). */
  cpLoss?: number;
  /** Expected-points lost by the user on this move (0..1). */
  epLoss?: number;
  /** Whether Review would grade the user's move Good or better. */
  accurate?: boolean;
  bestUci?: string | null;
  bestSan?: string | null;
  matchedEngine?: boolean;
  evalSource?: 'engine' | 'reference' | 'heuristic';
  /** Engine-backed move grade when real evaluations before and after exist; absent otherwise. */
  moveClass?: MoveClass;
}

export interface EngineReplayStep {
  plyIndex: number;
  color: Color;
  actor: 'user' | 'engine';
  san: string;
  uci: string;
  fenBefore: string;
  fenAfter: string;
  /** On engine turns, what the user expected the opponent to play (if they entered a ply there). */
  userPlannedSan?: string | null;
  /** True when the engine chose a stronger/different reply than the user assumed. */
  engineDeviated?: boolean;
  note: string;
  /** Engine-backed move grade when real evaluations before and after exist; absent otherwise. */
  moveClass?: MoveClass;
}

export interface PvReplayStep {
  plyIndex: number;
  color: Color;
  san: string;
  uci: string;
  fenBefore: string;
  fenAfter: string;
  /** Engine-backed move grade when real evaluations before and after exist; absent otherwise. */
  moveClass?: MoveClass;
}

export interface CalculationScoreReport {
  drillId: string;
  rawInput: string;
  totalEnteredPlies: number;
  legalPlies: number;
  accuratePlies: number;
  targetDepth: number;
  firstIllegalIndex: number | null;
  firstIllegalMessage: string | null;
  legalityScore: number;
  evalScore: number;
  depthScore: number;
  overallScore: number;
  avgUserCpLoss: number;
  maxUserCpLoss: number;
  avgUserEpLoss: number;
  usedExactEngine: boolean;
  /** Cached real engine evaluations keyed by FEN, for reusing before-evals during playback grading. */
  evals?: Record<string, PositionEvaluation>;
  plies: EvaluatedVariationPly[];
  engineReplay: EngineReplayStep[];
  enginePvSteps: PvReplayStep[];
  summary: string;
}

const ENGINE_DEPTH = 14;
/** Without an engine score there is only a material count, too rough for Review's grades. */
const ACCURATE_MATERIAL_CP = 75;

/** Expand a list of UCI moves from a FEN into replayable PV steps. */
export function buildPvSteps(fen: string, ucis: string[]): PvReplayStep[] {
  const chess = new Chess(fen);
  const steps: PvReplayStep[] = [];
  for (let i = 0; i < ucis.length; i++) {
    const fenBefore = chess.fen();
    const color = chess.turn() as Color;
    const move = uciToMove(chess, ucis[i] ?? '');
    if (!move) break;
    steps.push({
      plyIndex: i,
      color,
      san: move.san,
      uci: `${move.from}${move.to}${move.promotion ?? ''}`,
      fenBefore,
      fenAfter: chess.fen(),
    });
  }
  return steps;
}

/** Curated tactical & strategic positions so drills are always ready even without an archive. */
function curatedDrill(spec: {
  id: string;
  title: string;
  prompt: string;
  fen: string;
  category: CalculationCategory;
  difficulty: CalculationDifficulty;
  targetDepth: number;
  referencePvUci: string[];
  referenceScore: Score;
  themes: string[];
}): CalculationDrill {
  const steps = buildPvSteps(spec.fen, spec.referencePvUci);
  const sideToMove = (spec.fen.split(' ')[1] === 'b' ? 'b' : 'w') as Color;
  return {
    id: spec.id,
    get title() { return spec.title; },
    get prompt() { return spec.prompt; },
    fen: spec.fen,
    sideToMove,
    category: spec.category,
    source: 'curated',
    difficulty: spec.difficulty,
    targetDepth: spec.targetDepth,
    referencePvUci: steps.map((s) => s.uci),
    referencePvSan: steps.map((s) => s.san),
    referenceScore: spec.referenceScore,
    themes: spec.themes,
  };
}

export const CURATED_CALCULATION_DRILLS: readonly CalculationDrill[] = [
  curatedDrill({
    id: 'curated:calc-back-rank-deflection',
    get title() { return tr('training.calculationDrills.backRankDeflection'); },
    get prompt() { return tr('training.calculationDrills.calculateTheForcingRookExchangeAnd'); },
    fen: '3r1rk1/5ppp/8/8/8/8/4QPPP/3RR1K1 w - - 0 1',
    category: 'tactical',
    difficulty: 'club',
    targetDepth: 5,
    referencePvUci: ['d1d8', 'f8d8', 'e2e8', 'd8e8', 'e1e8'],
    referenceScore: { kind: 'mate', value: 3 },
    themes: ['back_rank', 'deflection'],
  }),
  curatedDrill({
    id: 'curated:calc-queen-sac-mate',
    get title() { return tr('training.calculationDrills.smotheredBackRankNet'); },
    get prompt() { return tr('training.calculationDrills.blackHasARookOnD8'); },
    fen: '3r2k1/2q2ppp/8/8/8/4Q3/5PPP/3RR1K1 w - - 0 1',
    category: 'tactical',
    difficulty: 'club',
    targetDepth: 4,
    referencePvUci: ['e3e8', 'd8e8', 'e1e8'],
    referenceScore: { kind: 'mate', value: 2 },
    themes: ['back_rank', 'queen_sacrifice'],
  }),
  curatedDrill({
    id: 'curated:calc-greek-gift',
    get title() { return tr('training.calculationDrills.classicGreekGiftCalculation'); },
    get prompt() { return tr('training.calculationDrills.whiteToMoveVisualizeTheBishop'); },
    fen: 'r1bq1rk1/pppn1ppp/4pn2/3p4/2PP4/2NBPN2/PP3PPP/R2QK2R w KQ - 0 8',
    category: 'tactical',
    difficulty: 'intermediate',
    targetDepth: 4,
    referencePvUci: ['e1g1', 'd5c4', 'd3c4', 'b7b6'],
    referenceScore: { kind: 'cp', value: 45 },
    themes: ['kingside_attack', 'candidate_moves'],
  }),
  curatedDrill({
    id: 'curated:calc-knight-fork-sequence',
    get title() { return tr('training.calculationDrills.decoyIntoRoyalFork'); },
    get prompt() { return tr('training.calculationDrills.calculateTheExchangeSacrificeAndKnight'); },
    fen: 'r2q1rk1/ppp2ppp/2n1bn2/3p4/3P4/2NBPN2/PP3PPP/R2Q1RK1 w - - 0 10',
    category: 'strategic',
    difficulty: 'intermediate',
    targetDepth: 4,
    referencePvUci: ['a1c1', 'a8c8', 'c3a4', 'f6d7'],
    referenceScore: { kind: 'cp', value: 35 },
    themes: ['outpost', 'queenside_play'],
  }),
  curatedDrill({
    id: 'curated:calc-pawn-breakthrough',
    get title() { return tr('training.calculationDrills.threePawnBreakthrough'); },
    get prompt() { return tr('training.calculationDrills.whiteToMoveCalculateTheExact'); },
    fen: '8/5ppp/8/5PPP/8/8/1k6/4K3 w - - 0 1',
    category: 'tactical',
    difficulty: 'club',
    targetDepth: 5,
    referencePvUci: ['g5g6', 'f7g6', 'f5f6', 'g7f6', 'h5h6'],
    referenceScore: { kind: 'cp', value: 650 },
    themes: ['pawn_breakthrough', 'endgame_calculation'],
  }),
  curatedDrill({
    id: 'curated:calc-king-pawn-opposition',
    get title() { return tr('training.calculationDrills.distantOppositionOutflanking'); },
    get prompt() { return tr('training.calculationDrills.whiteToMoveCalculateTheKing'); },
    fen: '8/8/4k3/8/4P3/4K3/8/8 w - - 0 1',
    category: 'strategic',
    difficulty: 'club',
    targetDepth: 5,
    referencePvUci: ['e3f4', 'e6f6', 'e4e5', 'f6e6', 'f4e4'],
    referenceScore: { kind: 'cp', value: 450 },
    themes: ['opposition', 'pawn_endgame'],
  }),
  curatedDrill({
    id: 'curated:calc-lucena-bridge',
    get title() { return tr('training.calculationDrills.lucenaBridgePrecision'); },
    get prompt() { return tr('training.calculationDrills.whiteToMoveCalculateTheExactMore'); },
    fen: '1K1k4/1P6/8/8/8/8/r7/4R3 w - - 0 1',
    category: 'strategic',
    difficulty: 'intermediate',
    targetDepth: 5,
    referencePvUci: ['e1e4', 'a2a1', 'e4d4', 'd8e7', 'b8c7'],
    referenceScore: { kind: 'cp', value: 520 },
    themes: ['rook_endgame', 'lucena'],
  }),
  curatedDrill({
    id: 'curated:calc-black-counterstrike',
    get title() { return tr('training.calculationDrills.blackCentralCounterstrike'); },
    get prompt() { return tr('training.calculationDrills.blackToMoveCalculateTheTactical'); },
    fen: 'r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP2BPPP/R1BQ1RK1 b - - 0 8',
    category: 'strategic',
    difficulty: 'advanced',
    targetDepth: 4,
    referencePvUci: ['d5c4', 'e2c4', 'b7b6', 'e3e4'],
    referenceScore: { kind: 'cp', value: -15 },
    themes: ['central_tension', 'concrete_calculation'],
  }),
].filter((d) => d.referencePvUci.length >= 2);

/**
 * Parse a user-entered chess variation into clean move tokens.
 * Accepts numbered SAN (`1. Nf3 d5 2. c4`), unnumbered SAN (`Nf3 d5 c4`),
 * Black-first numbering (`12... Bg4 13. h3`), UCI (`g1f3 d7d5`), and strips
 * comments `{...}`, NAGs `$1`, trailing `!?`, and result tokens (`1-0`, `*`).
 */
export function parseVariationTokens(raw: string): string[] {
  const withoutComments = raw
    .replace(/\{[^}]*\}/g, ' ')
    .replace(/\([^)]*\)/g, ' ')
    .replace(/;[^\n]*/g, ' ');
  const tokens = withoutComments
    .replace(/,/g, ' ')
    .split(/\s+/)
    .map((t) => t.trim())
    .filter(Boolean);

  const moves: string[] = [];
  for (let token of tokens) {
    // Strip leading move numbers like "1.", "12...", "1.Nf3", "12...Bg4"
    token = token.replace(/^\d+\.{1,3}/, '');
    if (!token) continue;
    // Skip standalone dots, NAGs, or game result markers
    if (/^\.+$/.test(token)) continue;
    if (/^\$\d+$/.test(token)) continue;
    if (/^(1-0|0-1|1\/2-1\/2|\*)$/.test(token)) continue;
    // Strip trailing evaluation annotations (!, ?, !?, ?!)
    token = token.replace(/[!?]+$/g, '');
    if (!token) continue;
    moves.push(token);
  }
  return moves;
}

/** Normalize common user SAN shortcuts (e.g. 0-0 -> O-O, missing check sign) and try matching a legal move. */
function tryApplyToken(chess: Chess, token: string): Move | null {
  // 1. Direct SAN attempt
  try {
    const m = chess.move(token);
    if (m) return m;
  } catch {
    // fall through
  }

  // 2. Castling normalization (0-0 / o-o -> O-O)
  const castleNormalized = token
    .replace(/^0-0-0([+#]?)$/i, 'O-O-O$1')
    .replace(/^0-0([+#]?)$/i, 'O-O$1')
    .replace(/^o-o-o([+#]?)$/i, 'O-O-O$1')
    .replace(/^o-o([+#]?)$/i, 'O-O$1');
  if (castleNormalized !== token) {
    try {
      const m = chess.move(castleNormalized);
      if (m) return m;
    } catch {
      // fall through
    }
  }

  // 3. UCI notation (e.g. e2e4, e7e8q)
  const uciMove = uciToMove(chess, token);
  if (uciMove) return uciMove;

  // 4. Case-tolerant SAN match against legal moves (ignoring trailing +/#)
  const stripped = castleNormalized.replace(/[+#]+$/, '');
  const legal = chess.moves({ verbose: true });
  const exactStripped = legal.find((m) => m.san.replace(/[+#]+$/, '') === stripped);
  if (exactStripped) {
    return chess.move(exactStripped);
  }
  const caseInsensitive = legal.find(
    (m) => m.san.replace(/[+#]+$/, '').toLowerCase() === stripped.toLowerCase(),
  );
  if (caseInsensitive) {
    return chess.move(caseInsensitive);
  }

  return null;
}

/** Validate every entered ply sequentially without moving any UI board. */
export function validateVariation(
  fen: string,
  rawInput: string,
): {
  plies: ParsedVariationPly[];
  legalPlies: number;
  totalEnteredPlies: number;
  firstIllegalIndex: number | null;
  firstIllegalMessage: string | null;
} {
  const tokens = parseVariationTokens(rawInput);
  const chess = new Chess(fen);
  const userColor = chess.turn() as Color;
  const plies: ParsedVariationPly[] = [];
  let legalPlies = 0;
  let firstIllegalIndex: number | null = null;
  let firstIllegalMessage: string | null = null;

  for (let i = 0; i < tokens.length; i++) {
    const rawToken = tokens[i] as string;
    const fenBefore = chess.fen();
    const color = (i % 2 === 0 ? userColor : userColor === 'w' ? 'b' : 'w') as Color;
    const isUserMove = i % 2 === 0;

    if (firstIllegalIndex !== null) {
      plies.push({
        plyIndex: i,
        rawToken,
        color,
        isUserMove,
        legal: false,
        skippedAfterIllegal: true,
        fenBefore,
        error: tr('training.calculationDrills.notReachedBecauseAnEarlierMove'),
      });
      continue;
    }

    if (chess.isGameOver()) {
      firstIllegalIndex = i;
      firstIllegalMessage = tr('training.calculationDrills.plyTheGameHasAlreadyEnded', { value: i + 1, value2: rawToken });
      plies.push({
        plyIndex: i,
        rawToken,
        color,
        isUserMove,
        legal: false,
        fenBefore,
        error: firstIllegalMessage,
      });
      continue;
    }

    const move = tryApplyToken(chess, rawToken);
    if (!move) {
      firstIllegalIndex = i;
      firstIllegalMessage = tr('training.calculationDrills.plyIsIllegalForInThat', { value: i + 1, value2: rawToken, value3: color === 'w' ? tr('summary.white') : tr('summary.black') });
      plies.push({
        plyIndex: i,
        rawToken,
        color,
        isUserMove,
        legal: false,
        fenBefore,
        error: firstIllegalMessage,
      });
      continue;
    }

    legalPlies += 1;
    plies.push({
      plyIndex: i,
      rawToken,
      color,
      isUserMove,
      legal: true,
      san: move.san,
      uci: `${move.from}${move.to}${move.promotion ?? ''}`,
      fenBefore,
      fenAfter: chess.fen(),
    });
  }

  return {
    plies,
    legalPlies,
    totalEnteredPlies: tokens.length,
    firstIllegalIndex,
    firstIllegalMessage,
  };
}

/** Compute cpLoss and epLoss for a move by `color` given White-POV evaluations before and after. */
function moveLoss(beforeWhite: Score, afterWhite: Score, color: Color): { cpLoss: number; epLoss: number } {
  const beforeMover = fromWhitePov(beforeWhite, color);
  const afterMover = fromWhitePov(afterWhite, color);
  const cpLoss = Math.max(0, scoreToClampedCp(beforeMover) - scoreToClampedCp(afterMover));
  const epLoss = Math.max(0, scoreToEp(beforeMover) - scoreToEp(afterMover));
  return { cpLoss, epLoss };
}

function isAccurate(beforeWhite: Score, afterWhite: Score, color: Color, rating: number | null, lines?: GradeLines): boolean {
  const cls = reviewGrade(fromWhitePov(beforeWhite, color), fromWhitePov(afterWhite, color), rating, lines);
  return cls === 'best' || cls === 'excellent' || cls === 'good';
}

/** Extract White-POV score and best UCI/PV from a PositionEvaluation. */
function whiteEvalFromPosition(
  fen: string,
  ev: PositionEvaluation,
): { whiteScore: Score; bestUci: string | null; bestPv: string[] } {
  const turn = (fen.split(' ')[1] === 'b' ? 'b' : 'w') as Color;
  const primary = ev.lines[0];
  const moverScore: Score = primary?.score ?? { kind: 'cp', value: 0 };
  const bestPv = primary?.pv ?? (primary?.uci ? [primary.uci] : []);
  const bestUci = primary?.uci ?? bestPv[0] ?? null;
  return {
    whiteScore: toWhitePov(moverScore, turn),
    bestUci,
    bestPv,
  };
}

function gradeFromEngineEvals(
  fenBefore: string,
  fenAfter: string,
  uci: string,
  color: Color,
  beforeEval: PositionEvaluation | null | undefined,
  afterEval: PositionEvaluation | null | undefined,
  rating: number | null,
): MoveClass | undefined {
  if (!beforeEval || !afterEval) return undefined;
  const beforeInfo = whiteEvalFromPosition(fenBefore, beforeEval);
  if (beforeInfo.bestUci === uci) return 'best';
  const afterInfo = whiteEvalFromPosition(fenAfter, afterEval);
  return reviewGrade(
    fromWhitePov(beforeInfo.whiteScore, color),
    fromWhitePov(afterInfo.whiteScore, color),
    rating,
    { fen: fenBefore, uci, bestPv: beforeInfo.bestPv, replyPv: afterInfo.bestPv },
  );
}

function uciToSanAt(fen: string, uci: string | null | undefined): string | null {
  if (!uci) return null;
  const chess = new Chess(fen);
  return uciToMove(chess, uci)?.san ?? null;
}

/**
 * Score a user's full calculated variation for legality, evaluation loss, and depth reached,
 * then build the engine-replay sequence showing how the engine actually responds.
 */
export async function scoreCalculationVariation(
  drill: CalculationDrill,
  rawInput: string,
  evaluateFen?: (fen: string, depth: number) => Promise<PositionEvaluation | null>,
): Promise<CalculationScoreReport> {
  const validated = validateVariation(drill.fen, rawInput);
  const enginePvSteps = buildPvSteps(drill.fen, drill.referencePvUci);
  const cache = new Map<string, PositionEvaluation | null>();

  const evalPos = async (fen: string): Promise<PositionEvaluation | null> => {
    if (!evaluateFen) return null;
    if (cache.has(fen)) return cache.get(fen) ?? null;
    try {
      const res = await evaluateFen(fen, ENGINE_DEPTH);
      cache.set(fen, res);
      return res;
    } catch {
      cache.set(fen, null);
      return null;
    }
  };

  let usedExactEngine = false;
  const rootEval = await evalPos(drill.fen);
  if (rootEval) usedExactEngine = true;

  const rootWhiteScore: Score = rootEval
    ? whiteEvalFromPosition(drill.fen, rootEval).whiteScore
    : drill.referenceScore
      ? toWhitePov(drill.referenceScore, drill.sideToMove)
      : heuristicWhiteScore(drill.fen);

  const rootBestPv: string[] = rootEval
    ? whiteEvalFromPosition(drill.fen, rootEval).bestPv
    : drill.referencePvUci;

  const effectivePvSteps = rootBestPv.length > 0 ? buildPvSteps(drill.fen, rootBestPv) : enginePvSteps;

  const evaluatedPlies: EvaluatedVariationPly[] = [];
  let currentWhiteScore = rootWhiteScore;
  let userMoveCount = 0;
  let totalUserCpLoss = 0;
  let maxUserCpLoss = 0;
  let totalUserEpLoss = 0;
  let accuratePlies = 0;
  let accuracyStreakOpen = true;
  let onReferenceLine = true;

  for (let i = 0; i < validated.plies.length; i++) {
    const ply = validated.plies[i] as ParsedVariationPly;
    if (!ply.legal || !ply.fenAfter || !ply.uci) {
      accuracyStreakOpen = false;
      evaluatedPlies.push({ ...ply });
      continue;
    }

    const expectedPvStep = onReferenceLine ? effectivePvSteps[i] : undefined;
    const matchesPv = expectedPvStep != null && expectedPvStep.uci === ply.uci;
    if (!matchesPv) onReferenceLine = false;

    const beforeEvalObj = i === 0 ? rootEval : await evalPos(ply.fenBefore);
    const afterEvalObj = await evalPos(ply.fenAfter);
    if (beforeEvalObj || afterEvalObj) usedExactEngine = true;

    const beforeInfo = beforeEvalObj ? whiteEvalFromPosition(ply.fenBefore, beforeEvalObj) : null;
    const afterInfo = afterEvalObj ? whiteEvalFromPosition(ply.fenAfter, afterEvalObj) : null;

    const evalBefore: Score = beforeInfo?.whiteScore ?? currentWhiteScore;
    let evalAfter: Score;
    let evalSource: 'engine' | 'reference' | 'heuristic';

    if (afterInfo) {
      evalAfter = afterInfo.whiteScore;
      evalSource = 'engine';
    } else if (matchesPv) {
      // Staying on the engine's reference PV preserves the baseline evaluation.
      evalAfter = evalBefore;
      evalSource = 'reference';
    } else {
      evalAfter = heuristicWhiteScore(ply.fenAfter);
      evalSource = 'heuristic';
    }

    const bestUci = beforeInfo?.bestUci ?? expectedPvStep?.uci ?? null;
    const bestSan = uciToSanAt(ply.fenBefore, bestUci);
    const matchedEngine = bestUci != null && bestUci === ply.uci;

    let cpLoss: number | undefined;
    let epLoss: number | undefined;
    let accurate: boolean | undefined;

    if (ply.isUserMove) {
      const loss = matchedEngine ? { cpLoss: 0, epLoss: 0 } : moveLoss(evalBefore, evalAfter, ply.color);
      cpLoss = loss.cpLoss;
      epLoss = loss.epLoss;
      userMoveCount += 1;
      totalUserCpLoss += cpLoss;
      maxUserCpLoss = Math.max(maxUserCpLoss, cpLoss);
      totalUserEpLoss += epLoss;

      const lines = afterInfo
        ? { fen: ply.fenBefore, uci: ply.uci, bestPv: beforeInfo?.bestPv ?? [], replyPv: afterInfo.bestPv }
        : undefined;
      accurate = matchedEngine
        || (evalSource === 'heuristic'
          ? cpLoss <= ACCURATE_MATERIAL_CP
          : isAccurate(evalBefore, evalAfter, ply.color, drill.rating ?? null, lines));
      if (accuracyStreakOpen && accurate) {
        accuratePlies += 1;
      } else {
        accuracyStreakOpen = false;
      }
    } else if (accuracyStreakOpen) {
      // Opponent reply in user's calculated line: counts toward depth reached if legal & streak open.
      accuratePlies += 1;
    }

    const moveClass = gradeFromEngineEvals(
      ply.fenBefore,
      ply.fenAfter,
      ply.uci,
      ply.color,
      beforeEvalObj,
      afterEvalObj,
      drill.rating ?? null,
    );

    currentWhiteScore = evalAfter;
    evaluatedPlies.push({
      ...ply,
      evalBefore,
      evalAfter,
      cpLoss,
      epLoss,
      accurate,
      bestUci,
      bestSan,
      matchedEngine,
      evalSource,
      ...(moveClass ? { moveClass } : {}),
    });
  }

  // 1. Legality score (0..100)
  const legalityScore =
    validated.totalEnteredPlies === 0
      ? 0
      : Math.round((validated.legalPlies / validated.totalEnteredPlies) * 100);

  // 2. Evaluation score (0..100) based on average expected-points loss & centipawn loss
  const avgUserCpLoss = userMoveCount > 0 ? Math.round(totalUserCpLoss / userMoveCount) : 0;
  const avgUserEpLoss = userMoveCount > 0 ? totalUserEpLoss / userMoveCount : 0;
  const evalScore =
    userMoveCount === 0
      ? 0
      : Math.max(
          0,
          Math.min(
            100,
            Math.round(103.1668 * Math.exp(-4.354 * avgUserEpLoss) - 3.1669 - Math.min(25, maxUserCpLoss / 40)),
          ),
        );

  // 3. Depth reached score (0..100)
  const targetDepth = Math.max(2, drill.targetDepth);
  const depthRatio = Math.min(1, accuratePlies / targetDepth);
  // Give partial credit if the variation ends in checkmate before targetDepth
  const endedInMate =
    validated.legalPlies > 0 &&
    (() => {
      const lastLegal = evaluatedPlies[validated.legalPlies - 1];
      return lastLegal?.fenAfter ? new Chess(lastLegal.fenAfter).isCheckmate() : false;
    })();
  const depthScore = endedInMate && accuracyStreakOpen ? 100 : Math.round(depthRatio * 100);

  // Composite overall score: 25% legality, 50% evaluation quality, 25% depth reached
  const overallScore =
    validated.totalEnteredPlies === 0
      ? 0
      : Math.round(legalityScore * 0.25 + evalScore * 0.5 + depthScore * 0.25);

  // Build "Replay vs Engine" line:
  // Plays the user's calculated moves against the engine's actual best replies!
  const engineReplay = (await buildEngineReplay(drill, evaluatedPlies, effectivePvSteps, evalPos)).map((step) => {
    const moveClass = gradeFromEngineEvals(
      step.fenBefore,
      step.fenAfter,
      step.uci,
      step.color,
      cache.get(step.fenBefore),
      cache.get(step.fenAfter),
      drill.rating ?? null,
    );
    return moveClass ? { ...step, moveClass } : step;
  });

  const gradedPvSteps = effectivePvSteps.map((step) => {
    const moveClass = gradeFromEngineEvals(
      step.fenBefore,
      step.fenAfter,
      step.uci,
      step.color,
      cache.get(step.fenBefore),
      cache.get(step.fenAfter),
      drill.rating ?? null,
    );
    return moveClass ? { ...step, moveClass } : step;
  });

  const evals: Record<string, PositionEvaluation> = {};
  for (const [fen, ev] of cache) {
    if (ev) evals[fen] = ev;
  }

  const summary = buildScoreSummary({
    totalEnteredPlies: validated.totalEnteredPlies,
    legalPlies: validated.legalPlies,
    accuratePlies,
    targetDepth,
    avgUserCpLoss,
    firstIllegalMessage: validated.firstIllegalMessage,
    engineReplay,
  });

  return {
    drillId: drill.id,
    rawInput,
    totalEnteredPlies: validated.totalEnteredPlies,
    legalPlies: validated.legalPlies,
    accuratePlies,
    targetDepth,
    firstIllegalIndex: validated.firstIllegalIndex,
    firstIllegalMessage: validated.firstIllegalMessage,
    legalityScore,
    evalScore,
    depthScore,
    overallScore,
    avgUserCpLoss,
    maxUserCpLoss,
    avgUserEpLoss,
    usedExactEngine,
    evals,
    plies: evaluatedPlies,
    engineReplay,
    enginePvSteps: gradedPvSteps,
    summary,
  };
}

/**
 * Replay the user's variation against the engine:
 * On user turns (even plies), play the user's planned move if legal in the actual replay position.
 * On opponent turns (odd plies), let the engine pick its strongest reply (from live engine eval,
 * reference PV if still on line, or fallback to the user's predicted reply / strongest capture).
 */
async function buildEngineReplay(
  drill: CalculationDrill,
  userPlies: EvaluatedVariationPly[],
  pvSteps: PvReplayStep[],
  evalPos: (fen: string) => Promise<PositionEvaluation | null>,
): Promise<EngineReplayStep[]> {
  const chess = new Chess(drill.fen);
  const steps: EngineReplayStep[] = [];
  const maxPlies = Math.max(userPlies.length, Math.min(pvSteps.length, 6));
  let onPv = true;

  for (let i = 0; i < maxPlies; i++) {
    if (chess.isGameOver()) break;
    const fenBefore = chess.fen();
    const color = chess.turn() as Color;
    const isUserTurn = i % 2 === 0;
    const userPly = userPlies[i];

    if (isUserTurn) {
      if (!userPly?.legal || !userPly.uci) break;
      const move = uciToMove(chess, userPly.uci);
      if (!move) break;
      const uci = `${move.from}${move.to}${move.promotion ?? ''}`;
      if (pvSteps[i]?.uci !== uci) onPv = false;
      steps.push({
        plyIndex: i,
        color,
        actor: 'user',
        san: move.san,
        uci,
        fenBefore,
        fenAfter: chess.fen(),
        note:
          userPly.cpLoss != null && userPly.accurate === false
            ? tr('training.calculationDrills.yourMoveLostPawns', { value: move.san, value2: (userPly.cpLoss / 100).toFixed(2), value3: userPly.bestSan ? tr('training.calculationDrills.enginePreferred', { value: userPly.bestSan }) : '' })
            : tr('training.calculationDrills.yourMoveKeepsTheLineOn', { value: move.san }),
      });
    } else {
      const ev = await evalPos(fenBefore);
      const engineBestUci =
        (ev ? whiteEvalFromPosition(fenBefore, ev).bestUci : null) ??
        (onPv ? pvSteps[i]?.uci ?? null : null);

      let chosenMove: Move | null = engineBestUci ? uciToMove(chess, engineBestUci) : null;
      if (!chosenMove && userPly?.legal && userPly.uci) {
        chosenMove = uciToMove(chess, userPly.uci);
      }
      if (!chosenMove) {
        // Fallback: pick first legal move (prefer check/capture)
        const legal = chess.moves({ verbose: true });
        const bestFallback =
          legal.find((m) => m.san.includes('#')) ??
          legal.find((m) => m.san.includes('+')) ??
          legal.find((m) => m.captured != null) ??
          legal[0];
        if (!bestFallback) break;
        chosenMove = chess.move(bestFallback);
      }
      const uci = `${chosenMove.from}${chosenMove.to}${chosenMove.promotion ?? ''}`;
      if (pvSteps[i]?.uci !== uci) onPv = false;

      const userPlannedSan = userPly?.legal ? (userPly.san ?? null) : null;
      const engineDeviated = userPlannedSan != null && userPlannedSan !== chosenMove.san;

      steps.push({
        plyIndex: i,
        color,
        actor: 'engine',
        san: chosenMove.san,
        uci,
        fenBefore,
        fenAfter: chess.fen(),
        userPlannedSan,
        engineDeviated,
        note: engineDeviated
          ? tr('training.calculationDrills.engineRepliesInsteadOfYourPredicted', { value: chosenMove.san, value2: userPlannedSan })
          : userPlannedSan
            ? tr('training.calculationDrills.engineRepliesMatchingYourCalculation', { value: chosenMove.san })
            : tr('training.calculationDrills.engineContinuesWith', { value: chosenMove.san }),
      });
    }
  }

  return steps;
}

function buildScoreSummary(args: {
  totalEnteredPlies: number;
  legalPlies: number;
  accuratePlies: number;
  targetDepth: number;
  avgUserCpLoss: number;
  firstIllegalMessage: string | null;
  engineReplay: EngineReplayStep[];
}): string {
  if (args.totalEnteredPlies === 0) {
    return tr('training.calculationDrills.enterAtLeastOneMoveTo');
  }
  const parts: string[] = [];
  if (args.firstIllegalMessage) {
    parts.push(args.firstIllegalMessage);
  } else {
    parts.push(tr('training.calculationDrills.allPliesWereLegal', { value: args.legalPlies }));
  }
  parts.push(
    tr('training.calculationDrills.accurateDepthReachedPliesAvgLoss', { value: args.accuratePlies, value2: args.targetDepth, value3: (args.avgUserCpLoss / 100).toFixed(2) }),
  );
  const firstDeviation = args.engineReplay.find((s) => s.engineDeviated);
  if (firstDeviation) {
    parts.push(
      tr('training.calculationDrills.onPlyTheEngineDeviatedWith', { value: firstDeviation.plyIndex + 1, value2: firstDeviation.san, value3: firstDeviation.userPlannedSan ?? '—' }),
    );
  }
  return parts.join(' ');
}

/** Mine tactical & strategically critical calculation positions from an analysed game. */
export function mineCalculationDrillsFromGame(game: Game, analysis: GameAnalysis): CalculationDrill[] {
  const drills: CalculationDrill[] = [];
  const chess = new Chess(game.initial_fen);

  for (let i = 0; i < game.moves.length; i++) {
    const move = game.moves[i]!;
    const fenBefore = chess.fen();
    const plyAnalysis = analysis.plies[i];

    // Advance board after capturing fenBefore
    const applied = uciToMove(chess, move.uci);
    if (!applied) break;

    if (!plyAnalysis) continue;
    // Focus on the user's side when known
    if (game.user_color && plyAnalysis.color !== game.user_color) continue;
    if (plyAnalysis.class === 'book' || plyAnalysis.class === 'forced') continue;
    if (!plyAnalysis.best_pv || plyAnalysis.best_pv.length < 3) continue;

    const isCritical =
      plyAnalysis.turning_point ||
      plyAnalysis.class === 'blunder' ||
      plyAnalysis.class === 'miss' ||
      plyAnalysis.class === 'mistake' ||
      plyAnalysis.class === 'brilliant' ||
      plyAnalysis.class === 'great' ||
      plyAnalysis.ep_loss >= 0.08;

    if (!isCritical) continue;

    const pvSteps = buildPvSteps(fenBefore, plyAnalysis.best_pv.slice(0, 6));
    if (pvSteps.length < 3) continue;

    const isTactical =
      plyAnalysis.motifs.length > 0 ||
      (plyAnalysis.sacrificed_material ?? 0) > 0 ||
      plyAnalysis.blunder_cause === 'one_move_tactic' ||
      plyAnalysis.blunder_cause === 'mate' ||
      plyAnalysis.blunder_cause === 'hung_piece' ||
      plyAnalysis.ep_loss >= 0.15;

    const opponent = plyAnalysis.color === 'w' ? game.black.name : game.white.name;
    const moveNum = Math.ceil(move.ply / 2);
    const category: CalculationCategory = isTactical ? 'tactical' : 'strategic';
    const targetDepth = Math.min(6, Math.max(3, pvSteps.length));

    drills.push({
      id: `game:${game.id}:ply:${move.ply}`,
      title: tr('training.clockTrainer.moveVs', { value: moveNum, value2: opponent }),
      prompt: isTactical
        ? tr('training.calculationDrills.criticalTacticalMomentFromYourGame', { value: opponent })
        : tr('training.calculationDrills.criticalStrategicTurningPointFromYour', { value: opponent }),
      fen: fenBefore,
      sideToMove: plyAnalysis.color,
      category,
      source: 'game',
      difficulty: targetDepth >= 5 ? 'advanced' : targetDepth >= 4 ? 'intermediate' : 'club',
      targetDepth,
      referencePvUci: pvSteps.map((s) => s.uci),
      referencePvSan: pvSteps.map((s) => s.san),
      referenceScore: plyAnalysis.score_before,
      rating: plyAnalysis.color === 'w' ? analysis.grading.white_rating : analysis.grading.black_rating,
      themes: plyAnalysis.motifs.length > 0 ? [...plyAnalysis.motifs] : [plyAnalysis.phase, category],
      origin: {
        gameId: game.id,
        ply: move.ply,
        opponent,
        playedSan: move.san,
        mistakeClass: plyAnalysis.class,
      },
    });
  }

  return drills;
}

/** Convert a multi-move puzzle into a calculation drill. */
export function drillFromPuzzle(puzzle: Puzzle): CalculationDrill | null {
  if (!puzzle.moves || puzzle.moves.length < 2) return null;
  const chess = new Chess(puzzle.fen);
  let remainingMoves = [...puzzle.moves];

  if (puzzle.convention === 'opponent-first') {
    const setup = remainingMoves.shift();
    if (!setup || !uciToMove(chess, setup)) return null;
  }

  if (remainingMoves.length < 2) return null;
  const startFen = chess.fen();
  const pvSteps = buildPvSteps(startFen, remainingMoves.slice(0, 6));
  if (pvSteps.length < 2) return null;

  const sideToMove = chess.turn() as Color;
  const difficulty: CalculationDifficulty =
    puzzle.rating >= 1800 ? 'advanced' : puzzle.rating >= 1350 ? 'intermediate' : 'club';

  return {
    id: `puzzle:${puzzle.id}`,
    title: puzzle.origin
      ? tr('training.calculationDrills.gameTacticVs', { value: puzzle.origin.opponent })
      : tr('training.calculationDrills.tacticalCalculation', { value: puzzle.rating }),
    prompt: tr('training.calculationDrills.visualizeTheCompletePlyForcingSequence', { value: pvSteps.length }),
    fen: startFen,
    sideToMove,
    category: 'tactical',
    source: 'puzzle',
    difficulty,
    targetDepth: Math.min(6, Math.max(3, pvSteps.length)),
    referencePvUci: pvSteps.map((s) => s.uci),
    referencePvSan: pvSteps.map((s) => s.san),
    referenceScore: { kind: 'cp', value: 250 },
    themes: puzzle.themes.slice(0, 4),
    origin: puzzle.origin
      ? {
          gameId: puzzle.origin.game_id,
          ply: puzzle.origin.ply,
          opponent: puzzle.origin.opponent,
          mistakeClass: puzzle.origin.mistake_class,
        }
      : undefined,
  };
}

/** Load calculation drills from the user's analysed games, puzzles, and curated positions. */
export async function loadCalculationDrills(source: AppSource): Promise<CalculationDrill[]> {
  const seenFens = new Set<string>();
  const result: CalculationDrill[] = [];

  const pushUnique = (drill: CalculationDrill) => {
    const key = drill.fen.split(' ').slice(0, 4).join(' ');
    if (seenFens.has(key)) return;
    seenFens.add(key);
    result.push(drill);
  };

  // 1. Mine from analysed user games
  try {
    const rows = await source.listLibrary({ analysed_only: true, sort: 'newest_first', limit: 25 });
    for (const row of rows) {
      if (result.length >= 20) break;
      try {
        const [game, analysis] = await Promise.all([source.getGame(row.id), source.getAnalysis(row.id)]);
        const mined = mineCalculationDrillsFromGame(game, analysis);
        for (const drill of mined.slice(0, 3)) pushUnique(drill);
      } catch {
        // Skip games whose analysis cannot be loaded
      }
    }
  } catch {
    // Archive may be unavailable in minimal test sources
  }

  // 2. Pull multi-move tactical puzzles
  try {
    const puzzles = await source.listPuzzles({ limit: 20 });
    for (const puzzle of puzzles) {
      const drill = drillFromPuzzle(puzzle);
      if (drill) pushUnique(drill);
    }
  } catch {
    // Puzzles may be empty
  }

  // 3. Always include curated tactical & strategic drills
  for (const drill of CURATED_CALCULATION_DRILLS) {
    pushUnique(drill);
  }

  return result;
}

export function calculationResult(drill: CalculationDrill, report: CalculationScoreReport): TrainingResult {
  return {
    id: crypto.randomUUID(),
    section: 'calculation',
    drill_id: drill.id,
    game_id: drill.origin?.gameId ?? null,
    ply: drill.origin?.ply ?? null,
    solved: null,
    score: report.overallScore,
    elapsed_ms: null,
    details: { accurate_plies: report.accuratePlies, legality: report.legalityScore },
    finished_at: Date.now(),
  };
}
