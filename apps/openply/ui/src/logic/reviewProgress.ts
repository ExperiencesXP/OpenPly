import type { GameAnalysis } from '../data/types';
import { keyMoments } from './insights';

/** User's review progress state for a game, distinct from engine-analysis coverage. */
export type ReviewStatus = 'unreviewed' | 'in_review' | 'reviewed';

/**
 * Persisted per-game review session state: which key moments, variations, and coach explanations
 * the user has actually examined. Wire format matches `openply_core::archive::ReviewProgress`.
 */
export interface ReviewProgress {
  gameId: string;
  status: ReviewStatus;
  keyMomentsTotal: number;
  examinedPlies: number[];
  examinedVariations: string[];
  examinedExplanations: number[];
  lastPly?: number | null;
  updatedAt: number;
}

export interface ReviewProgressSummary {
  status: ReviewStatus;
  examinedKeyMoments: number;
  totalKeyMoments: number;
  variationsCount: number;
  explanationsCount: number;
  nextUnexaminedPly: number | null;
}

export function keyMomentPliesFor(analysis: GameAnalysis): number[] {
  return keyMoments(analysis).map((k) => k.ply);
}

export function emptyReviewProgress(gameId: string, keyMomentsTotal = 0, now = Date.now()): ReviewProgress {
  return {
    gameId,
    status: 'unreviewed',
    keyMomentsTotal,
    examinedPlies: [],
    examinedVariations: [],
    examinedExplanations: [],
    lastPly: null,
    updatedAt: now,
  };
}

function addUniqueNumber(list: readonly number[], value: number): number[] {
  if (list.includes(value)) return list.slice();
  return [...list, value].sort((a, b) => a - b);
}

function addUniqueString(list: readonly string[], value: string): string[] {
  if (list.includes(value)) return list.slice();
  return [...list, value].sort();
}

/**
 * Derive `unreviewed` / `in_review` / `reviewed` from what the user has actually examined,
 * independent of engine-analysis depth or coverage.
 */
export function deriveReviewStatus(
  keyMomentPlies: readonly number[],
  examinedPlies: readonly number[],
  examinedVariations: readonly string[],
  examinedExplanations: readonly number[],
): ReviewStatus {
  const examinedKeyCount = keyMomentPlies.filter((ply) => examinedPlies.includes(ply)).length;
  const touched = examinedKeyCount > 0 || examinedVariations.length > 0 || examinedExplanations.length > 0;
  if (!touched) return 'unreviewed';
  if (keyMomentPlies.length === 0) return 'reviewed';
  return examinedKeyCount >= keyMomentPlies.length ? 'reviewed' : 'in_review';
}

function normalizeProgress(
  base: ReviewProgress | null,
  gameId: string,
  analysis: GameAnalysis,
  now: number,
): { current: ReviewProgress; keyPlies: number[] } {
  const keyPlies = keyMomentPliesFor(analysis);
  const current = base && base.gameId === gameId
    ? {
        ...base,
        keyMomentsTotal: keyPlies.length,
        examinedPlies: base.examinedPlies.filter((ply) => keyPlies.includes(ply)),
      }
    : emptyReviewProgress(gameId, keyPlies.length, now);
  return { current, keyPlies };
}

/**
 * Record that the user examined `ply` in the review. If `ply` is a critical/key moment it is
 * added to `examinedPlies`; if `explanationVisible` is true and `ply > 0`, it is also recorded in
 * `examinedExplanations`. Returns `null` when nothing changed.
 */
export function recordExaminedPosition(
  base: ReviewProgress | null,
  gameId: string,
  analysis: GameAnalysis,
  ply: number,
  opts: { explanationVisible?: boolean; now?: number } = {},
): ReviewProgress | null {
  if (ply <= 0) return null;
  const now = opts.now ?? Date.now();
  const { current, keyPlies } = normalizeProgress(base, gameId, analysis, now);
  const isKey = keyPlies.includes(ply);
  const nextPlies = isKey ? addUniqueNumber(current.examinedPlies, ply) : current.examinedPlies;
  const nextExplanations = opts.explanationVisible
    ? addUniqueNumber(current.examinedExplanations, ply)
    : current.examinedExplanations;
  const nextStatus = deriveReviewStatus(keyPlies, nextPlies, current.examinedVariations, nextExplanations);

  const unchanged =
    base != null &&
    base.gameId === gameId &&
    base.status === nextStatus &&
    base.keyMomentsTotal === keyPlies.length &&
    base.lastPly === ply &&
    base.examinedPlies.length === nextPlies.length &&
    base.examinedExplanations.length === nextExplanations.length;
  if (unchanged) return null;

  return {
    gameId,
    status: nextStatus,
    keyMomentsTotal: keyPlies.length,
    examinedPlies: nextPlies,
    examinedVariations: current.examinedVariations.slice(),
    examinedExplanations: nextExplanations,
    lastPly: ply,
    updatedAt: now,
  };
}

/** Record that the user examined a variation (Show, Best, visual idea, Compare, Threat, Explore, Playout). */
export function recordExaminedVariation(
  base: ReviewProgress | null,
  gameId: string,
  analysis: GameAnalysis,
  ply: number,
  variationId: string,
  now = Date.now(),
): ReviewProgress | null {
  const cleanId = variationId.trim();
  if (!cleanId) return null;
  const key = `${ply}:${cleanId}`;
  const { current, keyPlies } = normalizeProgress(base, gameId, analysis, now);
  const nextVariations = addUniqueString(current.examinedVariations, key);
  const nextPlies = ply > 0 && keyPlies.includes(ply)
    ? addUniqueNumber(current.examinedPlies, ply)
    : current.examinedPlies;
  const nextStatus = deriveReviewStatus(keyPlies, nextPlies, nextVariations, current.examinedExplanations);

  const unchanged =
    base != null &&
    base.gameId === gameId &&
    base.status === nextStatus &&
    base.examinedVariations.length === nextVariations.length &&
    base.examinedPlies.length === nextPlies.length &&
    base.lastPly === ply;
  if (unchanged) return null;

  return {
    gameId,
    status: nextStatus,
    keyMomentsTotal: keyPlies.length,
    examinedPlies: nextPlies,
    examinedVariations: nextVariations,
    examinedExplanations: current.examinedExplanations.slice(),
    lastPly: ply > 0 ? ply : (current.lastPly ?? null),
    updatedAt: now,
  };
}

/** Record that the user explicitly examined a coach explanation (e.g. expanded "More" or grade explanation). */
export function recordExaminedExplanation(
  base: ReviewProgress | null,
  gameId: string,
  analysis: GameAnalysis,
  ply: number,
  now = Date.now(),
): ReviewProgress | null {
  if (ply <= 0) return null;
  const { current, keyPlies } = normalizeProgress(base, gameId, analysis, now);
  const nextExplanations = addUniqueNumber(current.examinedExplanations, ply);
  const nextPlies = keyPlies.includes(ply)
    ? addUniqueNumber(current.examinedPlies, ply)
    : current.examinedPlies;
  const nextStatus = deriveReviewStatus(keyPlies, nextPlies, current.examinedVariations, nextExplanations);

  const unchanged =
    base != null &&
    base.gameId === gameId &&
    base.status === nextStatus &&
    base.examinedExplanations.length === nextExplanations.length &&
    base.examinedPlies.length === nextPlies.length;
  if (unchanged) return null;

  return {
    gameId,
    status: nextStatus,
    keyMomentsTotal: keyPlies.length,
    examinedPlies: nextPlies,
    examinedVariations: current.examinedVariations.slice(),
    examinedExplanations: nextExplanations,
    lastPly: ply,
    updatedAt: now,
  };
}

/** Mark every key moment examined and set status to `reviewed`. */
export function markReviewComplete(
  base: ReviewProgress | null,
  gameId: string,
  analysis: GameAnalysis,
  now = Date.now(),
): ReviewProgress {
  const { current, keyPlies } = normalizeProgress(base, gameId, analysis, now);
  return {
    gameId,
    status: 'reviewed',
    keyMomentsTotal: keyPlies.length,
    examinedPlies: keyPlies.slice(),
    examinedVariations: current.examinedVariations.slice(),
    examinedExplanations: current.examinedExplanations.slice(),
    lastPly: current.lastPly ?? keyPlies.at(-1) ?? null,
    updatedAt: now,
  };
}

/**
 * First unexamined critical moment ply to resume at, or `null` when every critical moment has
 * already been examined (or the game has no critical moments).
 */
export function firstUnexaminedKeyMoment(
  analysis: GameAnalysis,
  progress: ReviewProgress | null,
): number | null {
  const keyPlies = keyMomentPliesFor(analysis);
  if (keyPlies.length === 0) return null;
  const examined = new Set(progress?.examinedPlies ?? []);
  return keyPlies.find((ply) => !examined.has(ply)) ?? null;
}

/**
 * Target ply when resuming an in-review session: the first unexamined critical moment, falling
 * back to the last visited ply or first key moment when all critical moments are already examined.
 */
export function resumePlyForReview(
  analysis: GameAnalysis,
  progress: ReviewProgress | null,
): number {
  const next = firstUnexaminedKeyMoment(analysis, progress);
  if (next != null) return next;
  if (progress?.lastPly != null && progress.lastPly > 0) return progress.lastPly;
  const keyPlies = keyMomentPliesFor(analysis);
  return keyPlies[0] ?? 0;
}

export function reviewProgressSummary(
  analysis: GameAnalysis,
  progress: ReviewProgress | null,
): ReviewProgressSummary {
  const keyPlies = keyMomentPliesFor(analysis);
  const examinedSet = new Set(progress?.examinedPlies ?? []);
  const examinedKeyMoments = keyPlies.filter((ply) => examinedSet.has(ply)).length;
  const variationsCount = progress?.examinedVariations.length ?? 0;
  const explanationsCount = progress?.examinedExplanations.length ?? 0;
  const nextUnexaminedPly = keyPlies.find((ply) => !examinedSet.has(ply)) ?? null;
  // A review is stored as finished only with every key moment examined. One left over means that a
  // later analysis pass found it, so the game is not presented as fully reviewed.
  const status = progress?.status === 'reviewed' && nextUnexaminedPly === null
    ? 'reviewed'
    : deriveReviewStatus(keyPlies, [...examinedSet], progress?.examinedVariations ?? [], progress?.examinedExplanations ?? []);
  return {
    status,
    examinedKeyMoments,
    totalKeyMoments: keyPlies.length,
    variationsCount,
    explanationsCount,
    nextUnexaminedPly,
  };
}
