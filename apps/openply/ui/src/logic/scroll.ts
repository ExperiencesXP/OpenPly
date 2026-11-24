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
 * The section the reader is in: the last one whose top has reached the sticky edge. At the very
 * bottom of the page the last section wins, even when it is too short to reach the top.
 */
export function currentSection(
  tops: { id: string; top: number }[],
  edge: number,
  atBottom: boolean,
): string | null {
  if (tops.length === 0) return null;
  if (atBottom) return tops[tops.length - 1]!.id;
  let current = tops[0]!.id;
  for (const t of tops) if (t.top <= edge + 1) current = t.id;
  return current;
}
