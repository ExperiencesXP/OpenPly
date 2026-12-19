import { renderMiniBoard } from './miniBoard';

/**
 * Draw the inert, owner-oriented thumbnails used by the Insights report (Brilliant moves,
 * recurring positions). They are static mini boards (see miniBoard.ts), so there is nothing to
 * measure or redraw when the report is shown, scrolled or resized; the returned cleanup is kept
 * for the view's lifecycle and has nothing to release.
 */
export function mountInsightBoards(root: HTMLElement): () => void {
  for (const host of root.querySelectorAll<HTMLElement>('.ins-brilliant-board, .ins-recurring-board, .ins-ladder-board')) {
    const fen = host.dataset['fenAfter'] ?? '';
    if (!fen) {
      host.classList.add('is-unavailable');
      continue;
    }
    renderMiniBoard(host, {
      fen,
      orientation: host.dataset['color'] === 'b' ? 'black' : 'white',
      lastMove: host.dataset['uci'] ?? null,
    });
  }
  return () => {};
}
