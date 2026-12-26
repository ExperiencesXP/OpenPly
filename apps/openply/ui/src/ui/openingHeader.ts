import { t as tr } from '../i18n';
import type { GameOrigin, Opening } from '../data/types';
import type { AnalysisOpeningSnapshot } from '../logic/analysisOpening';
import type { TranslationAction, TranslationTarget, TranslationView } from '../logic/openingTranslator';
import { openingAtPly, openingDescription } from '../logic/opening';
import { speechLanguageNamed } from '../logic/speechLanguage';
import { formatRoute } from '../logic/router';
import { escapeHtml, icons } from './icons';

/** Links from fetched text are checked again here, though Rust already did. */
function safeLink(raw: string, prefix: string): string | null {
  return raw.startsWith(prefix) && !/[\s<>"'`]/.test(raw) ? raw : null;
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
  /** Wikibooks may answer on this board: leave room for its longer text from the start. */
  online: boolean;
  /** Translations may be asked for on this board: leave room for their buttons and longer text. */
  translatable: boolean;
  translation: TranslationView | null;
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
  standardStart: boolean,
): string {
  if (!opening) return tr('boardView.openingHeader.noNamedBookPositionHasBeen');
  if (exact) return tr('boardView.openingHeader.inOpeningBook');
  if (standardStart && ply != null && ply > 0) {
    return tr('boardView.openingHeader.bookEndedAfterPly', { value: ply });
  }
  return tr('boardView.analysis.leftOpeningBook');
}

interface AnalysisOpeningTitle {
  /** ECO code, or null while no opening is named. */
  eco: string | null;
  name: string;
}

function analysisOpeningTitle({ opening, standardStart, currentPly, pending }: AnalysisOpeningSnapshot): AnalysisOpeningTitle {
  if (opening) return { eco: openingEcoText(opening), name: opening.name };
  if (standardStart && currentPly === 0) return { eco: null, name: tr('boardView.analysis.startingPosition') };
  if (pending) return { eco: null, name: tr('boardView.openingHeader.openingNotIdentifiedYet') };
  return { eco: null, name: tr('boardView.analysis.noNamedOpening') };
}

function translationRow({ target, busy, translation, original }: TranslationView): string {
  const button = (action: TranslationAction, text: string, title = '') =>
    `<button type="button" class="chip-btn" data-translation="${action}"${title ? ` title="${escapeHtml(title)}"` : ''}>${escapeHtml(text)}</button>`;
  const { model } = target;
  // Isolated, so that a right-to-left name does not reorder the words around it.
  const language = `\u2068${target.language}\u2069`;
  const sends = tr('openingTranslation.sends', { model, language });
  const content = busy
    ? `${button('cancel', tr('openingTranslation.cancel'))}<span role="status">${escapeHtml(tr('openingTranslation.busy', { model }))}</span>`
    : translation
      ? `${button('toggle', tr(original ? 'openingTranslation.showTranslation' : 'openingTranslation.showOriginal'))}${button('translate', tr('openingTranslation.again'), sends)}`
      : button('translate', tr('openingTranslation.translate', { language }), sends);
  return `<div class="an-opening-translation">${content}</div>`;
}

/** A typed language whose name is known can be read aloud; `lang=""` is "unknown". */
function translatedAttributes({ typed, language }: TranslationTarget): string {
  return typed ? ` lang="${speechLanguageNamed(language) ?? ''}" dir="auto"` : ' dir="auto"';
}

/** The panel's content below its title. */
export function analysisOpeningBody(snapshot: AnalysisOpeningSnapshot, translation: TranslationView | null = null): string {
  const { opening, exact, ply, standardStart, currentPly, pending, wikibooks } = snapshot;
  if (!opening) {
    const hint = standardStart && currentPly === 0
      ? tr('boardView.analysis.playAMoveToIdentifyTheOpening')
      : pending
        ? ''
        : tr(standardStart ? 'boardView.analysis.lineOutsideLocalOpeningBook' : 'boardView.analysis.positionOutsideLocalOpeningBook');
    return `<div class="an-opening-text"><p class="opening-description">${escapeHtml(hint)}</p></div>`;
  }
  const page = wikibooks?.text ? safeLink(wikibooks.page_url, 'https://en.wikibooks.org/wiki/') : null;
  const licence = wikibooks ? safeLink(wikibooks.license_url, 'https://creativecommons.org/licenses/') : null;
  const translated = translation?.original ? null : translation?.translation;
  const credit = translated
    ? tr('openingTranslation.credit', { model: translated.model })
    : tr('boardView.analysis.wikibooksExcerptFrom');
  const excerpt = wikibooks && page && licence;
  const error = excerpt && translation?.error
    ? `<p class="an-opening-error" role="alert">${escapeHtml(translation.error)}</p>`
    : '';
  const text = excerpt
    ? `${error}<p class="opening-description"${translated ? translatedAttributes(translation!.target) : ' lang="en"'}>${escapeHtml(translated?.text ?? wikibooks.text)}</p>`
    : `<p class="opening-description">${escapeHtml(openingDescription(opening))}</p>`;
  // Outside the part that scrolls, so the source and licence stay in view.
  const source = excerpt
    ? `<p class="an-opening-source">${escapeHtml(credit)} <a class="link" lang="en" data-opening-link href="${escapeHtml(page)}" target="_blank" rel="noopener noreferrer">${escapeHtml(tr('boardView.analysis.wikibooksBookName'))}</a> · <a class="link" data-opening-link href="${escapeHtml(licence)}" target="_blank" rel="noopener noreferrer">${escapeHtml(wikibooks.license)}</a></p>`
    : '';
  return `<div class="an-opening-text">${text}</div>
    ${source}
    ${excerpt && translation ? translationRow(translation) : ''}
    <div class="opening-card-meta"><span>${escapeHtml(openingBookStatus(opening, exact, ply, standardStart))}</span><a class="link" href="${formatRoute({ name: 'opening', opening: opening.name })}" title="${escapeHtml(tr('boardView.openingHeader.yourRecordAndRecurringDecisionsIn'))}">${escapeHtml(tr('boardView.analysis.yourGamesInThisOpening'))}</a></div>`;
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

/** The Analysis panel's fixed frame; {@link AnalysisOpeningPanel} fills it in. */
export function analysisOpeningFrame(): string {
  return `<section class="an-card opening-card an-opening">
    <h2 class="an-opening-heading"><button type="button" class="an-opening-toggle" aria-controls="anOpeningBody"><span class="opening-eco"></span><span class="an-opening-name"></span><span class="an-opening-chevron" aria-hidden="true">${icons.chevronDown(16)}</span></button></h2>
    <div class="an-opening-body" id="anOpeningBody"></div>
  </section>`;
}

/**
 * Collapsible opening panel for the Analysis board. The title button is updated in place, so it
 * keeps the keyboard focus while the board moves. Nothing here is a live region: the panel changes
 * on nearly every move.
 */
export class AnalysisOpeningPanel {
  private readonly el: <T extends HTMLElement>(selector: string) => T;
  private lastBody = '';

  constructor(
    host: HTMLElement,
    onToggle: () => void,
    onTranslation: (action: TranslationAction) => void,
    openLink?: (url: string) => void,
  ) {
    host.innerHTML = analysisOpeningFrame();
    this.el = (selector) => host.querySelector(selector)!;
    this.el('.an-opening-toggle').addEventListener('click', onToggle);
    this.el('.an-opening-body').addEventListener('click', (event) => {
      const target = event.target as Element;
      const button = target.closest<HTMLElement>('[data-translation]');
      if (button) onTranslation(button.dataset['translation'] as TranslationAction);
      const link = target.closest<HTMLAnchorElement>('a[data-opening-link]');
      if (!link || !openLink) return;
      event.preventDefault();
      openLink(link.href);
    });
  }

  update({ snapshot, collapsed, online, translatable, translation }: AnalysisOpeningPanelState): void {
    const title = analysisOpeningTitle(snapshot);
    this.el('.an-opening').setAttribute('aria-label', tr('boardView.analysis.openingPanel'));
    this.el('.an-opening').dataset['named'] = String(title.eco !== null);
    this.el('.an-opening').dataset['online'] = String(online);
    this.el('.an-opening').dataset['translatable'] = String(translatable);
    this.el('.an-opening-toggle').setAttribute('aria-expanded', String(!collapsed));
    this.el('.opening-eco').hidden = title.eco === null;
    this.el('.opening-eco').textContent = title.eco;
    this.el('.an-opening-name').textContent = title.name;
    const body = this.el('.an-opening-body');
    body.hidden = collapsed;
    const html = analysisOpeningBody(snapshot, translation);
    if (html === this.lastBody) return;
    this.lastBody = html;
    // The pressed button is replaced by the next one: keep the keyboard there.
    const focused = document.activeElement?.closest('[data-translation]');
    const refocus = focused != null && body.contains(focused);
    body.innerHTML = html;
    if (refocus) (body.querySelector<HTMLElement>('[data-translation]') ?? this.el('.an-opening-toggle')).focus({ preventScroll: true });
  }
}
