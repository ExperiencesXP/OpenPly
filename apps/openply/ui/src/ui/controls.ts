import { t as tr } from '../i18n';
import { hasExploreLine } from '../logic/exploreLine';
import { nextTarget } from '../logic/nav';
import { isSpoilerHidden, totalPlies, reviewTargets } from '../state/selectors';
import type { AppState } from '../state/store';
import { classLabel } from './format';
import { escapeHtml, icons } from './icons';

const ib = (action: string, icon: string, label: string, disabled = false, extra = '', pressed?: boolean) =>
  `<button class="ctl-btn" data-action="${action}" aria-label="${escapeHtml(label)}" title="${escapeHtml(label)}" ${disabled ? 'disabled' : ''} ${pressed != null ? `aria-pressed="${pressed}"` : ''} ${extra}>${icon}</button>`;

export function renderControls(s: AppState): string {
  if (!s.bundle) return '';
  if (s.screen === 'summary') {
    return `<button class="btn-primary wide" data-action="startReview">${icons.play(16)}<span>${tr('summary.startReview')}</span></button>`;
  }
  if (s.variation?.kind === 'preview') {
    const line = s.variation;
    return `<div class="ctl-row">
      ${ib('prev', icons.prev(20), tr('reviewControls.previousLineMove'), line.idx === 0)}
      ${ib('next', icons.next(20), tr('reviewControls.nextLineMove'), line.idx === line.ucis.length)}
      <span>${line.idx}/${line.ucis.length}</span>
      ${ib('closePreviewLine', icons.back(20), tr('reviewControls.backToGame'))}
    </div>`;
  }
  if (s.guess) return `<div class="ctl-row">${ib('endGuess', icons.back(20), tr('reviewControls.backToGame'))}</div>`;
  const total = totalPlies(s);
  // In a variation the buttons step through it, and stop at its ends.
  const line = s.explore && hasExploreLine(s.explore) ? s.explore : null;
  const atStart = line ? line.history.length <= 1 : s.ply <= 0;
  const atEnd = line ? !line.future?.length : s.ply >= total;
  if (isSpoilerHidden(s)) {
    const nextExitsLine = Boolean(line && atEnd);
    return `<div class="ctl-row">
      ${ib('first', icons.first(20), tr('reviewControls.first'), atStart)}
      ${ib('prev', icons.prev(20), tr('reviewControls.previous'), atStart)}
      ${ib('next', icons.next(20), nextExitsLine ? tr('reviewControls.backToGame') : tr('reviewControls.nextMove'), nextExitsLine ? false : atEnd)}
      ${ib('flip', icons.flip(20), tr('reviewControls.flip'))}
      <button class="btn-primary" data-action="revealSpoilerFree">${icons.eye(16)}<span>${tr('reviewControls.reveal')}</span></button>
      ${ib('exitSpoilerFree', icons.close(20), tr('reviewControls.exitSpoilerFree'))}
    </div>`;
  }
  const targets = reviewTargets(s);
  const upcoming = nextTarget(targets, s.ply);
  const stack = s.layout.mode === 'stack';

  const filterLabel = s.filter ? (s.filter.cls === 'tricky' ? tr('summary.tricky') : classLabel(s.settings, s.filter.cls)) : '';
  let chip = '';
  if (s.filter) {
    const idx = targets.filter((p) => p <= s.ply).length;
    const who = s.filter.color ? (s.filter.color === 'w' ? s.bundle.game.white.name : s.bundle.game.black.name) : tr('reviewControls.bothSides');
    chip = `<div class="filter-chip"><span>${escapeHtml(filterLabel)} \u00b7 ${escapeHtml(who)} \u00b7 ${idx}/${targets.length}</span><button class="icon-btn" data-action="clearFilter" aria-label="${tr('reviewControls.clearFilter')}">${icons.close(14)}</button></div>`;
  }

  const label = s.filter ? tr('reviewControls.nextOf', { name: filterLabel }) : stack ? tr('reviewControls.next') : tr('reviewControls.nextKey');
  const primary =
    upcoming != null
      ? `<button class="btn-primary${stack ? '' : ' wide'}" data-action="nextKey" title="${tr('reviewControls.nextKeyHint')}">${escapeHtml(label)}${icons.keyNext(16)}</button>`
      : `<button class="btn-primary${stack ? '' : ' wide'}" data-action="finish" title="${tr('reviewControls.backToSummary')}">${icons.check(16)}<span>${stack ? tr('reviewControls.done') : tr('reviewControls.finish')}</span></button>`;

  const row = `<div class="ctl-row">
    ${ib('first', icons.first(20), tr('reviewControls.first'), atStart)}
    ${ib('prev', icons.prev(20), tr('reviewControls.previous'), atStart)}
    ${ib('next', icons.next(20), tr('reviewControls.nextMove'), atEnd)}
    ${ib('last', icons.last(20), tr('reviewControls.last'), atEnd)}
    <span class="ctl-sep"></span>
    ${ib('autoplay', s.autoplay ? icons.pause(20) : icons.play(20), s.autoplay ? tr('reviewControls.pause') : tr('reviewControls.play'), false, '', s.autoplay)}
    ${ib('flip', icons.flip(20), tr('reviewControls.flip'))}
    ${stack ? primary : ''}
  </div>`;
  return `${chip}${row}${stack ? '' : primary}`;
}
