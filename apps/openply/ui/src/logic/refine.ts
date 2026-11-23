import type { AnalysisProgress } from '../data/appTypes';
import type { GameAnalysis } from '../data/types';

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

/** Which pass the event is in, as "1 of 3". The backend runs three passes. */
export const PASS_COUNT = 3;

export function passLabel(p: Pick<AnalysisProgress, 'pass'>): string {
  return `${Math.min(PASS_COUNT, p.pass + 1)} of ${PASS_COUNT}`;
}

/** One-line status for the analysis indicator; empty when there is nothing to say. */
export interface LiveLike {
  status: AnalysisProgress['status'];
  pass: number;
  depth: number;
  index?: number | null;
  total: number;
}

export function analysisSummary(
  live: LiveLike | null,
  stored: Pick<GameAnalysis, 'status' | 'depth'> | null,
): { text: string; busy: boolean; tone: 'busy' | 'done' | 'warn' | 'idle'; resumable: boolean } {
  if (live && (live.status === 'queued' || live.status === 'running')) {
    if (live.status === 'queued') return { text: 'Queued for deeper analysis', busy: true, tone: 'busy', resumable: false };
    const pct = live.index != null && live.total > 0 ? Math.round(((live.index + 1) / live.total) * 100) : 0;
    return { text: `Refining \u00b7 depth ${live.depth || '\u2026'} \u00b7 ${pct}%`, busy: true, tone: 'busy', resumable: false };
  }
  // Stopped (by the user, or by the engine) before the deepest pass: say so and offer to continue.
  if ((live?.status === 'failed' || live?.status === 'cancelled') && stored?.status === 'partial') {
    const why = live.status === 'failed' ? 'Analysis failed' : 'Analysis stopped';
    return { text: `${why} at depth ${stored.depth}`, busy: false, tone: 'warn', resumable: true };
  }
  if (live?.status === 'failed') return { text: 'Analysis failed', busy: false, tone: 'warn', resumable: false };
  if (stored?.status === 'partial') return { text: `Depth ${stored.depth} so far`, busy: false, tone: 'idle', resumable: false };
  if (stored) return { text: stored.depth > 0 ? `Depth ${stored.depth}` : 'Analysed', busy: false, tone: 'done', resumable: false };
  return { text: '', busy: false, tone: 'idle', resumable: false };
}
