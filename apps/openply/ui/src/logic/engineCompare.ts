import type { PositionEvaluation, Score } from '../data/types';
import { toWhitePov } from './evalmath';

export const MATERIAL_CP = 75;
export const AGREE_CP = 20;

export type Agreement = 'agree' | 'minor' | 'disagree' | 'material';

export interface ComparisonSummary {
  agreement: Agreement;
  bestMoveSame: boolean;
  /** Absolute evaluation difference from White's point of view; null when mate is involved. */
  evalDeltaCp: number | null;
  material: boolean;
  headline: string;
  detail: string;
}

/** First-line score converted from the side-to-move POV to White's POV. */
export function whiteScore(evaluation: PositionEvaluation): Score | null {
  const score = evaluation.lines[0]?.score;
  if (!score) return null;
  return toWhitePov(score, evaluation.fen.split(' ')[1] === 'b' ? 'b' : 'w');
}

/** First principal-variation move, when the engine returned one. */
export function bestUci(evaluation: PositionEvaluation): string | null {
  const uci = evaluation.lines[0]?.uci;
  return uci ? uci : null;
}

/** Compare two evaluations of the same position without depending on the DOM or engine names. */
export function compareEngines(a: PositionEvaluation, b: PositionEvaluation): ComparisonSummary {
  const aScore = whiteScore(a);
  const bScore = whiteScore(b);
  const aBest = bestUci(a);
  const bBest = bestUci(b);
  const bestMoveSame = aBest !== null && aBest === bBest;

  if (!aScore || !bScore || !aBest || !bBest) {
    return {
      agreement: 'disagree',
      bestMoveSame,
      evalDeltaCp: null,
      material: false,
      headline: 'No engine lines to compare',
      detail: 'At least one engine returned no principal variation for this position.',
    };
  }

  const evalDeltaCp = aScore.kind === 'cp' && bScore.kind === 'cp'
    ? Math.abs(aScore.value - bScore.value)
    : null;
  const mateVersusCp = aScore.kind !== bScore.kind;
  const oppositeMate = aScore.kind === 'mate'
    && bScore.kind === 'mate'
    && Math.sign(aScore.value) !== Math.sign(bScore.value);
  const material = mateVersusCp
    || oppositeMate
    || (!bestMoveSame && (evalDeltaCp === null || evalDeltaCp >= MATERIAL_CP))
    || (evalDeltaCp !== null && evalDeltaCp >= 100);

  let agreement: Agreement;
  if (material) agreement = 'material';
  else if (bestMoveSame && (evalDeltaCp ?? 0) <= AGREE_CP) agreement = 'agree';
  // A same-move 76–99 cp difference is still a non-material minor disagreement.
  else if (bestMoveSame) agreement = 'minor';
  else agreement = 'disagree';

  const deltaDetail = evalDeltaCp === null
    ? 'The evaluations involve mate, so there is no centipawn delta.'
    : `The evaluations differ by ${evalDeltaCp} cp.`;
  if (agreement === 'material') {
    const detail = mateVersusCp
      ? 'One engine reports mate while the other reports a centipawn evaluation.'
      : oppositeMate
        ? 'The engines report mate for opposite sides.'
        : !bestMoveSame
          ? `The engines prefer different moves. ${deltaDetail}`
          : deltaDetail;
    return {
      agreement,
      bestMoveSame,
      evalDeltaCp,
      material,
      headline: 'Engine choice changes the assessment',
      detail,
    };
  }
  if (agreement === 'agree') {
    return {
      agreement,
      bestMoveSame,
      evalDeltaCp,
      material,
      headline: 'Engines agree',
      detail: `Same best move and evaluations within ${AGREE_CP} cp.`,
    };
  }
  if (agreement === 'minor') {
    return {
      agreement,
      bestMoveSame,
      evalDeltaCp,
      material,
      headline: 'Same move, small eval difference',
      detail: `Both engines prefer the same move. ${deltaDetail}`,
    };
  }
  return {
    agreement,
    bestMoveSame,
    evalDeltaCp,
    material,
    headline: 'Different best moves',
    detail: `The engines prefer different first moves. ${deltaDetail}`,
  };
}
