import type { Color } from '../data/types';
import { squarePercent, type BoardModel } from '../state/boardModel';
import { classBadge } from './icons';

/** Mount inside Chessground's rounded container so the glyph tracks the piece at any zoom. */
export function badgeLayer(): HTMLElement {
  const layer = document.createElement('div');
  layer.className = 'badge-layer';
  layer.setAttribute('aria-hidden', 'true');
  return layer;
}

export function boardBadge(badge: BoardModel['badge'], orientation: Color): string {
  if (!badge) return '';
  const { x, y } = squarePercent(badge.square, orientation);
  const edges = `${x >= 87.5 ? ' edge-r' : ''}${y <= 0 ? ' edge-t' : ''}`;
  const tricky = badge.tricky ? '<span class="tricky-badge" title="Tricky">!?</span>' : '';
  return `<div class="board-badge${edges}" style="left:${x + 12.5}%;top:${y}%">${classBadge(badge.cls, 28)}${tricky}</div>`;
}
