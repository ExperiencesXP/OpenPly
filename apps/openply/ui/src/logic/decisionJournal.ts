import { Chess } from 'chess.js';
import { playUci } from '../data/chessutil';
import type { Color, MoveClass, ReviewBundle, Score, Span } from '../data/types';

export type EvalAssessment = 'winning' | 'better' | 'equal' | 'worse' | 'losing';
export type ConfidenceLevel = 1 | 2 | 3 | 4 | 5;
export type DecisionTag = 'defense' | 'tactics' | 'attack' | 'positional' | 'endgame';

export const EVAL_OPTIONS: { id: EvalAssessment; label: string; short: string }[] = [
  { id: 'winning', label: 'Winning', short: '++' },
  { id: 'better', label: 'Better', short: '+' },
  { id: 'equal', label: 'Equal', short: '=' },
  { id: 'worse', label: 'Worse', short: '−' },
  { id: 'losing', label: 'Losing', short: '−−' },
];

export const CONFIDENCE_OPTIONS: { level: ConfidenceLevel; label: string; expected: number }[] = [
  { level: 1, label: '20% · Guessing', expected: 0.2 },
  { level: 2, label: '40% · Low', expected: 0.4 },
  { level: 3, label: '60% · Moderate', expected: 0.6 },
  { level: 4, label: '80% · High', expected: 0.8 },
  { level: 5, label: '95% · Certain', expected: 0.95 },
];

export const DECISION_TAGS: { id: DecisionTag; label: string }[] = [
  { id: 'defense', label: 'Defense' },
  { id: 'tactics', label: 'Tactics' },
  { id: 'attack', label: 'Attack' },
  { id: 'positional', label: 'Positional' },
  { id: 'endgame', label: 'Endgame' },
];

/**
 * One persisted decision-journal entry. Wire format matches `openply_core::archive::DecisionEntry`.
 */
export interface DecisionEntry {
  id: string;
  gameId: string;
  ply: number;
  fen: string;
  color: Color;
  userEval: EvalAssessment;
  candidateUci: string;
  candidateSan: string;
  confidence: ConfidenceLevel;
  reasoning: string;
  tags: string[];
  revealedAt?: number | null;
  engineBestUci?: string | null;
  engineBestSan?: string | null;
  engineEvalCp?: number | null;
  engineEvalLabel?: EvalAssessment | null;
  playedUci?: string | null;
  playedSan?: string | null;
  playedClass?: MoveClass | null;
  coachSummary?: string | null;
  matchedBest?: boolean | null;
  evalAccurate?: boolean | null;
  missedDefense: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface DecisionDraft {
  gameId: string;
  ply: number;
  fen: string;
  color: Color;
  userEval: EvalAssessment;
  candidateUci: string;
  candidateSan: string;
  confidence: ConfidenceLevel;
  reasoning: string;
  tags: string[];
}

export interface DecisionJournalState {
  open: boolean;
  tab: 'entry' | 'calibration' | 'history';
  /** While true and the current ply has no revealed entry yet, engine grades/evals/arrows stay hidden. */
  blind: boolean;
  draft: DecisionDraft | null;
  activeEntry: DecisionEntry | null;
  entries: DecisionEntry[];
  error: string | null;
}

export interface ConfidenceBucket {
  level: ConfidenceLevel;
  label: string;
  expectedPct: number;
  count: number;
  moveHitPct: number | null;
  evalHitPct: number | null;
}

export interface CalibrationPattern {
  id: string;
  tone: 'warn' | 'good' | 'info';
  title: string;
  detail: string;
}

export interface CalibrationReport {
  totalEntries: number;
  revealedEntries: number;
  moveHitRate: number | null;
  evalAccuracyRate: number | null;
  expectedConfidence: number | null;
  actualAccuracy: number | null;
  /** Positive = overconfident, negative = underconfident. */
  calibrationGap: number | null;
  overconfidenceCount: number;
  missedDefenseCount: number;
  missedDefenseRate: number | null;
  optimismBiasCount: number;
  pessimismBiasCount: number;
  buckets: ConfidenceBucket[];
  patterns: CalibrationPattern[];
}

export function isJournalBlind(state: { decisionJournal?: DecisionJournalState | null }): boolean {
  const j = state.decisionJournal;
  return Boolean(j && j.open && j.blind && !j.activeEntry?.revealedAt);
}

export function evalRank(e: EvalAssessment): number {
  switch (e) {
    case 'losing': return 0;
    case 'worse': return 1;
    case 'equal': return 2;
    case 'better': return 3;
    case 'winning': return 4;
  }
}

export function evalLabelText(e: EvalAssessment): string {
  return EVAL_OPTIONS.find((o) => o.id === e)?.label ?? e;
}

export function expectedForConfidence(level: ConfidenceLevel): number {
  return CONFIDENCE_OPTIONS.find((o) => o.level === level)?.expected ?? 0.6;
}

/** Convert a mover-POV engine Score into one of the 5 human evaluation bands + cp-equivalent. */
export function classifyEvalScore(score: Score): { label: EvalAssessment; cp: number } {
  const cp = score.kind === 'mate'
    ? (score.value > 0 ? 10000 - score.value * 100 : -10000 - score.value * 100)
    : score.value;
  if (score.kind === 'mate') {
    return { label: score.value > 0 ? 'winning' : 'losing', cp };
  }
  if (cp >= 200) return { label: 'winning', cp };
  if (cp >= 70) return { label: 'better', cp };
  if (cp > -70) return { label: 'equal', cp };
  if (cp > -200) return { label: 'worse', cp };
  return { label: 'losing', cp };
}

/** Parse either UCI (`e2e4`, `e7e8q`) or SAN (`Nf3`, `O-O`) in `fen`. */
export function parseCandidateMove(fen: string, input: string): { uci: string; san: string } | null {
  const clean = input.trim();
  if (!clean) return null;
  if (/^[a-h][1-8][a-h][1-8][qrbn]?$/i.test(clean)) {
    const played = playUci(fen, clean.toLowerCase());
    if (!played) return null;
    return { uci: clean.toLowerCase(), san: played.move.san };
  }
  try {
    const chess = new Chess(fen);
    const m = chess.move(clean);
    if (!m) return null;
    return { uci: `${m.from}${m.to}${m.promotion ?? ''}`, san: m.san };
  } catch {
    return null;
  }
}

export function createDraftForPly(bundle: ReviewBundle, ply: number): DecisionDraft | null {
  const targetPly = ply >= 1 ? ply : 1;
  const pos = bundle.positions[targetPly - 1];
  const move = bundle.game.moves[targetPly - 1];
  if (!pos || !move) return null;
  const color: Color = pos.fen_before.split(' ')[1] === 'b' ? 'b' : 'w';
  return {
    gameId: bundle.game.id,
    ply: targetPly,
    fen: pos.fen_before,
    color,
    userEval: 'equal',
    candidateUci: '',
    candidateSan: '',
    confidence: 3,
    reasoning: '',
    tags: [],
  };
}

function spansPlainText(spans: readonly Span[]): string {
  return spans
    .map((s) => {
      if (s.kind === 'text') return s.text;
      if (s.kind === 'move') return s.san;
      if (s.kind === 'square') return s.square;
      if (s.kind === 'eval') return s.text;
      return '';
    })
    .join('')
    .trim();
}

const DEFENSE_KEYWORDS = /\b(defen[cs]e|defend|protect|save|threat|mate|check|fork|pin|hang|hanging|blunder|only move|holds?)\b/i;

/**
 * Compare the user's pre-reveal assessment against the engine & coach for `draft.ply`,
 * returning a persisted `DecisionEntry` ready to store in the learning record.
 */
export function compareDecisionWithCoach(
  draft: DecisionDraft,
  bundle: ReviewBundle,
  now = Date.now(),
): DecisionEntry {
  const idx = draft.ply - 1;
  const an = bundle.analysis.plies[idx] ?? null;
  const pos = bundle.positions[idx] ?? null;
  const note = bundle.coach[idx] ?? null;
  const move = bundle.game.moves[idx] ?? null;

  const bestLine = pos?.lines[0] ?? null;
  const engineBestUci = an?.best_uci ?? bestLine?.uci ?? null;
  const engineBestSan =
    bestLine?.pv_san[0] ??
    (engineBestUci && pos ? playUci(pos.fen_before, engineBestUci)?.move.san ?? engineBestUci : null);

  const scoreBefore = an?.score_before ?? bestLine?.score ?? null;
  const classified = scoreBefore ? classifyEvalScore(scoreBefore) : null;

  // Match if exact engine best OR an equally strong multi-PV line (within 25 cp of best).
  const matchedBest = engineBestUci != null && (
    draft.candidateUci === engineBestUci ||
    Boolean(
      pos &&
      bestLine &&
      bestLine.score.kind === 'cp' &&
      pos.lines.some(
        (line) =>
          line.uci === draft.candidateUci &&
          line.score.kind === 'cp' &&
          bestLine.score.value - line.score.value <= 25,
      ),
    )
  );

  const evalAccurate = classified ? draft.userEval === classified.label : null;

  const coachHeadline = note ? spansPlainText(note.headline) : '';
  const coachWhy = note ? spansPlainText(note.why) : '';
  const coachBetter = note ? spansPlainText(note.better) : '';
  const coachCombined = [coachHeadline, coachWhy, coachBetter].filter(Boolean).join(' ');

  // Detect whether this decision involved missing a defensive resource.
  const isDefensiveContext =
    draft.tags.includes('defense') ||
    (classified != null && (classified.label === 'worse' || classified.label === 'losing')) ||
    (an != null && (an.class === 'great' || an.class === 'blunder' || an.class === 'mistake') &&
      ((an.score_after.kind === 'mate' && an.score_after.value < 0) ||
       (an.score_after.kind === 'cp' && an.score_after.value <= -150))) ||
    DEFENSE_KEYWORDS.test(coachCombined);

  const missedDefense = Boolean(
    isDefensiveContext &&
    !matchedBest &&
    (evalAccurate === false || !matchedBest),
  );

  const summaryParts: string[] = [];
  if (matchedBest) {
    summaryParts.push(`Your candidate ${draft.candidateSan} matched the engine's best move.`);
  } else if (engineBestSan) {
    summaryParts.push(`You chose ${draft.candidateSan}; the engine preferred ${engineBestSan}.`);
  }
  if (classified) {
    if (evalAccurate) {
      summaryParts.push(`Your evaluation (${evalLabelText(draft.userEval)}) matched the engine.`);
    } else {
      const dir = evalRank(draft.userEval) > evalRank(classified.label) ? 'too optimistic' : 'too pessimistic';
      summaryParts.push(`Eval was ${dir}: you assessed ${evalLabelText(draft.userEval)} vs engine ${evalLabelText(classified.label)}.`);
    }
  }
  if (missedDefense) {
    summaryParts.push('Defensive resource missed.');
  }
  if (coachHeadline) {
    summaryParts.push(`Coach: ${coachHeadline}`);
  }

  return {
    id: `${draft.gameId}:${draft.ply}`,
    gameId: draft.gameId,
    ply: draft.ply,
    fen: draft.fen,
    color: draft.color,
    userEval: draft.userEval,
    candidateUci: draft.candidateUci,
    candidateSan: draft.candidateSan,
    confidence: draft.confidence,
    reasoning: draft.reasoning.trim(),
    tags: draft.tags.slice(),
    revealedAt: now,
    engineBestUci,
    engineBestSan,
    engineEvalCp: classified?.cp ?? null,
    engineEvalLabel: classified?.label ?? null,
    playedUci: move?.uci ?? an?.uci ?? null,
    playedSan: move?.san ?? an?.san ?? null,
    playedClass: an?.class ?? null,
    coachSummary: summaryParts.join(' '),
    matchedBest,
    evalAccurate,
    missedDefense,
    createdAt: now,
    updatedAt: now,
  };
}

/**
 * Aggregate persistent decision-journal entries into a longitudinal calibration report,
 * surfacing chronic overconfidence, repeatedly missed defensive resources, and eval biases.
 */
export function computeCalibrationReport(entries: readonly DecisionEntry[]): CalibrationReport {
  const revealed = entries.filter((e) => e.revealedAt != null);
  const buckets: ConfidenceBucket[] = CONFIDENCE_OPTIONS.map((opt) => {
    const group = revealed.filter((e) => e.confidence === opt.level);
    const moveScored = group.filter((e) => e.matchedBest != null);
    const evalScored = group.filter((e) => e.evalAccurate != null);
    return {
      level: opt.level,
      label: opt.label,
      expectedPct: Math.round(opt.expected * 100),
      count: group.length,
      moveHitPct: moveScored.length > 0
        ? Math.round((moveScored.filter((e) => e.matchedBest).length / moveScored.length) * 100)
        : null,
      evalHitPct: evalScored.length > 0
        ? Math.round((evalScored.filter((e) => e.evalAccurate).length / evalScored.length) * 100)
        : null,
    };
  });

  if (revealed.length === 0) {
    return {
      totalEntries: entries.length,
      revealedEntries: 0,
      moveHitRate: null,
      evalAccuracyRate: null,
      expectedConfidence: null,
      actualAccuracy: null,
      calibrationGap: null,
      overconfidenceCount: 0,
      missedDefenseCount: 0,
      missedDefenseRate: null,
      optimismBiasCount: 0,
      pessimismBiasCount: 0,
      buckets,
      patterns: [],
    };
  }

  const moveScored = revealed.filter((e) => e.matchedBest != null);
  const evalScored = revealed.filter((e) => e.evalAccurate != null);
  const moveHitRate = moveScored.length > 0
    ? moveScored.filter((e) => e.matchedBest).length / moveScored.length
    : null;
  const evalAccuracyRate = evalScored.length > 0
    ? evalScored.filter((e) => e.evalAccurate).length / evalScored.length
    : null;

  const expectedConfidence =
    revealed.reduce((sum, e) => sum + expectedForConfidence(e.confidence), 0) / revealed.length;

  // Composite actual accuracy per entry: average of move match & eval accuracy when both exist.
  const entryScores = revealed.map((e) => {
    const parts: number[] = [];
    if (e.matchedBest != null) parts.push(e.matchedBest ? 1 : 0);
    if (e.evalAccurate != null) parts.push(e.evalAccurate ? 1 : 0);
    return parts.length > 0 ? parts.reduce((a, b) => a + b, 0) / parts.length : 0;
  });
  const actualAccuracy = entryScores.reduce((a, b) => a + b, 0) / entryScores.length;
  const calibrationGap = expectedConfidence - actualAccuracy;

  const highConf = revealed.filter((e) => e.confidence >= 4);
  const overconfidenceCount = highConf.filter(
    (e) => e.matchedBest === false || e.evalAccurate === false,
  ).length;

  const missedDefenseCount = revealed.filter((e) => e.missedDefense).length;
  const missedDefenseRate = missedDefenseCount / revealed.length;

  let optimismBiasCount = 0;
  let pessimismBiasCount = 0;
  for (const e of revealed) {
    if (!e.engineEvalLabel) continue;
    const diff = evalRank(e.userEval) - evalRank(e.engineEvalLabel);
    if (diff > 0) optimismBiasCount++;
    else if (diff < 0) pessimismBiasCount++;
  }

  const patterns: CalibrationPattern[] = [];

  if (
    (revealed.length >= 3 && calibrationGap >= 0.15) ||
    (highConf.length >= 2 && overconfidenceCount / highConf.length >= 0.5)
  ) {
    patterns.push({
      id: 'overconfidence',
      tone: 'warn',
      title: 'Chronic overconfidence',
      detail: `Average confidence is ${Math.round(expectedConfidence * 100)}% vs ${Math.round(actualAccuracy * 100)}% actual accuracy (${overconfidenceCount} high-confidence miss${overconfidenceCount === 1 ? '' : 'es'}). Pause to check opponent replies before trusting a first instinct.`,
    });
  } else if (revealed.length >= 3 && calibrationGap <= -0.15) {
    patterns.push({
      id: 'underconfidence',
      tone: 'info',
      title: 'Underconfident intuition',
      detail: `Your actual accuracy (${Math.round(actualAccuracy * 100)}%) exceeds your stated confidence (${Math.round(expectedConfidence * 100)}%). Your candidate selection is stronger than you think.`,
    });
  } else if (revealed.length >= 3 && Math.abs(calibrationGap) < 0.12) {
    patterns.push({
      id: 'well-calibrated',
      tone: 'good',
      title: 'Well-calibrated judgment',
      detail: `Stated confidence (${Math.round(expectedConfidence * 100)}%) closely tracks actual accuracy (${Math.round(actualAccuracy * 100)}%).`,
    });
  }

  if (missedDefenseCount >= 2 || (revealed.length >= 3 && missedDefenseRate >= 0.3)) {
    patterns.push({
      id: 'missed-defense',
      tone: 'warn',
      title: 'Repeatedly missing defensive resources',
      detail: `${missedDefenseCount} of ${revealed.length} logged decisions (${Math.round(missedDefenseRate * 100)}%) missed a defensive resource or underestimated opponent threats.`,
    });
  }

  if (optimismBiasCount >= 2 && optimismBiasCount >= pessimismBiasCount * 2) {
    patterns.push({
      id: 'optimism-bias',
      tone: 'warn',
      title: 'Optimism bias in evaluation',
      detail: `You rated your position higher than the engine in ${optimismBiasCount} of ${revealed.length} entries. Double-check king safety and loose pieces before claiming an edge.`,
    });
  } else if (pessimismBiasCount >= 2 && pessimismBiasCount >= optimismBiasCount * 2) {
    patterns.push({
      id: 'pessimism-bias',
      tone: 'info',
      title: 'Pessimism bias in evaluation',
      detail: `You rated your position lower than the engine in ${pessimismBiasCount} of ${revealed.length} entries.`,
    });
  }

  return {
    totalEntries: entries.length,
    revealedEntries: revealed.length,
    moveHitRate,
    evalAccuracyRate,
    expectedConfidence,
    actualAccuracy,
    calibrationGap,
    overconfidenceCount,
    missedDefenseCount,
    missedDefenseRate,
    optimismBiasCount,
    pessimismBiasCount,
    buckets,
    patterns,
  };
}
