/**
 * Per-viewer Library conveniences kept in browser storage. Storage can be missing or blocked, so
 * reads fall back to the default and writes are best-effort.
 */
const SPOILER_FREE_KEY = 'openply.library.spoilerFree';

/** Whether the Library hides results and opens games as a replay without spoilers. */
export function readSpoilerFreeLibrary(): boolean {
  try {
    return globalThis.localStorage?.getItem(SPOILER_FREE_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeSpoilerFreeLibrary(on: boolean): void {
  try {
    if (on) globalThis.localStorage?.setItem(SPOILER_FREE_KEY, '1');
    else globalThis.localStorage?.removeItem(SPOILER_FREE_KEY);
  } catch {
    // Not remembered this time; the choice still holds for the session.
  }
}
