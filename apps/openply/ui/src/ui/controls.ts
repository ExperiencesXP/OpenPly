import { navTargets, nextTarget } from '../logic/nav';
import { pliesOfClass } from '../logic/insights';
import { isSpoilerHidden, totalPlies, userColor } from '../state/selectors';
import type { AppState } from '../state/store';
import { classLabel } from './format';
import { escapeHtml, icons } from './icons';

const ib = (action: string, icon: string, label: string, disabled = false, extra = '', pressed?: boolean) =>
  `<button class="ctl-btn" data-action="${action}" aria-label="${escapeHtml(label)}" title="${escapeHtml(label)}" ${disabled ? 'disabled' : ''} ${pressed != null ? `aria-pressed="${pressed}"` : ''} ${extra}>${icon}</button>`;

export function renderControls(s: AppState): string {
  if (!s.bundle) return '';
  if (s.screen === 'summary') {
    return `<button class="btn-primary wide" data-action="startReview">${icons.play(16)}<span>Start review</span></button>`;
  }
  if (s.variation?.kind === 'preview') {
    const line = s.variation;
    return `<div class="ctl-row">
      ${ib('prev', icons.prev(20), 'Previous line move', line.idx === 0)}
      ${ib('next', icons.next(20), 'Next line move', line.idx === line.ucis.length)}
      <span>${line.idx}/${line.ucis.length}</span>
      ${ib('closePreviewLine', icons.back(20), 'Back to game position')}
    </div>`;
  }
  if (s.guess) return `<div class="ctl-row">${ib('endGuess', icons.back(20), 'Back to game position')}</div>`;
  const total = totalPlies(s);
  const atStart = s.ply <= 0;
  const atEnd = s.ply >= total;
  if (isSpoilerHidden(s)) {
    return `<div class="ctl-row">
      ${ib('first', icons.first(20), 'First move (Home)', atStart)}
      ${ib('prev', icons.prev(20), 'Previous move (\u2190)', atStart)}
      ${ib('next', icons.next(20), 'Next move (\u2192)', atEnd)}
      ${ib('flip', icons.flip(20), 'Flip board (F)')}
      <button class="btn-primary" data-action="revealSpoilerFree">${icons.eye(16)}<span>Reveal game</span></button>
      ${ib('exitSpoilerFree', icons.close(20), 'Exit spoiler-free')}
    </div>`;
  }
  const targets = navTargets(s.bundle.analysis, s.filter, s.settings.highlight_key_moves_for, userColor(s));
  const upcoming = nextTarget(targets, s.ply);
  const stack = s.layout.mode === 'stack';

  let chip = '';
  if (s.filter) {
    const all = pliesOfClass(s.bundle.analysis, s.filter.cls, s.filter.color ?? undefined);
    const idx = all.filter((p) => p <= s.ply).length;
    const who = s.filter.color ? (s.filter.color === 'w' ? s.bundle.game.white.name : s.bundle.game.black.name) : 'both sides';
    chip = `<div class="filter-chip"><span>${escapeHtml(classLabel(s.settings, s.filter.cls))} \u00b7 ${escapeHtml(who)} \u00b7 ${idx}/${all.length}</span><button class="icon-btn" data-action="clearFilter" aria-label="Stop stepping through this class">${icons.close(14)}</button></div>`;
  }

  const label = s.filter ? `Next ${classLabel(s.settings, s.filter.cls).toLowerCase()}` : stack ? 'Next' : 'Next key move';
  const primary =
    upcoming != null
      ? `<button class="btn-primary${stack ? '' : ' wide'}" data-action="nextKey" title="Next key move (\u2193)">${escapeHtml(label)}${icons.keyNext(16)}</button>`
      : `<button class="btn-primary${stack ? '' : ' wide'}" data-action="finish" title="Back to the summary">${icons.check(16)}<span>${stack ? 'Done' : 'Finish review'}</span></button>`;

  const row = `<div class="ctl-row">
    ${ib('first', icons.first(20), 'First move (Home)', atStart)}
    ${ib('prev', icons.prev(20), 'Previous move (\u2190)', atStart)}
    ${ib('next', icons.next(20), 'Next move (\u2192)', atEnd)}
    ${ib('last', icons.last(20), 'Last move (End)', atEnd)}
    <span class="ctl-sep"></span>
    ${ib('autoplay', s.autoplay ? icons.pause(20) : icons.play(20), s.autoplay ? 'Pause autoplay' : 'Play automatically', false, '', s.autoplay)}
    ${ib('flip', icons.flip(20), 'Flip board (F)')}
    ${stack ? primary : ''}
  </div>`;
  return `${chip}${row}${stack ? '' : primary}`;
}
