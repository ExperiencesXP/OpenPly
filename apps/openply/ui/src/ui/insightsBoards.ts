import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';

/** Mount the inert, owner-oriented thumbnails used by the Insights report. */
export function mountInsightBoards(root: HTMLElement): () => void {
  const boards: { api: Api; observer: ResizeObserver }[] = [];
  for (const host of root.querySelectorAll<HTMLElement>('.ins-brilliant-board, .ins-recurring-board')) {
    const fen = host.dataset['fenAfter'] ?? '';
    const uci = host.dataset['uci'] ?? '';
    if (!fen) {
      host.classList.add('is-unavailable');
      continue;
    }
    const api = Chessground(host, {
      fen,
      orientation: host.dataset['color'] === 'b' ? 'black' : 'white',
      lastMove: uci.length >= 4 ? ([uci.slice(0, 2), uci.slice(2, 4)] as never) : undefined,
      coordinates: false,
      // Input handlers are bound at construction; make the board inert through its state instead.
      viewOnly: false,
      animation: { enabled: false },
      highlight: { lastMove: true, check: true },
      movable: { free: false, color: undefined, showDests: false },
      premovable: { enabled: false },
      draggable: { enabled: false },
      selectable: { enabled: false },
      drawable: { enabled: false },
      disableContextMenu: true,
    });
    const observer = new ResizeObserver(() => {
      api.state.dom.bounds.clear();
      api.redrawAll();
    });
    observer.observe(host);
    boards.push({ api, observer });
  }
  return () => {
    for (const { api, observer } of boards) {
      observer.disconnect();
      api.destroy();
    }
  };
}
