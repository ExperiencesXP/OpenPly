/** Pure scroll arithmetic for in-page section navigation (the settings sections). */

export interface SectionGeometry {
  /** Viewport top of the section card. */
  cardTop: number;
  /** Viewport top of the scroll container. */
  bodyTop: number;
  /** The container's current scrollTop. */
  scrollTop: number;
  /** scrollHeight - clientHeight of the container. */
  maxScroll: number;
  /** Height of whatever sticks to the container's top edge (the section list in portrait). */
  stickyOffset: number;
  /** Breathing room between the sticky edge and the section. */
  gap?: number;
}

/** scrollTop of the container that puts the section just under the sticky edge, clamped to the range. */
export function sectionScrollTop(g: SectionGeometry): number {
  const target = g.scrollTop + (g.cardTop - g.bodyTop) - g.stickyOffset - (g.gap ?? 8);
  return Math.max(0, Math.min(g.maxScroll, Math.round(target)));
}

/**
 * The section to highlight. A section the reader asked for wins: near the end of the page the
 * scroll is clamped, so its position alone cannot tell it apart from the sections below. Otherwise
 * it is the last one whose top has reached the sticky edge, or the last section at the very bottom
 * of a scrolled page, even when it is too short to reach the top.
 */
export function currentSection(
  tops: { id: string; top: number }[],
  edge: number,
  atBottom: boolean,
  requested: string | null = null,
): string | null {
  if (tops.length === 0) return null;
  if (requested !== null && tops.some((t) => t.id === requested)) return requested;
  if (atBottom) return tops[tops.length - 1]!.id;
  let current = tops[0]!.id;
  for (const t of tops) if (t.top <= edge + 1) current = t.id;
  return current;
}

/** True at the end of a page that has been scrolled; a page that fits entirely has no bottom. */
export function isAtBottom(scrollTop: number, maxScroll: number): boolean {
  return scrollTop > 0 && scrollTop >= maxScroll - 1;
}

const SCROLL_KEYS = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' ']);

/** Whether a key press moves the page. Form controls use these keys for themselves. */
export function isScrollKey(key: string, inFormControl: boolean): boolean {
  return !inFormControl && SCROLL_KEYS.has(key);
}
