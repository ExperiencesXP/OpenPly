import { retryEligible, type Color, type MoveClass, type PlyAnalysis, type ReviewBundle } from '../data/types';
import type { GradeChange } from './gradeExplain';
import { moveLabel } from './insights';
import { nextTarget, prevTarget } from './nav';
import { hasEngineAnalysis } from './unanalysed';

/**
 * The key-moments guide: orientation while stepping through the review's stops (which one is on
 * the board, which were seen, what each one cost). The moments are never stored: they are derived
 * from the open analysis on every render, so a deeper pass, a new owner side or other stop
 * settings can not leave an outdated list behind.
 */
export interface GuideState {
  /** Whose moves it stops at; null is both sides. */
  side: Color | null;
  /** Stops visited while the guide was open. Persisted review progress is added when rendering. */
  seen: number[];
}

/** Why a ply is a stop when its class alone does not say so. */
export type GuideReason = 'class' | 'tricky' | 'book_end';

export interface GuideMoment {
  ply: number;
  color: Color;
  cls: MoveClass;
  label: string;
  reason: GuideReason;
  /** The mover's stored expected score before and after the move, 0..1. */
  before: number;
  after: number;
  /** Largest fall in expected score among the guide's errors; `tied` when several share it. */
  drop: 'largest' | 'tied' | null;
  seen: boolean;
  /** A later analysis pass changed this move's grade while the game was open. */
  regraded: boolean;
}

/** What keeps the list from being final; null when the stored analysis is finished and whole. */
export type GuideNotice = { kind: 'running' | 'partial' } | { kind: 'coverage'; covered: number; total: number } | null;

export type GuideEmpty = 'no_analysis' | 'no_types' | 'none';

export interface GuideView {
  side: Color | null;
  owner: Color | null;
  moments: GuideMoment[];
  /** Index of the moment on the board, or -1 between moments. */
  index: number;
  prev: number | null;
  next: number | null;
  seenCount: number;
  firstUnseen: number | null;
  /** The move on the board was a stop until a deeper pass regraded it. */
  dropped: boolean;
  empty: GuideEmpty | null;
  notice: GuideNotice;
}

/** Move label numbered from the position itself, so games that start mid-way or with Black are right. */
export function gameMoveLabel(bundle: Pick<ReviewBundle, 'positions'>, p: Pick<PlyAnalysis, 'ply' | 'san' | 'color'>): string {
  const position = bundle.positions[p.ply - 1];
  const fields = position?.ply === p.ply ? position.fen_before.split(' ') : [];
  const number = Number(fields[5]);
  if (!Number.isInteger(number) || number < 1) return moveLabel(p);
  return `${number}${fields[1] === 'b' ? '\u2026' : '.'} ${p.san}`;
}

export function guideNotice(bundle: ReviewBundle, liveStatus: string | null): GuideNotice {
  if (!hasEngineAnalysis(bundle)) return null;
  const covered = bundle.analysis.plies.length;
  const total = bundle.game.moves.length;
  if (covered < total) return { kind: 'coverage', covered, total };
  // A pass-level `partial` event means that the next pass is on its way.
  if (liveStatus === 'queued' || liveStatus === 'running' || liveStatus === 'partial') return { kind: 'running' };
  return bundle.analysis.status === 'partial' ? { kind: 'partial' } : null;
}

const points = (share: number) => Math.round(share * 100);

/** The drop in whole percentage points, as displayed: the tag can never contradict the figures. */
function displayedDrop(p: PlyAnalysis): number {
  return retryEligible(p.class) ? points(p.ep_before) - points(p.ep_after) : 0;
}

export function buildGuide(input: {
  bundle: ReviewBundle;
  guide: GuideState;
  /** The stops in game order, from the same source as the next/previous key move. */
  targets: readonly number[];
  /** The selected stop types, to say why a ply is listed. */
  types: readonly string[];
  examined: readonly number[];
  gradeChanges: Readonly<Record<number, GradeChange>>;
  liveStatus: string | null;
  ply: number;
}): GuideView {
  const { bundle, guide, types, gradeChanges, ply } = input;
  const byPly = new Map(bundle.analysis.plies.map((p) => [p.ply, p]));
  const stops = input.targets.flatMap((target) => byPly.get(target) ?? []);
  const seen = new Set([...guide.seen, ...input.examined]);
  const drops = stops.map(displayedDrop).filter((d) => d > 0);
  // With a single error there is nothing to compare it with.
  const largest = drops.length > 1 ? Math.max(...drops) : null;
  const tied = drops.filter((d) => d === largest).length > 1;
  const regraded = (at: number) => {
    const change = gradeChanges[at];
    return !!change && change.fromClass !== change.toClass;
  };
  const moments = stops.map((p): GuideMoment => ({
    ply: p.ply,
    color: p.color,
    cls: p.class,
    label: gameMoveLabel(bundle, p),
    reason: types.includes(p.class) ? 'class' : p.class === 'book' ? 'book_end' : 'tricky',
    before: p.ep_before,
    after: p.ep_after,
    drop: largest !== null && displayedDrop(p) === largest ? (tied ? 'tied' : 'largest') : null,
    // The move on the board is being looked at, even before the controller has recorded it.
    seen: p.ply === ply || seen.has(p.ply),
    regraded: regraded(p.ply),
  }));
  const plies = moments.map((m) => m.ply);
  const index = plies.indexOf(ply);
  return {
    side: guide.side,
    owner: bundle.game.user_color,
    moments,
    index,
    prev: prevTarget(plies, ply),
    next: nextTarget(plies, ply),
    seenCount: moments.filter((m) => m.seen).length,
    firstUnseen: moments.find((m) => !m.seen)?.ply ?? null,
    dropped: index < 0 && guide.seen.includes(ply) && regraded(ply),
    empty: moments.length > 0 ? null : !hasEngineAnalysis(bundle) ? 'no_analysis' : types.length === 0 ? 'no_types' : 'none',
    notice: guideNotice(bundle, input.liveStatus),
  };
}
