import { t as tr } from '../i18n';
import type { WikibooksExcerpt } from '../data/appTypes';
import type { GameOrigin, Opening } from '../data/types';
import type { AnalysisOpeningSnapshot } from '../logic/analysisOpening';
import { openingAtPly, openingDescription } from '../logic/opening';
import { formatRoute } from '../logic/router';
import { escapeHtml, icons } from './icons';

const WIKIBOOKS_URL_PREFIX = 'https://en.wikibooks.org/wiki/';
const CC_BY_SA_PREFIX = 'https://creativecommons.org/licenses/by-sa/';
const DEFAULT_LICENSE_URL = 'https://creativecommons.org/licenses/by-sa/4.0/';

/** Allowlist check so untrusted external URLs can never become clickable links. */
function safeWikibooksUrl(raw: string): string | null {
  return raw.startsWith(WIKIBOOKS_URL_PREFIX) && !/[\s<>"'`]/.test(raw) ? raw : null;
}

function safeLicenseUrl(raw: string): string {
  return raw.startsWith(CC_BY_SA_PREFIX) && !/[\s<>"'`]/.test(raw) ? raw : DEFAULT_LICENSE_URL;
}

export interface OpeningHeaderState {
  history: readonly (Opening | null)[] | undefined;
  ply: number;
  explorerOpen: boolean;
  /** Set when this game began from a position inside another game. */
  origin?: GameOrigin | null;
}

export interface AnalysisOpeningPanelState {
  snapshot: AnalysisOpeningSnapshot;
  collapsed: boolean;
}

/** Shared ECO badge label for both Review and Analysis opening cards. */
export function openingEcoText(opening: Opening | null): string {
  return opening?.eco ? opening.eco : tr('boardView.opening.book');
}

/** Shared book-status line for a matched opening. */
export function openingBookStatus(
  opening: Opening | null,
  exact: boolean,
  ply: number | null,
  standardStart = true,
): string {
  if (!opening) return tr('boardView.openingHeader.noNamedBookPositionHasBeen');
  if (exact) return tr('boardView.openingHeader.inOpeningBook');
  if (standardStart && ply != null && ply > 0) {
    return tr('boardView.openingHeader.bookEndedAfterPly', { value: ply });
  }
  return tr('boardView.analysis.leftOpeningBook');
}

interface AnalysisOpeningCopy {
  eco: string;
  hasEco: boolean;
  title: string;
  description: string;
  meta: string;
  opening: Opening | null;
  wikibooks: (WikibooksExcerpt & { safePageUrl: string; safeLicenseUrl: string }) | null;
}

function analysisOpeningCopy(snapshot: AnalysisOpeningSnapshot): AnalysisOpeningCopy {
  const { opening, exact, ply, standardStart, currentPly, pending, wikibooks } = snapshot;
  if (opening) {
    const safePageUrl = wikibooks?.text.trim() ? safeWikibooksUrl(wikibooks.page_url) : null;
    const verifiedWiki = wikibooks && safePageUrl
      ? { ...wikibooks, safePageUrl, safeLicenseUrl: safeLicenseUrl(wikibooks.license_url) }
      : null;
    return {
      eco: openingEcoText(opening),
      hasEco: Boolean(opening.eco),
      title: opening.name,
      description: verifiedWiki ? verifiedWiki.text : openingDescription(opening),
      meta: openingBookStatus(opening, exact, ply, standardStart),
      opening,
      wikibooks: verifiedWiki,
    };
  }
  if (standardStart && currentPly === 0) {
    return {
      eco: tr('boardView.opening.book'),
      hasEco: false,
      title: tr('boardView.analysis.startingPosition'),
      description: tr('boardView.analysis.playAMoveToIdentifyTheOpening'),
      meta: '',
      opening: null,
      wikibooks: null,
    };
  }
  if (pending) {
    return {
      eco: tr('boardView.opening.book'),
      hasEco: false,
      title: tr('boardView.openingHeader.openingNotIdentifiedYet'),
      description: '',
      meta: '',
      opening: null,
      wikibooks: null,
    };
  }
  return {
    eco: tr('boardView.opening.book'),
    hasEco: false,
    title: tr('boardView.analysis.noNamedOpening'),
    description: standardStart
      ? tr('boardView.analysis.lineOutsideLocalOpeningBook')
      : tr('boardView.analysis.positionOutsideLocalOpeningBook'),
    meta: '',
    opening: null,
    wikibooks: null,
  };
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
  const meta = openingBookStatus(opening, current.exact, current.ply, true);
  return `<section class="opening-card" aria-label="${tr('boardView.openingHeader.openingAtTheCurrentPosition')}" data-exact="${current.exact}">
    <div class="opening-card-main">
      <div class="opening-card-title"><span class="opening-eco">${escapeHtml(openingEcoText(opening))}</span><h2>${opening ? `<a href="${formatRoute({ name: 'opening', opening: opening.name })}" title="${tr('boardView.openingHeader.yourRecordAndRecurringDecisionsIn')}">${escapeHtml(title)}</a>` : escapeHtml(title)}</h2></div>
      ${description}
      <div class="opening-card-meta"><span>${escapeHtml(meta)}</span><button class="opening-explorer-toggle" data-action="toggleOpeningExplorer" aria-expanded="${state.explorerOpen}" aria-controls="openingExplorer">${icons.library(15)}<span>${tr('boardView.openingHeader.explorer')}</span>${state.explorerOpen ? icons.chevronUp(13) : icons.chevronDown(13)}</button></div>
    </div>
  </section>`;
}

/** Pure markup for the Analysis board's collapsible opening panel. No `aria-live` to stay quiet while stepping. */
export function renderAnalysisOpeningPanel(state: AnalysisOpeningPanelState): string {
  const copy = analysisOpeningCopy(state.snapshot);
  const expanded = !state.collapsed;
  const descLang = copy.wikibooks ? ' lang="en"' : '';
  const desc = copy.description ? `<p class="opening-description"${descLang}>${escapeHtml(copy.description)}</p>` : '';
  const sourceRow = copy.wikibooks
    ? `<p class="an-opening-source"><span>${escapeHtml(tr('boardView.analysis.sourceWikibooksPrefix'))}</span> <a class="link" href="${escapeHtml(copy.wikibooks.safePageUrl)}" target="_blank" rel="noopener noreferrer">${escapeHtml(tr('boardView.analysis.wikibooksBookName'))}</a><span aria-hidden="true"> · </span><a class="link" href="${escapeHtml(copy.wikibooks.safeLicenseUrl)}" target="_blank" rel="noopener noreferrer">${escapeHtml(copy.wikibooks.license)}</a></p>`
    : '';
  const link = copy.opening
    ? `<a class="link an-opening-link" href="${formatRoute({ name: 'opening', opening: copy.opening.name })}" title="${escapeHtml(tr('boardView.openingHeader.yourRecordAndRecurringDecisionsIn'))}">${escapeHtml(tr('boardView.analysis.yourGamesInThisOpening'))}</a>`
    : '';
  const metaRow = copy.meta || link
    ? `<div class="opening-card-meta an-opening-meta"><span>${escapeHtml(copy.meta)}</span>${link}</div>`
    : '';
  return `<section class="an-card opening-card an-opening" aria-label="${escapeHtml(tr('boardView.analysis.openingPanel'))}" data-exact="${state.snapshot.exact}" data-collapsed="${state.collapsed}" data-named="${Boolean(copy.opening)}">
    <h2 class="an-opening-heading">
      <button type="button" class="an-opening-toggle" data-action="toggleAnalysisOpening" aria-expanded="${expanded}" aria-controls="anOpeningBody">
        <span class="opening-eco${copy.hasEco ? '' : ' is-placeholder'}">${escapeHtml(copy.eco)}</span>
        <span class="an-opening-name">${escapeHtml(copy.title)}</span>
        <span class="an-opening-chevron" aria-hidden="true">${expanded ? icons.chevronUp(16) : icons.chevronDown(16)}</span>
      </button>
    </h2>
    <div class="an-opening-body" id="anOpeningBody"${state.collapsed ? ' hidden' : ''}>${desc}${sourceRow}${metaRow}</div>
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

/**
 * Collapsible opening panel for the Analysis board. Updates text and attributes in place so
 * keyboard focus on the disclosure button survives rapid stepping and toggles.
 */
export class AnalysisOpeningPanel {
  private readonly section: HTMLElement;
  private readonly toggleBtn: HTMLButtonElement;
  private readonly ecoEl: HTMLElement;
  private readonly nameEl: HTMLElement;
  private readonly chevronEl: HTMLElement;
  private readonly bodyEl: HTMLElement;
  private readonly descEl: HTMLElement;
  private readonly sourceEl: HTMLElement;
  private readonly sourcePrefixEl: HTMLElement;
  private readonly sourcePageLinkEl: HTMLAnchorElement;
  private readonly sourceLicenseLinkEl: HTMLAnchorElement;
  private readonly metaEl: HTMLElement;
  private readonly metaTextEl: HTMLElement;
  private readonly linkEl: HTMLAnchorElement;
  private lastCollapsed: boolean | null = null;

  constructor(
    host: HTMLElement,
    onToggle: () => void,
  ) {
    host.innerHTML = `<section class="an-card opening-card an-opening" data-exact="false" data-collapsed="false" data-named="false">
      <h2 class="an-opening-heading">
        <button type="button" class="an-opening-toggle" data-action="toggleAnalysisOpening" aria-expanded="true" aria-controls="anOpeningBody">
          <span class="opening-eco is-placeholder"></span>
          <span class="an-opening-name"></span>
          <span class="an-opening-chevron" aria-hidden="true">${icons.chevronUp(16)}</span>
        </button>
      </h2>
      <div class="an-opening-body" id="anOpeningBody">
        <p class="opening-description"></p>
        <p class="an-opening-source" hidden>
          <span class="an-opening-source-prefix"></span>
          <a class="link an-opening-source-page" target="_blank" rel="noopener noreferrer"></a>
          <span aria-hidden="true"> · </span>
          <a class="link an-opening-source-license" target="_blank" rel="noopener noreferrer"></a>
        </p>
        <div class="opening-card-meta an-opening-meta" hidden>
          <span></span>
          <a class="link an-opening-link" hidden></a>
        </div>
      </div>
    </section>`;
    this.section = host.querySelector('.an-opening') as HTMLElement;
    this.toggleBtn = host.querySelector('.an-opening-toggle') as HTMLButtonElement;
    this.ecoEl = host.querySelector('.opening-eco') as HTMLElement;
    this.nameEl = host.querySelector('.an-opening-name') as HTMLElement;
    this.chevronEl = host.querySelector('.an-opening-chevron') as HTMLElement;
    this.bodyEl = host.querySelector('#anOpeningBody') as HTMLElement;
    this.descEl = host.querySelector('.opening-description') as HTMLElement;
    this.sourceEl = host.querySelector('.an-opening-source') as HTMLElement;
    this.sourcePrefixEl = host.querySelector('.an-opening-source-prefix') as HTMLElement;
    this.sourcePageLinkEl = host.querySelector('.an-opening-source-page') as HTMLAnchorElement;
    this.sourceLicenseLinkEl = host.querySelector('.an-opening-source-license') as HTMLAnchorElement;
    this.metaEl = host.querySelector('.an-opening-meta') as HTMLElement;
    this.metaTextEl = this.metaEl.querySelector('span') as HTMLElement;
    this.linkEl = this.metaEl.querySelector('a') as HTMLAnchorElement;
    this.toggleBtn.addEventListener('click', () => onToggle());
  }

  update(state: AnalysisOpeningPanelState): void {
    const copy = analysisOpeningCopy(state.snapshot);
    const expanded = !state.collapsed;
    this.section.setAttribute('aria-label', tr('boardView.analysis.openingPanel'));
    this.section.dataset['exact'] = String(state.snapshot.exact);
    this.section.dataset['collapsed'] = String(state.collapsed);
    this.section.dataset['named'] = String(Boolean(copy.opening));

    this.toggleBtn.setAttribute('aria-expanded', String(expanded));
    this.ecoEl.textContent = copy.eco;
    this.ecoEl.classList.toggle('is-placeholder', !copy.hasEco);
    this.nameEl.textContent = copy.title;
    if (this.lastCollapsed !== state.collapsed) {
      this.lastCollapsed = state.collapsed;
      this.chevronEl.innerHTML = expanded ? icons.chevronUp(16) : icons.chevronDown(16);
    }

    this.bodyEl.hidden = state.collapsed;
    this.descEl.textContent = copy.description;
    this.descEl.hidden = !copy.description;
    if (copy.wikibooks) this.descEl.setAttribute('lang', 'en');
    else this.descEl.removeAttribute('lang');

    if (copy.wikibooks) {
      this.sourceEl.hidden = false;
      this.sourcePrefixEl.textContent = tr('boardView.analysis.sourceWikibooksPrefix');
      this.sourcePageLinkEl.href = copy.wikibooks.safePageUrl;
      this.sourcePageLinkEl.textContent = tr('boardView.analysis.wikibooksBookName');
      this.sourceLicenseLinkEl.href = copy.wikibooks.safeLicenseUrl;
      this.sourceLicenseLinkEl.textContent = copy.wikibooks.license;
    } else {
      this.sourceEl.hidden = true;
      this.sourcePageLinkEl.removeAttribute('href');
      this.sourceLicenseLinkEl.removeAttribute('href');
    }

    this.metaTextEl.textContent = copy.meta;
    if (copy.opening) {
      this.linkEl.hidden = false;
      this.linkEl.href = formatRoute({ name: 'opening', opening: copy.opening.name });
      this.linkEl.title = tr('boardView.openingHeader.yourRecordAndRecurringDecisionsIn');
      this.linkEl.textContent = tr('boardView.analysis.yourGamesInThisOpening');
    } else {
      this.linkEl.hidden = true;
      this.linkEl.removeAttribute('href');
    }
    this.metaEl.hidden = !copy.meta && !copy.opening;
  }
}
