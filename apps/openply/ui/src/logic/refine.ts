import { t as tr } from '../i18n';
import type { AnalysisProgress, ContinuousStatus } from '../data/appTypes';
import type { AnalysisDepth, EvaluationSource, GameAnalysis, PlyPosition } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';
import {
  deepenChoices,
  formatSeconds,
  isTimeMode,
  storedSatisfiesTarget,
  type LimitSettings,
} from './timedAnalysis';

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

/** Identity of a stored analysis: changes whenever a pass was stored, depth moved, or time budget grew. */
export function analysisRev(a: Pick<GameAnalysis, 'status' | 'depth' | 'created_at' | 'search_ms'> | null | undefined): string {
  return a ? `${a.status}|${a.depth}|${a.search_ms ?? ''}|${a.created_at}` : 'none';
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

/** Stored depth (or time budget in Time mode), not the backend's depth-18 `complete` flag, decides whether a deeper pass remains. */
export function needsRefinement(
  stored: Pick<GameAnalysis, 'status' | 'depth' | 'search_ms'> | null,
  maximum = DEFAULT_DEPTHS.maximum,
  settings?: LimitSettings | null,
): boolean {
  if (!stored) return false;
  if (settings && isTimeMode(settings)) {
    return deepenChoices(stored.depth, stored.search_ms, settings).length > 0;
  }
  return stored.depth < maximum;
}

/**
 * A stored analysis the review should carry on by itself when it is opened: one the grader still
 * calls partial (shallower than depth 18) that has not reached the target the user chose. A
 * finished analysis below the maximum is left alone; the Deepen button is the way to go further.
 */
export function needsContinuing(
  stored: Pick<GameAnalysis, 'status' | 'depth' | 'search_ms'> | null,
  target: number,
  settings?: LimitSettings | null,
  chosenTarget?: AnalysisDepth,
): boolean {
  if (!stored || stored.status !== 'partial') return false;
  if (settings && isTimeMode(settings) && chosenTarget) {
    return !storedSatisfiesTarget(stored.depth, stored.search_ms, chosenTarget, settings);
  }
  return stored.depth < target;
}

/** One-line status for the analysis indicator; empty when there is nothing to say. */
export interface LiveLike {
  status: AnalysisProgress['status'];
  pass: number;
  depth: number;
  searchMs?: number | null;
  index?: number | null;
  total: number;
  passes?: number;
}

export interface AnalysisSummary {
  text: string;
  busy: boolean;
  /** True when the busy state comes from continuous open-game deepening (not the queue). */
  continuousBusy?: boolean;
  tone: 'busy' | 'done' | 'warn' | 'idle';
  /** A stopped run that had not reached the chosen target: offer to continue. */
  resumable: boolean;
  /** The depth (or minimum depth in Time mode) the Deepen button goes to, or null when at max or busy. */
  deepenTo: number | null;
}

/**
 * `maximum` is the configured maximum depth (what Deepen goes to); `target` the depth the user's
 * setting asks for (what a stopped run is continued to). When `settings` is in Time mode, labels
 * and deepen eligibility reflect time per position while reporting the honest guaranteed depth.
 */
export function analysisSummary(
  live: LiveLike | null,
  stored: Pick<GameAnalysis, 'status' | 'depth' | 'search_ms'> | null,
  maximum = DEFAULT_DEPTHS.maximum,
  target = maximum,
  settings?: LimitSettings | null,
  continuous?: ContinuousStatus | null,
  chosenTarget?: AnalysisDepth,
): AnalysisSummary {
  const busy = (text: string, continuousBusy = false): AnalysisSummary => ({
    text,
    busy: true,
    ...(continuousBusy ? { continuousBusy: true } : {}),
    tone: 'busy',
    resumable: false,
    deepenTo: null,
  });
  const timeMode = Boolean(settings && isTimeMode(settings));
  if (live && (live.status === 'queued' || live.status === 'running')) {
    if (live.status === 'queued') return busy(tr('boardView.refine.queuedPass', { value: passLabel(live) }));
    const pct = live.index != null && live.total > 0 ? Math.round(((live.index + 1) / live.total) * 100) : 0;
    if (live.searchMs != null && live.searchMs > 0) {
      return busy(
        tr('timedAnalysis.refiningPassTime', {
          pass: passLabel(live),
          time: formatSeconds(live.searchMs),
          depth: live.depth || '…',
          pct,
        }),
      );
    }
    return busy(tr('boardView.refine.refiningPassDepth', { value: passLabel(live), value2: live.depth || '…', value3: pct }));
  }
  // A pass-level partial event means the next pass up to the target is still queued or starting,
  // even when the grader calls the depth-18 stored analysis "complete".
  if (live?.status === 'partial') {
    if (live.searchMs != null && live.searchMs > 0) {
      return busy(
        tr('timedAnalysis.refiningPassTimeMore', {
          pass: passLabel(live),
          time: formatSeconds(live.searchMs),
          depth: live.depth || '…',
        }),
      );
    }
    return busy(tr('boardView.refine.refiningPassDepthMore', { value: passLabel(live), value2: live.depth || '…' }));
  }
  // Continuous open-game deepening (only when no queued analysis is active for this game).
  if (continuous?.phase === 'running' && continuous.targetDepth != null) {
    const pct = continuous.index != null && continuous.total > 0
      ? Math.round(((continuous.index + 1) / continuous.total) * 100)
      : 0;
    const text = continuous.targetMs != null && continuous.targetMs > 0
      ? tr('continuous.deepeningToTime', {
          depth: continuous.targetDepth,
          time: formatSeconds(continuous.targetMs),
          pct,
        })
      : tr('continuous.deepeningTo', { depth: continuous.targetDepth, pct });
    return busy(text, true);
  }
  const canDeepen = stored != null && needsRefinement(stored, maximum, settings);
  const deepenTo = canDeepen
    ? (timeMode ? deepenChoices(stored.depth, stored.search_ms, settings).at(-1)?.depth ?? null : maximum)
    : null;
  const resumable = stored != null && (
    timeMode && chosenTarget
      ? !storedSatisfiesTarget(stored.depth, stored.search_ms, chosenTarget, settings)
      : stored.depth < target
  );
  // A stopped job stays visible even when a usable stored review remains on screen.
  if ((live?.status === 'failed' || live?.status === 'cancelled') && stored) {
    const why = live.status === 'failed' ? tr('boardView.refine.analysisFailed') : tr('boardView.refine.analysisStopped');
    return { text: tr('boardView.refine.atDepth', { value: why, value2: stored.depth }), busy: false, tone: 'warn', resumable, deepenTo };
  }
  if (live?.status === 'failed') return { text: tr('boardView.refine.analysisFailed'), busy: false, tone: 'warn', resumable: false, deepenTo: null };
  if (live?.status === 'cancelled') return { text: tr('boardView.refine.analysisStopped'), busy: false, tone: 'warn', resumable: false, deepenTo: null };
  const timedLabel = (depth: number, searchMs: number | null | undefined): string =>
    searchMs != null && searchMs > 0
      ? tr('timedAnalysis.depthAndTime', { depth, time: formatSeconds(searchMs) })
      : tr('boardView.reviewApp.depth', { value: depth });
  if (stored?.status === 'partial') {
    return {
      text: stored.search_ms != null && stored.search_ms > 0
        ? timedLabel(stored.depth, stored.search_ms)
        : tr('boardView.refine.depthSoFar', { value: stored.depth }),
      busy: false,
      tone: 'idle',
      resumable: false,
      deepenTo,
    };
  }
  if (stored && deepenTo != null) {
    return {
      text: timeMode ? timedLabel(stored.depth, stored.search_ms) : tr('boardView.reviewApp.depth', { value: stored.depth }),
      busy: false,
      tone: 'idle',
      resumable: false,
      deepenTo,
    };
  }
  if (stored) {
    const doneText = stored.depth > 0
      ? (timeMode && stored.search_ms != null && stored.search_ms > 0
          ? tr('timedAnalysis.completeDepthAndTime', { depth: stored.depth, time: formatSeconds(stored.search_ms) })
          : tr('boardView.refine.completeDepth', { value: stored.depth }))
      : tr('insights.analysed');
    return { text: doneText, busy: false, tone: 'done', resumable: false, deepenTo: null };
  }
  return { text: '', busy: false, tone: 'idle', resumable: false, deepenTo: null };
}
