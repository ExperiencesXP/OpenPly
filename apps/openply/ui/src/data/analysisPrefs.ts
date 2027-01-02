/**
 * Per-viewer analysis board UI preferences kept in browser storage. Storage can be missing or
 * blocked (private windows, tests), so reads fall back to defaults and writes are best-effort.
 */
const BADGES_KEY = 'openply.analysis.badges';
const ONLINE_EXPLORER_KEY = 'openply.analysis.onlineExplorer';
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

/** Whether the Analysis board may look its positions up in Lichess's opening database. Off until chosen. */
export function readAnalysisOnlineExplorer(): boolean {
  try {
    return globalThis.localStorage?.getItem(ONLINE_EXPLORER_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeAnalysisOnlineExplorer(on: boolean): void {
  try {
    if (on) globalThis.localStorage?.setItem(ONLINE_EXPLORER_KEY, '1');
    else globalThis.localStorage?.removeItem(ONLINE_EXPLORER_KEY);
  } catch {
    // Storage unavailable (private mode): choice still holds for this session.
  }
}

/** Whether Review mode puts the grade on the moved piece; null until the button was used. */
export function readAnalysisBadges(): boolean | null {
  try {
    const stored = globalThis.localStorage?.getItem(BADGES_KEY);
    return stored == null ? null : stored === '1';
  } catch {
    return null;
  }
}

export function writeAnalysisBadges(on: boolean): void {
  try {
    globalThis.localStorage?.setItem(BADGES_KEY, on ? '1' : '0');
  } catch {
    // Storage unavailable (private mode): choice still holds for this session.
  }
}
