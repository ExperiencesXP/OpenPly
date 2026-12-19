import type { GameOrigin, Opening } from '../data/types';
import { openingAtPly, openingDescription } from '../logic/opening';
import { formatRoute } from '../logic/router';
import { escapeHtml, icons } from './icons';

export interface OpeningHeaderState {
  history: readonly (Opening | null)[] | undefined;
  ply: number;
  explorerOpen: boolean;
  /** Set when this game began from a position inside another game. */
  origin?: GameOrigin | null;
}

/** The opening card above review coaching. All markup is derived from the stepped-to position. */
export function renderOpeningHeader(state: OpeningHeaderState): string {
  if (state.origin) {
    const origin = state.origin;
    const title = origin.ply > 0 ? `Ply ${origin.ply} from ` : 'Start position of ';
    return `<section class="opening-card" aria-label="Where this game started" data-exact="false">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">FROM</span><h2>${escapeHtml(title)}<button class="link" data-action="openOrigin" data-game="${escapeHtml(origin.game_id)}" data-ply="${origin.ply}" title="Open the source game at this position">${escapeHtml(origin.label.trim() || 'another game')}</button></h2></div>
      <p class="opening-description">This game began from that position, so there is no fresh opening to name. The source review opens at the same ply.</p>
      <div class="opening-card-meta"><span>Practice from another game</span><button class="opening-explorer-toggle" data-action="toggleOpeningExplorer" aria-expanded="${state.explorerOpen}" aria-controls="openingExplorer">${icons.library(15)}<span>Explorer</span>${state.explorerOpen ? icons.chevronUp(13) : icons.chevronDown(13)}</button></div>
    </div>
  </section>`;
  }
  const current = openingAtPly(state.history, state.ply);
  const opening = current.opening;
  const title = opening?.name ?? 'Opening not named';
  const description = openingDescription(opening);
  const meta = opening
    ? current.exact
      ? 'In opening book'
      : `Book ended after ply ${current.ply}`
    : 'No named book position has been reached yet.';
  return `<section class="opening-card" aria-label="Opening at the current position" data-exact="${current.exact}">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">${opening?.eco ? escapeHtml(opening.eco) : 'BOOK'}</span><h2>${opening ? `<a href="${formatRoute({ name: 'opening', opening: opening.name })}" title="Your record and recurring decisions in this opening">${escapeHtml(title)}</a>` : escapeHtml(title)}</h2></div>
      <p class="opening-description">${escapeHtml(description)}</p>
      <div class="opening-card-meta"><span>${escapeHtml(meta)}</span><button class="opening-explorer-toggle" data-action="toggleOpeningExplorer" aria-expanded="${state.explorerOpen}" aria-controls="openingExplorer">${icons.library(15)}<span>Explorer</span>${state.explorerOpen ? icons.chevronUp(13) : icons.chevronDown(13)}</button></div>
    </div>
  </section>`;
}

export class OpeningHeader {
  private last = '';

  constructor(private readonly host: HTMLElement) {}

  update(state: OpeningHeaderState): void {
    const html = renderOpeningHeader(state);
    if (html === this.last) return;
    this.last = html;
    this.host.innerHTML = html;
  }

  clear(): void {
    if (!this.last) return;
    this.last = '';
    this.host.innerHTML = '';
  }
}
