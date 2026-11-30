import { describe, expect, it } from 'vitest';
import { AUTO_SYNC_CHOICES, MINUTE_MS, STARTUP_GRACE_MS, autoSyncLabel, autoSyncMinutes, autoSyncOptions, isAutoSyncDue } from './autoSync';

const NOW = 1_800_000_000_000;
const acct = (auto_sync_minutes: number | null | undefined, last_sync_at: number | null) => ({ auto_sync_minutes, last_sync_at });

describe('auto-sync schedule', () => {
  it('treats a missing, null or non-positive interval as off', () => {
    expect(autoSyncMinutes({})).toBeNull();
    expect(autoSyncMinutes({ auto_sync_minutes: null })).toBeNull();
    expect(autoSyncMinutes({ auto_sync_minutes: 0 })).toBeNull();
    expect(autoSyncMinutes({ auto_sync_minutes: 60 })).toBe(60);
    expect(isAutoSyncDue(acct(null, null), NOW, { startup: true })).toBe(false);
  });

  it('syncs a never-synced account right away', () => {
    expect(isAutoSyncDue(acct(60, null), NOW)).toBe(true);
  });

  it('is due once a full interval has passed since the last sync', () => {
    expect(isAutoSyncDue(acct(60, NOW - 59 * MINUTE_MS), NOW)).toBe(false);
    expect(isAutoSyncDue(acct(60, NOW - 60 * MINUTE_MS), NOW)).toBe(true);
  });

  it('catches up on app start unless the account was synced moments ago', () => {
    expect(isAutoSyncDue(acct(1440, NOW - 10 * MINUTE_MS), NOW, { startup: true })).toBe(true);
    expect(isAutoSyncDue(acct(1440, NOW - STARTUP_GRACE_MS + 1), NOW, { startup: true })).toBe(false);
  });

  it('waits a full interval after a failed attempt (which leaves last_sync_at alone)', () => {
    const stale = acct(30, NOW - 5 * 60 * MINUTE_MS);
    expect(isAutoSyncDue(stale, NOW, { lastAttemptAt: NOW - MINUTE_MS })).toBe(false);
    expect(isAutoSyncDue(stale, NOW, { startup: true, lastAttemptAt: NOW - MINUTE_MS })).toBe(false);
    expect(isAutoSyncDue(stale, NOW, { lastAttemptAt: NOW - 30 * MINUTE_MS })).toBe(true);
  });

  it('labels the intervals and keeps an unlisted stored interval selectable', () => {
    expect(AUTO_SYNC_CHOICES[0]).toEqual({ minutes: null, label: 'Off' });
    expect(autoSyncLabel(60)).toBe('Hourly');
    expect(autoSyncLabel(1440)).toBe('Daily');
    expect(autoSyncLabel(120)).toBe('Every 2 hours');
    expect(autoSyncLabel(2880)).toBe('Every 2 days');
    expect(autoSyncLabel(45)).toBe('Every 45 min');
    expect(autoSyncOptions(60)).toBe(AUTO_SYNC_CHOICES);
    expect(autoSyncOptions(45).map((c) => c.minutes)).toEqual([null, 15, 30, 45, 60, 360, 1440]);
  });
});
