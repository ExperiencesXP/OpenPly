import type { AppSource, GradingStatus, RegradeReport } from '../data/appTypes';

/** Games regraded per backend call; small enough that the progress bar moves steadily. */
export const REGRADE_BATCH = 25;

export interface RegradeSummary {
  updated: number;
  /** Stale games without their own stored evals; these need fresh engine analysis. */
  skipped: number;
  failed: number;
  changedPlies: number;
  elapsedMs: number;
  /** Net change in Brilliant plies across the archive (positive: more Brilliants). */
  brilliantDelta: number;
  classDeltas: Record<string, number>;
}

/** Whether the first-launch notice should open: stale games, and not already seen for these rules. */
export function shouldShowGradingNotice(status: GradingStatus | null | undefined): boolean {
  return !!status && status.stale_count > 0 && !status.notice_seen;
}

/**
 * Regrade every game with stored evals in batches, reporting `(done, total)` after each. Each call
 * re-reads the current stale set, so concurrent archive changes cannot invalidate a positional cursor.
 */
export async function regradeAll(
  source: AppSource,
  total: number,
  onProgress: (done: number, total: number) => void = () => undefined,
  batch = REGRADE_BATCH,
): Promise<RegradeSummary> {
  const started = Date.now();
  const summary: RegradeSummary = {
    updated: 0,
    skipped: 0,
    failed: 0,
    changedPlies: 0,
    elapsedMs: 0,
    brilliantDelta: 0,
    classDeltas: {},
  };
  if (!source.regradeStaleGames) return summary;
  onProgress(0, total);
  const excluded: Array<[string, string]> = [];
  while (total > 0) {
    const report: RegradeReport = await source.regradeStaleGames(batch, excluded);
    excluded.push(...report.failed_keys);
    summary.updated += report.updated;
    summary.skipped = report.skipped;
    summary.failed += report.failed;
    summary.changedPlies += report.changed_plies;
    for (const [cls, delta] of Object.entries(report.class_deltas)) {
      summary.classDeltas[cls] = (summary.classDeltas[cls] ?? 0) + delta;
    }
    onProgress(Math.min(total, summary.updated + summary.failed), total);
    const worked = report.updated + report.failed;
    if (report.remaining <= 0 || worked === 0) break;
  }
  summary.brilliantDelta = summary.classDeltas['brilliant'] ?? 0;
  summary.elapsedMs = Date.now() - started;
  return summary;
}
