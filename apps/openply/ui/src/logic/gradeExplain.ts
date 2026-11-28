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
import { needsRefinement } from './refine';
import { DEFAULT_DEPTHS } from './engine';

export interface GradeChange {
  ply: number;
  fromClass: MoveClass;
  toClass: MoveClass;
  fromDepth: number;
  toDepth: number;
  fromEpLoss: number;
  toEpLoss: number;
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
  positionDepth: number;
  analysisDepth: number;
  sourceLabel: string;
  sourceDetail: string;
  provisional: boolean;
  gradeChange: GradeChange | null;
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
        title: 'Missed decisive / tactical opportunity',
        detail: `Lost ${pct}% expected points and missed a winning or forced tactical continuation (${rulesVersion}).`,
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
  settings: Pick<ReviewSettings, 'engine_depths'>,
): GradeExplanation | null {
  if (ply < 1) return null;
  const p = bundle.analysis.plies[ply - 1];
  if (!p) return null;
  const pos = bundle.positions[ply - 1] ?? null;

  const scoreBeforeWhite = toWhitePov(p.score_before, p.color);
  const scoreAfterWhite = toWhitePov(p.score_after, p.color);
  const maxDepth = settings.engine_depths?.maximum ?? DEFAULT_DEPTHS.maximum;
  const provisional =
    needsRefinement(bundle.analysis, maxDepth) ||
    analysisLive?.status === 'running' ||
    analysisLive?.status === 'queued';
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
    positionDepth: pos?.depth || bundle.analysis.depth,
    analysisDepth: bundle.analysis.depth,
    sourceLabel: src.label,
    sourceDetail: src.detail,
    provisional,
    gradeChange,
  };
}
