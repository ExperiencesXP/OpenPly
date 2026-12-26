/**
 * Per-viewer analysis board UI preferences kept in browser storage. Storage can be missing or
 * blocked (private windows, tests), so reads fall back to defaults and writes are best-effort.
 */
const OPENING_COLLAPSED_KEY = 'openply.analysis.openingCollapsed';

/** Whether the Analysis board's opening description panel is collapsed to its title bar. */
export function readAnalysisOpeningCollapsed(): boolean {
  try {
    return globalThis.localStorage?.getItem(OPENING_COLLAPSED_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeAnalysisOpeningCollapsed(collapsed: boolean): void {
  try {
    if (collapsed) globalThis.localStorage?.setItem(OPENING_COLLAPSED_KEY, '1');
    else globalThis.localStorage?.removeItem(OPENING_COLLAPSED_KEY);
  } catch {
    // Storage unavailable (private mode): choice still holds for this session.
  }
}
