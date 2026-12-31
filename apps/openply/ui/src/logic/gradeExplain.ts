import { formatDecimal, t as tr, tn } from '../i18n';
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
      return { label: tr('boardView.gradeExplain.lichessCloud'), detail: tr('boardView.gradeExplain.evaluatedFromLichessCloudAnalysisCache') };
    case 'cdb':
      return { label: 'chessdb.cn', detail: tr('boardView.gradeExplain.evaluatedFromChessdbCnCloudQuery') };
    case 'cloud':
      return { label: tr('boardView.gradeExplain.cloudEval'), detail: tr('boardView.gradeExplain.evaluatedFromACloudAnalysisDatabase') };
    case 'wasm':
      return { label: tr('boardView.gradeExplain.browserWASM'), detail: tr('boardView.gradeExplain.evaluatedInBrowserUsingStockfishWASM') };
    case 'desktop':
      return { label: tr('boardView.gradeExplain.localEngine'), detail: tr('boardView.gradeExplain.evaluatedLocallyByYourConfiguredUCI') };
    default:
      return { label: tr('boardView.gradeExplain.localEngine'), detail: tr('boardView.gradeExplain.evaluatedLocallyByTheReviewEngine') };
  }
}

/** The rules that decide by forced mates or by material instead of the loss band. */
function specialRule(p: PlyAnalysis, pct: string): { title: string; detail: string } | null {
  if (!['good', 'excellent', 'inaccuracy', 'mistake', 'miss', 'blunder'].includes(p.class)) return null;
  const before = p.score_before;
  const after = p.score_after;
  if (after.kind === 'mate' && after.value < 0 && !(before.kind === 'mate' && before.value < 0)) {
    return {
      title: tr('boardView.gradeExplain.allowsAForcedMate'),
      detail: tr('boardView.gradeExplain.theMoveLetsTheOpponentForce', { value: -after.value }),
    };
  }
  if (before.kind === 'mate' && before.value > 0 && !(after.kind === 'mate' && after.value > 0 && after.value <= before.value)) {
    return after.kind === 'mate'
      ? {
          title: tr('boardView.gradeExplain.aSlowerMate'),
          detail: tr('boardView.gradeExplain.thereWasAMateInThe', { value: before.value, value2: after.value }),
        }
      : {
          title: tr('boardView.gradeExplain.aForcedMateGivenUp'),
          detail: tr('boardView.gradeExplain.thereWasAMateInLetting', { value: before.value }),
        };
  }
  if (before.kind !== 'cp' || after.kind !== 'cp' || p.class !== 'mistake') return null;
  if (p.overridden_band === 'blunder') {
    return {
      title: tr('boardView.gradeExplain.aBigLossWithoutLosingMaterial'),
      detail: tr('boardView.gradeExplain.expectedPointsLossOfIsBeyond', { value: pct }),
    };
  }
  return p.overridden_band
    ? {
        title: tr('boardView.gradeExplain.materialLostInALostPosition'),
        detail: tr('boardView.gradeExplain.thePositionWasAlreadyLostSo', { value: pct }),
      }
    : null;
}

function ruleForPly(p: PlyAnalysis, pos: PlyPosition | null, rulesVersion: string): { title: string; detail: string } {
  const pct = formatDecimal(p.ep_loss * 100, 1);
  const special = specialRule(p, pct);
  if (special) return special;

  switch (p.class) {
    case 'forced':
      return {
        title: tr('boardView.gradeExplain.forcedMovePrecedence'),
        detail: tr('boardView.gradeExplain.onlyLegalMoveExistedInThis', { value: pos?.legal_moves ?? 1 }),
      };
    case 'book':
      return {
        title: tr('boardView.gradeExplain.openingBookRule'),
        detail: tr('boardView.gradeExplain.theMoveReachesAKnownOpening'),
      };
    case 'brilliant': {
      const cost = p.sacrificed_material;
      const offer = cost && cost > 0
        ? tn('boardView.gradeExplain.offer', cost)
        : tr('boardView.gradeExplain.theMoveOffersMaterial');
      return {
        title: tr('boardView.gradeExplain.soundSacrificeBrilliantRule'),
        detail: tr('boardView.gradeExplain.theEngineRatesTheMoveBest', { value: offer }),
      };
    }
    case 'great':
      return {
        title: tr('boardView.gradeExplain.criticalOnlyGoodMoveRule'),
        detail: tr('boardView.gradeExplain.within20EPOfBest'),
      };
    case 'miss':
      return {
        title: tr('boardView.gradeExplain.missedOpportunity'),
        detail: tr('boardView.gradeExplain.theOpponentSErrorGaveYou', { value: pct, value2: rulesVersion }),
      };
    case 'best':
      return {
        title: tr('boardView.gradeExplain.engineTopChoice'),
        detail: tr('boardView.gradeExplain.matchesTheEngineSFirstChoice', { value: pct }),
      };
    case 'excellent':
      return {
        title: tr('boardView.gradeExplain.lossBandExcellent20EP'),
        detail: tr('boardView.gradeExplain.notTheEngineSTopMove', { value: pct }),
      };
    case 'good':
      return {
        title: tr('boardView.gradeExplain.lossBandGood205'),
        detail: tr('boardView.gradeExplain.expectedPointsLossOfFallsIn', { value: pct }),
      };
    case 'inaccuracy':
      return {
        title: tr('boardView.gradeExplain.lossBandInaccuracy5010'),
        detail: tr('boardView.gradeExplain.expectedPointsLossOfFallsInMore', { value: pct }),
      };
    case 'mistake':
      return {
        title: tr('boardView.gradeExplain.lossBandMistake10020'),
        detail: tr('boardView.gradeExplain.expectedPointsLossOfFallsInMoreMore', { value: pct }),
      };
    case 'blunder':
      return {
        title: tr('boardView.gradeExplain.lossBandBlunder20'),
        detail: tr('boardView.gradeExplain.expectedPointsLossOfExceedsThe', { value: pct }),
      };
  }
}

export interface ExplainPlyInput {
  analysis: PlyAnalysis;
  before: PlyPosition | null;
  after: PlyPosition | null;
}

export function explainGrade(
  bundle: ReviewBundle,
  ply: number,
  gradeChange: GradeChange | null,
  analysisLive: AnalysisLive | null,
  settings: Pick<ReviewSettings, 'engine_depths'> & Partial<Pick<ReviewSettings, 'analysis_depth'>>,
  override?: ExplainPlyInput,
): GradeExplanation | null {
  if (ply < 1) return null;
  const p = override?.analysis ?? bundle.analysis.plies[ply - 1];
  if (!p) return null;
  const pos = override !== undefined ? override.before : (bundle.positions[ply - 1] ?? null);
  const after = override !== undefined ? override.after : (bundle.positions[ply] ?? null);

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
    cloudNote: bundle.analysis.depth > 0 && isCloud(pos?.source) && positionDepth > bundle.analysis.depth ? tr('boardView.gradeExplain.evaluationDeeperThanTheRestOf', { value: src.label }) : null,
    boundary: p.boundary
      ? {
          lossPct: p.boundary.loss * 100,
          cutoffPct: p.boundary.cutoff * 100,
          below: p.boundary.below,
          above: p.boundary.above,
          checkedDepth: bundle.analysis.depth > 0 && checked > bundle.analysis.depth ? checked : null,
        }
      : null,
    provisional,
    gradeChange,
  };
}
