/**
 * Per-viewer coach-card conveniences kept in browser storage. Storage can be missing or blocked
 * (private windows, previews), so every read falls back to the default and every write is
 * best-effort.
 */
const DEEPER_PINNED_KEY = 'openply.coach.deeperPinned';

/** Whether the coach's "More" section stays open from move to move. */
export function readDeeperPinned(): boolean {
  try {
    return globalThis.localStorage?.getItem(DEEPER_PINNED_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeDeeperPinned(pinned: boolean): void {
  try {
    if (pinned) globalThis.localStorage?.setItem(DEEPER_PINNED_KEY, '1');
    else globalThis.localStorage?.removeItem(DEEPER_PINNED_KEY);
  } catch {
    // Not remembered this time; the pin still holds for the session.
  }
}
