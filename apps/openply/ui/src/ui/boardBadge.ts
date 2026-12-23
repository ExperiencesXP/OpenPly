import type { Color } from '../data/types';
import { squarePercent, type BoardModel } from '../state/boardModel';
import { classBadge, trickyBadge } from './icons';

function layerElement(): HTMLElement {
  const layer = document.createElement('div');
  layer.className = 'badge-layer';
  layer.setAttribute('aria-hidden', 'true');
  return layer;
}

/** Mount `el` inside Chessground's rounded container so the glyph tracks the piece at any zoom. */
export class BadgeLayer {
  private shown = '';

  constructor(readonly el: HTMLElement = layerElement()) {}

  /**
   * Boards render on every state change, many times a second while the coach writes. The badge is
   * replaced only for another badge or another position, because each new one fades in.
   */
  show(badge: BoardModel['badge'], orientation: Color, position: string): void {
    const html = boardBadge(badge, orientation);
    const key = html && `${position}|${html}`;
    if (key === this.shown) return;
    this.shown = key;
    this.el.innerHTML = html;
  }
}

export function boardBadge(badge: BoardModel['badge'], orientation: Color): string {
  if (!badge) return '';
  const { x, y } = squarePercent(badge.square, orientation);
  const edges = `${x >= 87.5 ? ' edge-r' : ''}${y <= 0 ? ' edge-t' : ''}`;
  const tricky = badge.tricky ? trickyBadge(28) : '';
  return `<div class="board-badge${edges}" style="left:${x + 12.5}%;top:${y}%">${tricky}${classBadge(badge.cls, 28)}</div>`;
}
