import { t as tr } from '../i18n';

/** The "played in the last …" intervals offered wherever games are filtered by date (Library, Insights). */

export type PeriodKey = 'all' | '1d' | '3d' | '7d' | '30d' | '90d' | '365d';

const DAY_MS = 86_400_000;

export const PERIODS: { key: PeriodKey; label: string; days: number | null }[] = [
  { key: 'all', get label() { return tr('period.all'); }, days: null },
  { key: '1d', get label() { return tr('period.1d'); }, days: 1 },
  { key: '3d', get label() { return tr('period.3d'); }, days: 3 },
  { key: '7d', get label() { return tr('period.7d'); }, days: 7 },
  { key: '30d', get label() { return tr('period.30d'); }, days: 30 },
  { key: '90d', get label() { return tr('period.90d'); }, days: 90 },
  { key: '365d', get label() { return tr('period.365d'); }, days: 365 },
];

/** The inclusive lower bound (Unix ms) for a period, or null for all time or an unknown key. */
export function periodSince(key: string, now: number): number | null {
  const days = PERIODS.find((p) => p.key === key)?.days ?? null;
  return days == null ? null : now - days * DAY_MS;
}
