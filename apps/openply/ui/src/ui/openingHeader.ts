import { t as tr } from '../i18n';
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
    const title = origin.ply > 0 ? `${tr('boardView.openingHeader.plyFrom', { value: origin.ply })} ` : `${tr('boardView.openingHeader.startPositionOf')} `;
    return `<section class="opening-card" aria-label="${tr('boardView.openingHeader.whereThisGameStarted')}" data-exact="false">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">${tr('boardView.openingHeader.from')}</span><h2>${escapeHtml(title)}<button class="link" data-action="openOrigin" data-game="${escapeHtml(origin.game_id)}" data-ply="${origin.ply}" title="${tr('summary.sourceGameLink')}">${escapeHtml(origin.label.trim() || tr('summary.anotherGame'))}</button></h2></div>
      <p class="opening-description">${tr('boardView.openingHeader.thisGameBeganFromThatPosition')}</p>
      <div class="opening-card-meta"><span>${tr('boardView.openingHeader.practiceFromAnotherGame')}</span><button class="opening-explorer-toggle" data-action="toggleOpeningExplorer" aria-expanded="${state.explorerOpen}" aria-controls="openingExplorer">${icons.library(15)}<span>${tr('boardView.openingHeader.explorer')}</span>${state.explorerOpen ? icons.chevronUp(13) : icons.chevronDown(13)}</button></div>
    </div>
  </section>`;
  }
  const current = openingAtPly(state.history, state.ply);
  const opening = current.opening;
  const title = opening?.name ?? tr('boardView.openingHeader.openingNotIdentifiedYet');
  const description = opening ? `<p class="opening-description">${escapeHtml(openingDescription(opening))}</p>` : '';
  const meta = opening
    ? current.exact
      ? tr('boardView.openingHeader.inOpeningBook')
      : tr('boardView.openingHeader.bookEndedAfterPly', { value: current.ply ?? 0 })
    : tr('boardView.openingHeader.noNamedBookPositionHasBeen');
  return `<section class="opening-card" aria-label="${tr('boardView.openingHeader.openingAtTheCurrentPosition')}" data-exact="${current.exact}">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">${opening?.eco ? escapeHtml(opening.eco) : tr('boardView.opening.book')}</span><h2>${opening ? `<a href="${formatRoute({ name: 'opening', opening: opening.name })}" title="${tr('boardView.openingHeader.yourRecordAndRecurringDecisionsIn')}">${escapeHtml(title)}</a>` : escapeHtml(title)}</h2></div>
      ${description}
      <div class="opening-card-meta"><span>${escapeHtml(meta)}</span><button class="opening-explorer-toggle" data-action="toggleOpeningExplorer" aria-expanded="${state.explorerOpen}" aria-controls="openingExplorer">${icons.library(15)}<span>${tr('boardView.openingHeader.explorer')}</span>${state.explorerOpen ? icons.chevronUp(13) : icons.chevronDown(13)}</button></div>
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
