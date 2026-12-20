import type { Api } from '@lichess-org/chessground/api';
import { renderResized } from '@lichess-org/chessground/render';

/**
 * Keeps a Chessground board's pieces and squares on its painted checkerboard.
 *
 * Chessground places pieces, squares, move dots and highlights with pixel translations computed
 * from a *cached* `getBoundingClientRect()` of the board, while the checkerboard (a background
 * image), the coordinates and OpenPly's SVG overlay are laid out from the board's own CSS size.
 * Those two agree only while nothing scales the board. If the cache is filled while an ancestor is
 * scaled (an entrance animation, the window settling its size or display scale) the pieces stay on
 * a slightly larger or smaller grid than the board until something clears the cache: a steady
 * drift of a few pixels towards the far corner.
 *
 * `fitBoard` removes the second source of truth: the board's bounds are re-measured on every use
 * and their size is the board's layout size (the exact width Chessground gave its container), so
 * translations are always whole squares of the painted grid. The position on screen still comes
 * from the live rect, so clicks and drags map to the right square. It also redraws on the changes
 * a ResizeObserver does not report: display scale changes, web fonts loading, and animations or
 * transitions ending on an ancestor.
 */
export interface BoardFit {
  /** Re-measure and redraw the whole board (Chessground's `redrawAll`, then re-fit). */
  redraw(): void;
  dispose(): void;
}

type Bounds = Api['state']['dom']['bounds'];

/** The board's exact layout size: the width/height Chessground set on its container. */
export function layoutSize(container: HTMLElement, board: HTMLElement): { width: number; height: number } {
  const width = parseFloat(container.style.width);
  const height = parseFloat(container.style.height);
  if (width > 0 && height > 0) return { width, height };
  return { width: board.clientWidth, height: board.clientHeight };
}

/** Bounds that never go stale and always use the layout size for the grid. */
export function liveBounds(cg: Api): Bounds {
  const measure = (() => {
    const { board, container } = cg.state.dom.elements;
    const rect = board.getBoundingClientRect();
    const { width, height } = layoutSize(container, board);
    if (!(width > 0) || !(height > 0)) return rect;
    return new DOMRect(rect.left, rect.top, width, height);
  }) as Bounds;
  measure.clear = () => {};
  return measure;
}

/**
 * Size the board like Chessground does (a whole number of device pixels per square, as large as
 * fits), but from the frame's layout size: Chessground reads the on-screen rect, which is off by
 * any scale an ancestor has at that moment, and nothing re-sizes the board when that scale ends.
 */
export function fitContainer(cg: Api): void {
  const { wrap, container } = cg.state.dom.elements;
  const style = getComputedStyle(wrap);
  const frameWidth = parseFloat(style.width);
  const frameHeight = parseFloat(style.height);
  if (!(frameWidth > 0) || !(frameHeight > 0)) return;
  const dpr = globalThis.devicePixelRatio || 1;
  const width = (Math.floor((frameWidth * dpr) / 8) * 8) / dpr;
  const height = width * (frameHeight / frameWidth);
  if (container.style.width !== `${width}px`) container.style.width = `${width}px`;
  if (container.style.height !== `${height}px`) container.style.height = `${height}px`;
}

/**
 * Install live bounds on the board's current DOM state (Chessground replaces it on `redrawAll`) and
 * re-place every piece and square from them: Chessground's normal render only moves pieces that
 * changed square, so pieces placed from a stale measurement would otherwise stay where they are.
 */
export function installLiveBounds(cg: Api): void {
  fitContainer(cg);
  cg.state.dom.bounds = liveBounds(cg);
  renderResized(cg.state);
}

/**
 * Fit `cg` to `root` (the element whose size decides the board's size). Call `redraw()` instead of
 * `cg.redrawAll()`, and `dispose()` before `cg.destroy()`.
 */
export function fitBoard(cg: Api, root: HTMLElement): BoardFit {
  let disposed = false;
  let frame = 0;
  const redraw = (): void => {
    if (disposed) return;
    cg.redrawAll();
    // redrawAll renders at once from a fresh cached measurement; re-place from live bounds.
    installLiveBounds(cg);
  };
  const later = (): void => {
    if (disposed || frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      redraw();
    });
  };
  // Chessground measured once while constructing; re-place everything from live bounds.
  installLiveBounds(cg);

  const resize = new ResizeObserver(() => redraw());
  resize.observe(root);

  // A display scale change (another monitor, OS scaling) changes the whole-device-pixel board size
  // Chessground picks, without any CSS size change a ResizeObserver would see.
  let media: MediaQueryList | null = null;
  const onScale = (): void => {
    watchScale();
    later();
  };
  const watchScale = (): void => {
    media?.removeEventListener('change', onScale);
    media = typeof matchMedia === 'function' ? matchMedia(`(resolution: ${globalThis.devicePixelRatio || 1}dppx)`) : null;
    media?.addEventListener('change', onScale);
  };
  watchScale();

  // An ancestor that stops animating (an entrance transform) or finishes a transition.
  const onSettle = (event: Event): void => {
    const target = event.target;
    if (target instanceof Node && target !== root && target.contains(root)) later();
  };
  document.addEventListener('animationend', onSettle, true);
  document.addEventListener('transitionend', onSettle, true);
  void document.fonts?.ready.then(later);

  return {
    redraw,
    dispose(): void {
      disposed = true;
      if (frame) cancelAnimationFrame(frame);
      resize.disconnect();
      media?.removeEventListener('change', onScale);
      document.removeEventListener('animationend', onSettle, true);
      document.removeEventListener('transitionend', onSettle, true);
    },
  };
}
