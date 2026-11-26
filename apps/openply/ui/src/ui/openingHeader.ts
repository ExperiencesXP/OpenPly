import type { Opening } from '../data/types';
import { openingAtPly, openingDescription } from '../logic/opening';
import { escapeHtml, icons } from './icons';

export interface OpeningHeaderState {
  history: readonly (Opening | null)[] | undefined;
  ply: number;
  explorerOpen: boolean;
}

/** The opening card above review coaching. All markup is derived from the stepped-to position. */
export function renderOpeningHeader(state: OpeningHeaderState): string {
  const current = openingAtPly(state.history, state.ply);
  const opening = current.opening;
  const title = opening?.name ?? 'Opening not named';
  const description = openingDescription(opening);
  const meta = opening
    ? current.exact
      ? 'Named book position'
      : `Book ended after ply ${current.ply}`
    : 'No named book position has been reached yet.';
  return `<section class="opening-card" aria-label="Opening at the current position" data-exact="${current.exact}">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">${opening?.eco ? escapeHtml(opening.eco) : 'BOOK'}</span><h2>${escapeHtml(title)}</h2></div>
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
