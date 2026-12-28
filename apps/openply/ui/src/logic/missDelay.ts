import { t as tr } from '../i18n';
import type { MissDelay } from '../data/types';

/** When a missed puzzle comes back. Mirrors `MissDelay` in crates/openply-puzzles/src/model.rs. */
export const DEFAULT_MISS_DELAY: MissDelay = { days: 1, up_to: null };
export const MAX_MISS_DAYS = 365;

const wholeDays = (value: unknown): value is number =>
  Number.isInteger(value) && (value as number) >= 1 && (value as number) <= MAX_MISS_DAYS;

/** A stored value as it can be used, or null when it is damaged. */
export function readMissDelay(value: unknown): MissDelay | null {
  if (typeof value !== 'object' || value === null) return null;
  const { days, up_to = null } = value as Partial<MissDelay>;
  if (!wholeDays(days) || (up_to !== null && (!wholeDays(up_to) || up_to < days))) return null;
  return { days, up_to };
}

/** The days for one miss, evenly between both ends of the range. */
export function pickMissDays({ days, up_to }: MissDelay, random = Math.random): number {
  return days + Math.floor(random() * ((up_to ?? days) - days + 1));
}

/** The two fields of the form. An empty second one turns the range off. */
export function validateMissDelay(days: string, upTo: string): { ok: true; delay: MissDelay } | { ok: false; message: string } {
  const read = (text: string) => /^\d+$/.test(text.trim()) ? Number(text) : Number.NaN;
  const delay = { days: read(days), up_to: upTo.trim() ? read(upTo) : null };
  if (!wholeDays(delay.days) || (delay.up_to !== null && !wholeDays(delay.up_to))) {
    return { ok: false, message: tr('settings.missDelayInvalid', { max: MAX_MISS_DAYS }) };
  }
  if (delay.up_to !== null && delay.up_to < delay.days) return { ok: false, message: tr('settings.missDelayOrder') };
  return { ok: true, delay };
}
