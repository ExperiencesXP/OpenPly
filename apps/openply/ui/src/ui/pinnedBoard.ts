import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { formatScore } from '../logic/evalmath';
import { isSpoilerHidden } from '../logic/spoilerFree';
import { orientation, turnOf } from '../state/selectors';
import type { AppState } from '../state/store';
import { escapeHtml, icons } from './icons';

/** Side-by-side view-only pinned comparison board. */
export class PinnedBoardView {
  private cg: Api | null = null;
  private hostEl: HTMLElement | null = null;
  private lastKey = '';
  private lastSize = 0;

  constructor(private readonly root: HTMLElement) {
    new ResizeObserver(() => this.redraw()).observe(root);
  }

  redraw(): void {
    if (!this.cg) return;
    this.cg.state.dom.bounds.clear();
    this.cg.redrawAll();
  }

  update(s: AppState): void {
    const pinned = s.pinnedBoard;
    if (!pinned || !s.bundle || s.screen !== 'review') {
      this.root.hidden = true;
      if (this.lastKey) {
        this.lastKey = '';
        this.cg?.destroy();
        this.cg = null;
        this.hostEl = null;
        this.root.innerHTML = '';
      }
      return;
    }

    this.root.hidden = false;
    const size = s.layout.pinnedBoard || 200;
    const orient = orientation(s) === 'w' ? 'white' : 'black';
    const hidden = isSpoilerHidden(s);
    const scoreText = !hidden && pinned.score ? formatScore(pinned.score) : '';
    const key = `${pinned.fen}|${pinned.label}|${scoreText}|${orient}|${hidden}|${size}`;
    if (key === this.lastKey) return;
    this.lastKey = key;

    if (!this.cg || !this.hostEl) {
      this.root.innerHTML = `
        <header class="pinned-head">
          <div class="pinned-title">
            <span class="pinned-badge">${icons.pin(13)} Pinned</span>
            <strong class="pinned-label"></strong>
          </div>
          <div class="pinned-actions">
            <span class="pinned-eval" hidden></span>
            <button class="chip-btn" data-action="jumpPinned" title="Return active board to this pinned position">Go to</button>
            <button class="icon-btn" data-action="unpinBoard" aria-label="Unpin comparison board" title="Unpin">${icons.close(16)}</button>
          </div>
        </header>
        <div class="pinned-sq"><div class="cg-host"></div></div>`;
      this.hostEl = this.root.querySelector<HTMLElement>('.cg-host');
      if (this.hostEl) {
        this.cg = Chessground(this.hostEl, {
          viewOnly: true,
          coordinates: true,
          animation: { enabled: false },
          highlight: { lastMove: true, check: true },
        });
      }
    }

    const labelEl = this.root.querySelector<HTMLElement>('.pinned-label');
    if (labelEl) labelEl.textContent = pinned.label;
    const evalEl = this.root.querySelector<HTMLElement>('.pinned-eval');
    if (evalEl) {
      evalEl.textContent = scoreText;
      evalEl.hidden = !scoreText;
    }
    const sqEl = this.root.querySelector<HTMLElement>('.pinned-sq');
    if (sqEl) {
      sqEl.style.width = `${size}px`;
      sqEl.style.height = `${size}px`;
    }

    const turn = turnOf(pinned.fen) === 'w' ? 'white' : 'black';
    this.cg?.set({
      fen: pinned.fen,
      orientation: orient,
      turnColor: turn,
      lastMove: pinned.lastMove ? (pinned.lastMove as never) : undefined,
    });
    if (size !== this.lastSize) {
      this.lastSize = size;
      requestAnimationFrame(() => this.redraw());
    }
  }
}

export function renderPinnedSummaryText(s: AppState): string {
  const pinned = s.pinnedBoard;
  if (!pinned) return '';
  return `${escapeHtml(pinned.label)}${!isSpoilerHidden(s) && pinned.score ? ` (${formatScore(pinned.score)})` : ''}`;
}
