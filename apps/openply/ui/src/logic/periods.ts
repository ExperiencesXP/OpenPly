/** The "played in the last …" intervals offered wherever games are filtered by date (Library, Insights). */

export type PeriodKey = 'all' | '1d' | '3d' | '7d' | '30d' | '90d' | '365d';

const DAY_MS = 86_400_000;

export const PERIODS: { key: PeriodKey; label: string; days: number | null }[] = [
  { key: 'all', label: 'All time', days: null },
  { key: '1d', label: 'Past day', days: 1 },
  { key: '3d', label: 'Last 3 days', days: 3 },
  { key: '7d', label: 'Last 7 days', days: 7 },
  { key: '30d', label: 'Last 30 days', days: 30 },
  { key: '90d', label: 'Last 90 days', days: 90 },
  { key: '365d', label: 'Last year', days: 365 },
];

/** The inclusive lower bound (Unix ms) for a period, or null for all time or an unknown key. */
export function periodSince(key: string, now: number): number | null {
  const days = PERIODS.find((p) => p.key === key)?.days ?? null;
  return days == null ? null : now - days * DAY_MS;
}
