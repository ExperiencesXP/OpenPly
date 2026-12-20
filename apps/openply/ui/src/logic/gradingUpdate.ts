import type { AppSource, GradingStatus, RegradeReport } from '../data/appTypes';

/** Games regraded per backend call; small enough that the progress bar moves steadily. */
export const REGRADE_BATCH = 25;

export interface RegradeSummary {
  updated: number;
  skipped: number;
  failed: number;
  changedPlies: number;
  /** Net change in Brilliant plies across the archive (positive: more Brilliants). */
  brilliantDelta: number;
  classDeltas: Record<string, number>;
}

/** Whether the first-launch notice should open: stale games, and not already seen for these rules. */
export function shouldShowGradingNotice(status: GradingStatus | null | undefined): boolean {
  return !!status && status.stale_count > 0 && !status.notice_seen;
}

/**
 * Regrade every stale game in batches, reporting `(done, total)` after each. Games that cannot be
 * regraded (no stored evals) are skipped and left to regrade when opened, so the loop always ends.
 */
export async function regradeAll(
  source: AppSource,
  total: number,
  onProgress: (done: number, total: number) => void = () => undefined,
  batch = REGRADE_BATCH,
): Promise<RegradeSummary> {
  const summary: RegradeSummary = { updated: 0, skipped: 0, failed: 0, changedPlies: 0, brilliantDelta: 0, classDeltas: {} };
  if (!source.regradeStaleGames) return summary;
  let skip = 0;
  onProgress(0, total);
  for (;;) {
    const report: RegradeReport = await source.regradeStaleGames(batch, skip);
    summary.updated += report.updated;
    summary.skipped += report.skipped;
    summary.failed += report.failed;
    summary.changedPlies += report.changed_plies;
    for (const [cls, delta] of Object.entries(report.class_deltas)) {
      summary.classDeltas[cls] = (summary.classDeltas[cls] ?? 0) + delta;
    }
    skip = report.unreachable;
    onProgress(Math.min(total, summary.updated + summary.skipped + summary.failed), total);
    const worked = report.updated + report.skipped + report.failed;
    if (report.remaining <= 0 || worked === 0) break;
  }
  summary.brilliantDelta = summary.classDeltas['brilliant'] ?? 0;
  return summary;
}
