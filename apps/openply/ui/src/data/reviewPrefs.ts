/** Review choices kept in browser storage. Storage can be blocked, so a choice may last one session. */
const VARIATION_LINES_KEY = 'openply.review.variationLines';

/** Whether the engine's two best lines show while a variation is explored. Off until asked for. */
export function readVariationLines(): boolean {
  try {
    return globalThis.localStorage?.getItem(VARIATION_LINES_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeVariationLines(on: boolean): void {
  try {
    if (on) globalThis.localStorage?.setItem(VARIATION_LINES_KEY, '1');
    else globalThis.localStorage?.removeItem(VARIATION_LINES_KEY);
  } catch {
    // The choice still holds for this session.
  }
}
