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

const MODEL_HINT_KEY = 'openply.coach.modelHintSeen';

/** Whether the coach has already said that typed questions need a model. It says so once. */
export function readModelHintSeen(): boolean {
  try {
    return globalThis.localStorage?.getItem(MODEL_HINT_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeModelHintSeen(): void {
  try {
    globalThis.localStorage?.setItem(MODEL_HINT_KEY, '1');
  } catch {
    // Said again next time.
  }
}

const MODEL_KEY = 'openply.coach.model.';

/** The model an Ask Coach box last picked (`review`, `analysis`, `insights`). */
export function readCoachModel(box: string): string | null {
  try {
    return globalThis.localStorage?.getItem(MODEL_KEY + box) ?? null;
  } catch {
    return null;
  }
}

export function writeCoachModel(box: string, model: string): void {
  try {
    globalThis.localStorage?.setItem(MODEL_KEY + box, model);
  } catch {
    // Not remembered this time.
  }
}
