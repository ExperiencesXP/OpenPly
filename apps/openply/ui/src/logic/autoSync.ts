import type { Account } from '../data/appTypes';

/**
 * Automatic account sync: which linked accounts are due for an incremental sync. The interval is
 * stored per account by the backend (`auto_sync_minutes`); the app syncs an auto-sync account when
 * it starts and then every interval. Each run is the ordinary sync, which only asks the platform
 * for games newer than the newest one already imported.
 */

export const MINUTE_MS = 60_000;

/** The choices offered per account; `null` is off. */
export const AUTO_SYNC_CHOICES: { minutes: number | null; label: string }[] = [
  { minutes: null, label: 'Off' },
  { minutes: 15, label: 'Every 15 min' },
  { minutes: 30, label: 'Every 30 min' },
  { minutes: 60, label: 'Hourly' },
  { minutes: 360, label: 'Every 6 hours' },
  { minutes: 1440, label: 'Daily' },
];

/** How often the app looks for due accounts. */
export const AUTO_SYNC_TICK_MS = MINUTE_MS;

/** On start an auto-sync account is synced unless it was synced this recently (a quick restart). */
export const STARTUP_GRACE_MS = 2 * MINUTE_MS;

export function autoSyncMinutes(a: Pick<Account, 'auto_sync_minutes'>): number | null {
  const m = a.auto_sync_minutes;
  return typeof m === 'number' && Number.isFinite(m) && m > 0 ? m : null;
}

/** "Hourly", or a plain wording for an interval the menu does not list. */
export function autoSyncLabel(minutes: number | null): string {
  const listed = AUTO_SYNC_CHOICES.find((c) => c.minutes === minutes);
  if (listed) return listed.label;
  if (minutes == null) return 'Off';
  if (minutes % 1440 === 0) return `Every ${minutes / 1440} days`;
  if (minutes % 60 === 0) return `Every ${minutes / 60} hours`;
  return `Every ${minutes} min`;
}

/** The menu for one account: the listed choices plus its own interval when it is not one of them. */
export function autoSyncOptions(current: number | null): { minutes: number | null; label: string }[] {
  if (AUTO_SYNC_CHOICES.some((c) => c.minutes === current)) return AUTO_SYNC_CHOICES;
  return [...AUTO_SYNC_CHOICES, { minutes: current, label: autoSyncLabel(current) }].sort((a, b) => (a.minutes ?? 0) - (b.minutes ?? 0));
}

/**
 * Whether an account should be synced now. `lastAttemptAt` is the last automatic try (kept by the
 * app, so a failing sync, which leaves `last_sync_at` alone, waits a full interval before retrying).
 */
export function isAutoSyncDue(
  account: Pick<Account, 'auto_sync_minutes' | 'last_sync_at'>,
  now: number,
  opts: { startup?: boolean; lastAttemptAt?: number | null } = {},
): boolean {
  const minutes = autoSyncMinutes(account);
  if (minutes == null) return false;
  const last = Math.max(account.last_sync_at ?? -Infinity, opts.lastAttemptAt ?? -Infinity);
  if (!Number.isFinite(last)) return true;
  const wait = opts.startup && opts.lastAttemptAt == null ? Math.min(STARTUP_GRACE_MS, minutes * MINUTE_MS) : minutes * MINUTE_MS;
  return now - last >= wait;
}
