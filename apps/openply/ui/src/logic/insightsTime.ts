import type { InsightsFilterWire } from '../data/insightsTypes';

type Clock = Pick<InsightsFilterWire, 'tz_offset_min' | 'tz_transitions'>;
let cached: { zone: string; year: number; clock: Clock } | undefined;

/** Send the webview's zone rules once per report, independent of the number of games. */
export function localClock(now: number): Clock {
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const year = new Date(now).getUTCFullYear();
  if (cached?.zone === zone && cached.year === year) return cached.clock;
  const clock = clockHistory(Date.UTC(1900, 0), Date.UTC(year + 1, 0), t => new Date(t).getTimezoneOffset());
  cached = { zone, year, clock };
  return clock;
}

/** Look for changes a day at a time, then locate the first instant with the new offset. */
export function clockHistory(start: number, end: number, offset: (t: number) => number): Clock {
  const day = 86_400_000;
  const initial = offset(start);
  let previous = initial;
  const transitions: [number, number][] = [];
  for (let t = start + day; t <= end; t += day) {
    const next = offset(t);
    if (previous === next) continue;
    let lo = t - day;
    let hi = t;
    while (hi - lo > 1) {
      const mid = Math.floor((lo + hi) / 2);
      if (offset(mid) === previous) lo = mid;
      else hi = mid;
    }
    transitions.push([hi, next]);
    previous = next;
  }
  return { tz_offset_min: initial, tz_transitions: transitions };
}

/** A start at midnight UTC means that only the date of the game is known. */
export const isDateOnly = (t: number): boolean => t % 86_400_000 === 0;

/** Whether a game started in the filter's period. */
export function inPeriod(t: number, f: InsightsFilterWire): boolean {
  const from = isDateOnly(t) ? f.date_only_from ?? f.since_ms : f.since_ms;
  const to = isDateOnly(t) ? f.date_only_to ?? f.until_ms : f.until_ms;
  return (from == null || t >= from) && (to == null || t <= to);
}

/** Use the same offset as the report, including for saved reports from another zone. */
export function hourKey(t: number, clock: Clock): string {
  const changes = clock.tz_transitions ?? [];
  let lo = 0;
  let hi = changes.length;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (changes[mid]![0] <= t) lo = mid + 1;
    else hi = mid;
  }
  const offset = changes[lo - 1]?.[1] ?? clock.tz_offset_min ?? 0;
  const h = new Date(t - offset * 60_000).getUTCHours();
  return h < 6 ? 'night' : h < 12 ? 'morning' : h < 18 ? 'afternoon' : 'evening';
}
