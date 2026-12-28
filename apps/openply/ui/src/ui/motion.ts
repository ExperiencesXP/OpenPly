/**
 * Reduced motion for the movement CSS cannot reach: board piece animation and scripted scrolling.
 * CSS transitions and keyframes are handled by the `prefers-reduced-motion` blocks in the styles.
 */

const QUERY = '(prefers-reduced-motion: reduce)';

export function prefersReducedMotion(): boolean {
  return typeof matchMedia === 'function' && matchMedia(QUERY).matches;
}

/** `'smooth'` unless the system asks for reduced motion. */
export function scrollBehavior(): ScrollBehavior {
  return prefersReducedMotion() ? 'auto' : 'smooth';
}

/** Chessground's `animation` option: pieces jump instead of gliding under reduced motion. */
export function boardAnimation(duration: number): { enabled: boolean; duration: number } {
  return { enabled: !prefersReducedMotion(), duration };
}
