import type { AnalysisLive } from '../state/store';
import type {
  EvaluationSource,
  MoveClass,
  PlyAnalysis,
  PlyPosition,
  ReviewBundle,
  ReviewSettings,
  Score,
} from '../data/types';
import { formatScore, toWhitePov } from './evalmath';
import { targetDepth } from './queue';

/** Depth and provider of one stored position evaluation. */
export interface EvalSnapshot {
  depth: number;
  source: EvaluationSource | null;
}

export interface GradeChange {
  ply: number;
  fromClass: MoveClass;
  toClass: MoveClass;
  /** Stored analysis (pass) depth before and after the change. */
  fromDepth: number;
  toDepth: number;
  fromEpLoss: number;
  toEpLoss: number;
  /**
   * A grade reads two evaluations: the position before the move (best line, alternatives) and the
   * position after it (the reply). These record each one at the old and the new pass, so the card
   * can say which of them moved; a deep cloud eval on one side does not freeze the other.
   */
  beforeFrom?: EvalSnapshot | null;
  beforeTo?: EvalSnapshot | null;
  afterFrom?: EvalSnapshot | null;
  afterTo?: EvalSnapshot | null;
}

export interface GradeExplanation {
  ply: number;
  san: string;
  cls: MoveClass;
  overriddenBand: MoveClass | null;
  rulesVersion: string;
  epLoss: number;
  epLossPct: number;
  epBefore: number;
  epAfter: number;
  moveAccuracy: number;
  scoreBeforeWhite: Score;
  scoreAfterWhite: Score;
  scoreBeforeText: string;
  scoreAfterText: string;
  ruleTitle: string;
  ruleDetail: string;
  /** Real depth of the evaluation of the position before the move. */
  positionDepth: number;
  analysisDepth: number;
  sourceLabel: string;
  sourceDetail: string;
  /** The position after the move; null at the end of the game (no stored evaluation shown). */
  afterDepth: number | null;
  afterSourceLabel: string | null;
  /** A running pass can still change this grade (one of its two evaluations is below its target). */
  provisional: boolean;
  gradeChange: GradeChange | null;
  /** Which evaluation moved when the grade changed; null without a change. */
  changeReason: string | null;
}

/** Evaluation behind position `index` of the bundle (index i = before ply i + 1). */
export function evalSnapshotAt(bundle: Pick<ReviewBundle, 'positions'>, index: number): EvalSnapshot | null {
  const pos = bundle.positions[index];
  return pos ? { depth: pos.depth, source: pos.source ?? null } : null;
}

function sameSnapshot(a: EvalSnapshot | null | undefined, b: EvalSnapshot | null | undefined): boolean {
  return (a?.depth ?? null) === (b?.depth ?? null) && (a?.source ?? null) === (b?.source ?? null);
}

function describeSnapshot(e: EvalSnapshot): string {
  return `depth ${e.depth || '?'} (${sourceDescription(e.source).label})`;
}

/** Plain-language account of which side of the move was re-evaluated. */
export function describeGradeChange(change: GradeChange, san: string): string | null {
  if (change.beforeTo === undefined && change.afterTo === undefined) return null;
  const parts: string[] = [];
  const beforeMoved = !sameSnapshot(change.beforeFrom, change.beforeTo);
  const afterMoved = !sameSnapshot(change.afterFrom, change.afterTo);
  if (change.beforeTo) {
    parts.push(
      beforeMoved
        ? `The position before ${san} was re-evaluated: ${change.beforeFrom ? describeSnapshot(change.beforeFrom) : 'no evaluation'} → ${describeSnapshot(change.beforeTo)}.`
        : `The position before ${san} kept its ${describeSnapshot(change.beforeTo)} evaluation; it was not searched again.`,
    );
  }
  if (change.afterTo) {
    parts.push(
      afterMoved
        ? `The position after ${san} was re-evaluated: ${change.afterFrom ? describeSnapshot(change.afterFrom) : 'no evaluation'} → ${describeSnapshot(change.afterTo)}.`
        : `The position after ${san} kept its ${describeSnapshot(change.afterTo)} evaluation.`,
    );
  }
  if (!beforeMoved && afterMoved) parts.push('The grade reads both, so the reply’s deeper score moved it.');
  else if (beforeMoved && !afterMoved) parts.push('The deeper look at the alternatives moved it.');
  else if (!beforeMoved && !afterMoved) parts.push('Neither evaluation changed; the grade was recomputed from the stored lines.');
  return parts.join(' ');
}

function sourceDescription(source: EvaluationSource | null | undefined): { label: string; detail: string } {
  switch (source) {
    case 'lichess':
      return { label: 'Lichess cloud', detail: 'Evaluated from Lichess cloud analysis cache.' };
    case 'cdb':
      return { label: 'chessdb.cn', detail: 'Evaluated from chessdb.cn cloud query.' };
    case 'cloud':
      return { label: 'Cloud eval', detail: 'Evaluated from a cloud analysis database.' };
    case 'wasm':
      return { label: 'Browser WASM', detail: 'Evaluated in-browser using Stockfish WASM.' };
    case 'desktop':
      return { label: 'Local engine', detail: 'Evaluated locally by your configured UCI engine.' };
    default:
      return { label: 'Local engine', detail: 'Evaluated locally by the review engine.' };
  }
}

function ruleForPly(p: PlyAnalysis, pos: PlyPosition | null, rulesVersion: string): { title: string; detail: string } {
  const pct = (p.ep_loss * 100).toFixed(1);
  const second = pos?.lines[1];
  const gapPct = second ? ((p.ep_before - (p.ep_if_best ?? p.ep_before)) >= 0 ? null : null) : null;
  void gapPct;

  switch (p.class) {
    case 'forced':
      return {
        title: 'Forced move precedence',
        detail: `Only ${pos?.legal_moves ?? 1} legal move existed in this position, overriding loss-band grading.`,
      };
    case 'book':
      return {
        title: 'Opening book rule',
        detail: 'Position remains in the bundled opening book, overriding loss-band grading.',
      };
    case 'brilliant':
      return {
        title: 'Sound sacrifice (Brilliant rule)',
        detail: `Sacrificed ${p.sacrificed_material ?? 2}+ pawn units while staying within 2.0% EP of best and not worse afterward.`,
      };
    case 'great':
      return {
        title: 'Critical / only-good-move rule',
        detail: 'Within 2.0% EP of best while the second-best engine alternative drops significantly or crosses an outcome band.',
      };
    case 'miss':
      return {
        title: 'Missed opportunity',
        detail: `The Miss rule overrode the loss band after a ${pct}% expected-points loss (${rulesVersion}).`,
      };
    case 'best':
      return {
        title: 'Engine top choice',
        detail: `Matches the engine's first choice (or an identical-score transposition) with ${pct}% expected-points loss.`,
      };
    case 'excellent':
      return {
        title: 'Loss band: Excellent (≤ 2.0% EP)',
        detail: `Not the engine's top move, with expected-points loss of ${pct}% (≤ 2.0% threshold).`,
      };
    case 'good':
      return {
        title: 'Loss band: Good (2.0% – 5.0% EP)',
        detail: `Expected-points loss of ${pct}% falls in the Good band (2.0%–5.0%).`,
      };
    case 'inaccuracy':
      return {
        title: 'Loss band: Inaccuracy (5.0% – 10.0% EP)',
        detail: `Expected-points loss of ${pct}% falls in the Inaccuracy band (5.0%–10.0%).`,
      };
    case 'mistake':
      return {
        title: 'Loss band: Mistake (10.0% – 20.0% EP)',
        detail: `Expected-points loss of ${pct}% falls in the Mistake band (10.0%–20.0%).`,
      };
    case 'blunder':
      return {
        title: 'Loss band: Blunder (> 20.0% EP)',
        detail: `Expected-points loss of ${pct}% exceeds the 20.0% mistake threshold (or walks into a short forced mate).`,
      };
  }
}

export function explainGrade(
  bundle: ReviewBundle,
  ply: number,
  gradeChange: GradeChange | null,
  analysisLive: AnalysisLive | null,
  settings: Pick<ReviewSettings, 'engine_depths'> & Partial<Pick<ReviewSettings, 'analysis_depth'>>,
): GradeExplanation | null {
  if (ply < 1) return null;
  const p = bundle.analysis.plies[ply - 1];
  if (!p) return null;
  const pos = bundle.positions[ply - 1] ?? null;
  const after = bundle.positions[ply] ?? null;

  const scoreBeforeWhite = toWhitePov(p.score_before, p.color);
  const scoreAfterWhite = toWhitePov(p.score_after, p.color);
  const positionDepth = pos?.depth || bundle.analysis.depth;
  const afterDepth = after ? after.depth || bundle.analysis.depth : null;
  // Only a pass that is actually queued or running can change the grade, and only when one of the
  // two evaluations it reads is shallower than where that pass is going. A stored analysis below
  // the configured maximum is finished, not refining: Deepen is the way further.
  const busy =
    analysisLive?.status === 'queued' || analysisLive?.status === 'running' || analysisLive?.status === 'partial';
  const goal = busy ? targetDepth(analysisLive.target ?? settings.analysis_depth ?? 'maximum', settings.engine_depths) : 0;
  const provisional = busy && Math.min(positionDepth, afterDepth ?? Infinity) < goal;
  const { title, detail } = ruleForPly(p, pos, bundle.analysis.grading.rules_version);
  const src = sourceDescription(pos?.source);

  return {
    ply: p.ply,
    san: p.san,
    cls: p.class,
    overriddenBand: p.overridden_band,
    rulesVersion: bundle.analysis.grading.rules_version,
    epLoss: p.ep_loss,
    epLossPct: p.ep_loss * 100,
    epBefore: p.ep_before,
    epAfter: p.ep_after,
    moveAccuracy: p.move_accuracy,
    scoreBeforeWhite,
    scoreAfterWhite,
    scoreBeforeText: formatScore(scoreBeforeWhite),
    scoreAfterText: formatScore(scoreAfterWhite),
    ruleTitle: title,
    ruleDetail: detail,
    positionDepth,
    analysisDepth: bundle.analysis.depth,
    sourceLabel: src.label,
    sourceDetail: src.detail,
    afterDepth,
    afterSourceLabel: after ? sourceDescription(after.source).label : null,
    provisional,
    gradeChange,
    changeReason: gradeChange ? describeGradeChange(gradeChange, p.san) : null,
  };
}
