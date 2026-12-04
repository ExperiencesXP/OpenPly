import type { MoveClass, PositionEvaluation, ReviewSettings, Score } from '../data/types';
import { formatScore } from './evalmath';

/**
 * Depth-stability study: how the evaluation, best move and move grade of a position evolve across
 * the configured 12/18/24-depth passes. Pure logic only — the panel in `ui/depthStability.ts`
 * fetches the samples and renders the result.
 */

export type PassId = 'fast' | 'deep' | 'maximum';
export interface PassDepths {
  fast: number;
  deep: number;
  maximum: number;
}
export type StabilityStatus = 'pending' | 'settled' | 'stabilized_deepest' | 'changing';

/** The passes always run and compare in this order. */
export const PASS_ORDER: readonly PassId[] = ['fast', 'deep', 'maximum'];

export interface PassSample {
  pass: PassId;
  /** Requested depth. */
  depth: number;
  evaluation: PositionEvaluation | null;
  bestUci: string | null;
  bestSan: string | null;
  /** White POV. */
  whiteScore: Score | null;
  /** Root and unavailable samples have none. */
  grade: MoveClass | null;
}

export interface PositionStability {
  fen: string;
  /** Always fast, deep, maximum order. */
  samples: PassSample[];
  status: StabilityStatus;
  /** Where the verdict last changed; null when it never did. */
  changedBetween: [PassId, PassId] | null;
  /** Human explanation. */
  summary: string;
}

const DEFAULT_PASS_DEPTHS: PassDepths = { fast: 12, deep: 18, maximum: 24 };

/** The pass ladder to run: the user's `engine_depths`, defaults 12/18/24, validated to >= 1. */
export function passDepths(settings: ReviewSettings): PassDepths {
  const custom = settings.engine_depths ?? null;
  const pick = (pass: PassId): number => {
    const value = Number(custom?.[pass]);
    return Number.isFinite(value) ? Math.max(1, Math.floor(value)) : DEFAULT_PASS_DEPTHS[pass];
  };
  return { fast: pick('fast'), deep: pick('deep'), maximum: pick('maximum') };
}

/** A sample is complete when it carries an evaluation (terminal positions: empty lines still count). */
function complete(sample: PassSample): boolean {
  return sample.evaluation != null;
}

function sameScore(a: Score | null, b: Score | null): boolean {
  if (!a && !b) return true;
  if (!a || !b) return false;
  if (a.kind === 'cp' && b.kind === 'cp') return Math.abs(a.value - b.value) <= 25;
  if (a.kind === 'mate' && b.kind === 'mate') return a.value === b.value;
  return false;
}

/** Same best move (both null counts as equal), same grade (both null equal), same assessment. */
function sameVerdict(a: PassSample, b: PassSample): boolean {
  return (
    (a.bestUci ?? null) === (b.bestUci ?? null) &&
    (a.grade ?? null) === (b.grade ?? null) &&
    sameScore(a.whiteScore, b.whiteScore)
  );
}

/** What the deepest complete sample says, when it says anything. */
function sampleDetail(sample: PassSample): string {
  if (!complete(sample)) return '';
  if (!sample.bestUci && !sample.whiteScore && !sample.evaluation?.lines.length) return 'No legal moves';
  const parts: string[] = [];
  const best = sample.bestSan ?? sample.bestUci;
  if (best) parts.push(best);
  if (sample.whiteScore) parts.push(formatScore(sample.whiteScore));
  const core = parts.join(', ');
  return sample.grade ? `${core ? `${core} ` : ''}(${sample.grade})` : core;
}

/**
 * Compare up to three pass samples for one position. Missing samples leave it `pending`; a
 * verdict that only agrees at the deepest pass is `stabilized_deepest`; anything still moving
 * between the two deepest passes is `changing`.
 */
export function buildStability(fen: string, samples: PassSample[]): PositionStability {
  const byPass = new Map(samples.map((sample) => [sample.pass, sample]));
  const ordered: PassSample[] = PASS_ORDER.map((pass) => byPass.get(pass) ?? emptySample(pass));
  const [fast, deep, maximum] = ordered as [PassSample, PassSample, PassSample];

  let status: StabilityStatus;
  if (!ordered.every(complete)) status = 'pending';
  // "Same at all three passes" is the chain fast~deep~maximum: the cp tolerance is not
  // transitive, and the pairwise rules below cover every remaining case.
  else if (sameVerdict(fast, deep) && sameVerdict(deep, maximum)) status = 'settled';
  else if (sameVerdict(deep, maximum)) status = 'stabilized_deepest';
  else status = 'changing';

  let changedBetween: [PassId, PassId] | null = null;
  const pairs: [PassSample, PassSample, PassId, PassId][] = [
    [fast, deep, 'fast', 'deep'],
    [deep, maximum, 'deep', 'maximum'],
  ];
  for (const [a, b, from, to] of pairs) {
    if (complete(a) && complete(b) && !sameVerdict(a, b)) changedBetween = [from, to];
  }

  const depths = (sample: PassSample) => String(sample.depth);
  const head =
    status === 'settled'
      ? `Settled: same best move and assessment at depths ${depths(fast)}, ${depths(deep)} and ${depths(maximum)}.`
      : status === 'stabilized_deepest'
        ? `Only stabilized at depth ${depths(maximum)}: the verdict changed between ${depths(fast)} and ${depths(deep)}.`
        : status === 'changing'
          ? `Still changing at depth ${depths(maximum)}: depth ${depths(deep)} and ${depths(maximum)} disagree.`
          : 'Not all passes have finished.';
  const deepest = [...ordered].reverse().find(complete) ?? null;
  const detail = deepest ? sampleDetail(deepest) : '';
  const suffix =
    !deepest || !detail
      ? ''
      : detail === 'No legal moves'
        ? ' No legal moves.'
        : ` Best at depth ${deepest.depth}: ${detail}.`;
  const summary = `${head}${suffix}`;

  return { fen, samples: ordered, status, changedBetween, summary };
}

function emptySample(pass: PassId): PassSample {
  return {
    pass,
    depth: 0,
    evaluation: null,
    bestUci: null,
    bestSan: null,
    whiteScore: null,
    grade: null,
  };
}

/** Positions whose verdict is still moving, or only settled at the deepest pass. */
export function isDepthSensitive(status: StabilityStatus): boolean {
  return status === 'changing' || status === 'stabilized_deepest';
}
