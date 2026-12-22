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

export interface GradeChange {
  ply: number;
  fromClass: MoveClass;
  toClass: MoveClass;
  /** Stored analysis (pass) depth before and after the change. */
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
  /** Real depth of the evaluation of the position before the move. */
  positionDepth: number;
  analysisDepth: number;
  sourceLabel: string;
  sourceDetail: string;
  /** Set when the evaluation is a cloud one deeper than the local analysis around it. */
  cloudNote: string | null;
  /** The loss-band cutoff the move sits on, when it is within the boundary margin of one. */
  boundary: BoundaryExplanation | null;
  /** A running pass can still change this grade (one of its two evaluations is below its target). */
  provisional: boolean;
  gradeChange: GradeChange | null;
}

export interface BoundaryExplanation {
  lossPct: number;
  cutoffPct: number;
  below: MoveClass;
  above: MoveClass;
  /** Depth both evaluations behind the grade reached, when past the analysis depth (the re-check). */
  checkedDepth: number | null;
}

function isCloud(source: EvaluationSource | null | undefined): boolean {
  return source === 'lichess' || source === 'cdb' || source === 'cloud';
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

/** The rules that decide by forced mates or by material instead of the loss band. */
function specialRule(p: PlyAnalysis, pct: string): { title: string; detail: string } | null {
  if (!['good', 'excellent', 'inaccuracy', 'mistake', 'miss', 'blunder'].includes(p.class)) return null;
  const before = p.score_before;
  const after = p.score_after;
  if (after.kind === 'mate' && after.value < 0 && !(before.kind === 'mate' && before.value < 0)) {
    return {
      title: 'Allows a forced mate',
      detail: `The move lets the opponent force mate in ${-after.value}. How bad that is depends on the length of the mate and on how lost the position already was.`,
    };
  }
  if (before.kind === 'mate' && before.value > 0 && !(after.kind === 'mate' && after.value > 0 && after.value <= before.value)) {
    return after.kind === 'mate'
      ? {
          title: 'A slower mate',
          detail: `There was a mate in ${before.value}; the move still wins, with mate in ${after.value}.`,
        }
      : {
          title: 'A forced mate given up',
          detail: `There was a mate in ${before.value}. Letting a mate in three or less go is always a Miss; a longer one only when the win goes with it.`,
        };
  }
  if (before.kind !== 'cp' || after.kind !== 'cp' || p.class !== 'mistake') return null;
  if (p.overridden_band === 'blunder') {
    return {
      title: 'A big loss without losing material',
      detail: `Expected-points loss of ${pct}% is beyond the Mistake band, but the engine's reply wins no material. A Blunder does.`,
    };
  }
  return p.overridden_band
    ? {
        title: 'Material lost in a lost position',
        detail: `The position was already lost, so expected points fell only ${pct}%, but the move gives up at least two pawns' worth of material.`,
      }
    : null;
}

function ruleForPly(p: PlyAnalysis, pos: PlyPosition | null, rulesVersion: string): { title: string; detail: string } {
  const pct = (p.ep_loss * 100).toFixed(1);
  const special = specialRule(p, pct);
  if (special) return special;

  switch (p.class) {
    case 'forced':
      return {
        title: 'Forced move precedence',
        detail: `Only ${pos?.legal_moves ?? 1} legal move existed in this position, overriding loss-band grading.`,
      };
    case 'book':
      return {
        title: 'Opening book rule',
        detail: 'The move stays in known opening positions, overriding loss-band grading.',
      };
    case 'brilliant': {
      const cost = p.sacrificed_material;
      const offer = cost && cost > 0
        ? `The opponent could accept the offer and gain ${cost} pawn${cost === 1 ? '' : 's'} in material.`
        : 'The move offers material.';
      return {
        title: 'Sound sacrifice (Brilliant rule)',
        detail: `${offer} The engine rates the move best or nearly best, and the position stays playable.`,
      };
    }
    case 'great':
      return {
        title: 'Critical / only-good-move rule',
        detail: 'Within 2.0% EP of best, and critical: the alternatives drop significantly or cross an outcome band, or the move punishes a big mistake by the opponent.',
      };
    case 'miss':
      return {
        title: 'Missed opportunity',
        detail: `The opponent's error gave you a chance and the move let it go: ${pct}% expected-points loss (${rulesVersion}).`,
      };
    case 'best':
      return {
        title: 'Engine top choice',
        detail: `The engine's first choice, or a move it rates as good to within a tenth of a pawn (${pct}% expected-points loss).`,
      };
    case 'excellent':
      return p.ep_loss > 0.02 + 1e-9
        ? {
            title: 'Loss band: Excellent (decided position)',
            detail: `The game was already decided before the move, so an expected-points loss of ${pct}% (≤ 4.0%) is still Excellent.`,
          }
        : {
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
        detail: `Expected-points loss of ${pct}% exceeds the 20.0% mistake threshold, and the move costs material.`,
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
  const shallowest = Math.min(positionDepth, afterDepth ?? Infinity);
  const provisional = busy && shallowest < goal;
  const checked = Number.isFinite(shallowest) ? shallowest : 0;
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
    cloudNote: isCloud(pos?.source) && positionDepth > bundle.analysis.depth ? `${src.label} evaluation, deeper than the rest of the analysis` : null,
    boundary: p.boundary
      ? {
          lossPct: p.boundary.loss * 100,
          cutoffPct: p.boundary.cutoff * 100,
          below: p.boundary.below,
          above: p.boundary.above,
          checkedDepth: checked > bundle.analysis.depth ? checked : null,
        }
      : null,
    provisional,
    gradeChange,
  };
}
