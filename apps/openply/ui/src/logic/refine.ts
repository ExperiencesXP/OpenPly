import { t as tr } from '../i18n';
import type { AnalysisProgress } from '../data/appTypes';
import type { EvaluationSource, GameAnalysis, PlyPosition } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';

/** Pure helpers for refining an open review while deeper analysis passes land. */

/** The backend's `AppError::NotAnalysed` text: "game <id> has not been analysed yet". */
export function isNotAnalysed(error: unknown): boolean {
  const text = error instanceof Error ? error.message : String(error);
  return /has not been analysed yet/i.test(text);
}

/** Plies (1-based) whose class differs between two passes of the same game. */
export function changedPlies(prev: GameAnalysis, next: GameAnalysis): number[] {
  if (prev.game_id !== next.game_id) return [];
  const out: number[] = [];
  const n = Math.min(prev.plies.length, next.plies.length);
  for (let i = 0; i < n; i++) {
    if (prev.plies[i]?.class !== next.plies[i]?.class) out.push(i + 1);
  }
  return out;
}

/** Identity of a stored analysis: changes whenever a pass was stored or the depth moved. */
export function analysisRev(a: Pick<GameAnalysis, 'status' | 'depth' | 'created_at'> | null | undefined): string {
  return a ? `${a.status}|${a.depth}|${a.created_at}` : 'none';
}

/** Source of the evaluation behind the displayed move (the position before it). */
export function positionSourceAt(
  positions: readonly Pick<PlyPosition, 'source'>[],
  ply: number,
): EvaluationSource | null {
  if (positions.length === 0) return null;
  const index = Math.min(positions.length - 1, Math.max(0, ply - 1));
  return positions[index]?.source ?? null;
}

export interface CloudMarker {
  active: boolean;
  label: string;
  title: string;
}

/** Provider and real depth behind the displayed move; no configured-depth substitution. */
export function cloudMarkerAt(
  positions: readonly Pick<PlyPosition, 'source' | 'depth'>[],
  ply: number,
): CloudMarker {
  if (positions.length === 0) return { active: false, label: '', title: '' };
  const index = Math.min(positions.length - 1, Math.max(0, ply - 1));
  const position = positions[index];
  const source = position?.source;
  const depth = position?.depth ?? 0;
  if (source === 'lichess') {
    return {
      active: true,
      label: depth > 0 ? tr('boardView.refine.cloudDLichess', { value: depth }) : tr('boardView.refine.cloudLichess'),
      title: depth > 0 ? tr('boardView.refine.lichessCloudEvaluationRealDepth', { value: depth }) : tr('boardView.refine.lichessCloudEvaluationDepthUnknown'),
    };
  }
  if (source === 'cdb') {
    return {
      active: true,
      label: depth > 0 ? tr('boardView.refine.cdbD', { value: depth }) : 'CDB',
      title: depth > 0 ? tr('boardView.refine.cdbDepth', { depth }) : tr('boardView.refine.cdbUnknown'),
    };
  }
  if (source === 'cloud') {
    return {
      active: true,
      label: depth > 0 ? tr('boardView.refine.cloudD', { value: depth }) : tr('settings.cloud'),
      title: depth > 0 ? tr('boardView.refine.cloudEvaluationRealDepth', { value: depth }) : tr('boardView.refine.cloudEvaluationDepthUnknown'),
    };
  }
  return { active: false, label: '', title: '' };
}

/** Rungs of the pass ladder (fast, deep, maximum). A request stops at its own target. */
export const PASS_COUNT = 3;

/** Which pass the event is in, as "2 of 2": the rung out of the rungs up to the request's target. */
export function passLabel(p: Pick<AnalysisProgress, 'pass' | 'passes'>): string {
  const count = p.passes && p.passes > 0 ? p.passes : PASS_COUNT;
  return tr('boardView.analysisPending.pass', { pass: Math.min(count, p.pass + 1), total: count });
}

/** Stored depth, not the backend's depth-18 `complete` flag, decides whether a deeper pass remains. */
export function needsRefinement(
  stored: Pick<GameAnalysis, 'status' | 'depth'> | null,
  maximum = DEFAULT_DEPTHS.maximum,
): boolean {
  return stored != null && stored.depth < maximum;
}

/**
 * A stored analysis the review should carry on by itself when it is opened: one the grader still
 * calls partial (shallower than depth 18) that has not reached the depth the user chose. A
 * finished analysis below the maximum is left alone; the Deepen button is the way to go further.
 */
export function needsContinuing(stored: Pick<GameAnalysis, 'status' | 'depth'> | null, target: number): boolean {
  return stored != null && stored.status === 'partial' && stored.depth < target;
}

/** One-line status for the analysis indicator; empty when there is nothing to say. */
export interface LiveLike {
  status: AnalysisProgress['status'];
  pass: number;
  depth: number;
  index?: number | null;
  total: number;
  passes?: number;
}

export interface AnalysisSummary {
  text: string;
  busy: boolean;
  tone: 'busy' | 'done' | 'warn' | 'idle';
  /** A stopped run that had not reached the chosen depth: offer to continue. */
  resumable: boolean;
  /** The depth the Deepen button goes to, or null when the analysis is at the maximum (or busy). */
  deepenTo: number | null;
}

/**
 * `maximum` is the configured maximum depth (what Deepen goes to); `target` the depth the user's
 * setting asks for (what a stopped run is continued to).
 */
export function analysisSummary(
  live: LiveLike | null,
  stored: Pick<GameAnalysis, 'status' | 'depth'> | null,
  maximum = DEFAULT_DEPTHS.maximum,
  target = maximum,
): AnalysisSummary {
  const busy = (text: string): AnalysisSummary => ({ text, busy: true, tone: 'busy', resumable: false, deepenTo: null });
  if (live && (live.status === 'queued' || live.status === 'running')) {
    if (live.status === 'queued') return busy(tr('boardView.refine.queuedPass', { value: passLabel(live) }));
    const pct = live.index != null && live.total > 0 ? Math.round(((live.index + 1) / live.total) * 100) : 0;
    return busy(tr('boardView.refine.refiningPassDepth', { value: passLabel(live), value2: live.depth || '…', value3: pct }));
  }
  // A pass-level partial event means the next pass up to the target is still queued or starting,
  // even when the grader calls the depth-18 stored analysis "complete".
  if (live?.status === 'partial') return busy(tr('boardView.refine.refiningPassDepthMore', { value: passLabel(live), value2: live.depth || '…' }));
  const deepenTo = stored && needsRefinement(stored, maximum) ? maximum : null;
  // A stopped job stays visible even when a usable stored review remains on screen.
  if ((live?.status === 'failed' || live?.status === 'cancelled') && stored) {
    const why = live.status === 'failed' ? tr('boardView.refine.analysisFailed') : tr('boardView.refine.analysisStopped');
    return { text: tr('boardView.refine.atDepth', { value: why, value2: stored.depth }), busy: false, tone: 'warn', resumable: stored.depth < target, deepenTo };
  }
  if (live?.status === 'failed') return { text: tr('boardView.refine.analysisFailed'), busy: false, tone: 'warn', resumable: false, deepenTo: null };
  if (live?.status === 'cancelled') return { text: tr('boardView.refine.analysisStopped'), busy: false, tone: 'warn', resumable: false, deepenTo: null };
  if (stored?.status === 'partial') return { text: tr('boardView.refine.depthSoFar', { value: stored.depth }), busy: false, tone: 'idle', resumable: false, deepenTo };
  if (stored && deepenTo != null) return { text: tr('boardView.reviewApp.depth', { value: stored.depth }), busy: false, tone: 'idle', resumable: false, deepenTo };
  if (stored) return { text: stored.depth > 0 ? tr('boardView.refine.completeDepth', { value: stored.depth }) : tr('insights.analysed'), busy: false, tone: 'done', resumable: false, deepenTo: null };
  return { text: '', busy: false, tone: 'idle', resumable: false, deepenTo: null };
}
