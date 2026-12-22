import { t as tr } from '../i18n';
import { materialBalance } from '../data/chessutil';
import type { Color, Player } from '../data/types';
import { formatClock } from '../logic/clock';
import { evalBarModel } from '../logic/evalmath';
import {
  clocksForDisplay,
  displayedScore,
  fenAtPly,
  orientation,
  turnOf,
} from '../state/selectors';
import type { AppState } from '../state/store';
import { escapeHtml } from './icons';

const AVATAR_HUES = [28, 96, 168, 204, 262, 330];

function hue(name: string): number {
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return AVATAR_HUES[h % AVATAR_HUES.length] as number;
}

function playerBar(s: AppState, color: Color, player: Player): string {
  const clocks = clocksForDisplay(s);
  const clock = color === 'w' ? clocks.w : clocks.b;
  const showClock = s.bundle ? s.bundle.game.time_control.initial_ms > 0 : false;
  const fen = s.explore ? s.explore.fen : fenAtPly(s, s.ply);
  const bal = materialBalance(fen);
  const lead = color === 'w' ? bal : -bal;
  const active = !s.explore && s.ply < (s.bundle?.analysis.plies.length ?? 0) && turnOf(fen) === color;
  const low = clock != null && clock <= 60_000;
  const initial = (player.name[0] ?? '?').toUpperCase();
  const title = player.title ? `<span class="pl-title">${escapeHtml(player.title)}</span>` : '';
  const isMe = s.bundle?.game.user_color === color;
  const sideLabel = color === 'w' ? tr('summary.white') : tr('summary.black');
  const selfBtn = `<button class="pl-self${isMe ? ' is-me' : ''}" data-action="markSelf" data-color="${color}" aria-pressed="${isMe}" title="${isMe ? tr('boardView.panels.youPlayedClickToClear', { value: sideLabel }) : tr('boardView.panels.markAsYou', { value: sideLabel })}">${isMe ? tr('settings.you') : tr('boardView.panels.me')}</button>`;
  return `
    <span class="pl-avatar" style="--h:${hue(player.name)}" aria-hidden="true">${escapeHtml(initial)}</span>
    <span class="pl-id">
      <span class="pl-colour ${color === 'w' ? 'is-white' : 'is-black'}" title="${sideLabel}"></span>
      ${title}<span class="pl-name">${escapeHtml(player.name)}</span>
      ${player.rating ? `<span class="pl-rating">(${player.rating})</span>` : ''}
      ${selfBtn}
      ${lead > 0 ? `<span class="pl-material" title="${tr('boardView.panels.materialAdvantage')}">+${lead}</span>` : ''}
    </span>
    ${showClock ? `<span class="pl-clock${active ? ' is-active' : ''}${low ? ' is-low' : ''}" aria-label="${tr('boardView.panels.clock', { value: formatClock(clock) })}">${formatClock(clock)}</span>` : ''}`;
}

/** Player bars above and below the board (top = opponent of the side at the bottom). */
export class PlayerBars {
  private lastTop = '';
  private lastBottom = '';

  constructor(
    private readonly top: HTMLElement,
    private readonly bottom: HTMLElement,
  ) {}

  update(s: AppState): void {
    if (!s.bundle) return;
    const g = s.bundle.game;
    const bottomColor = orientation(s);
    const topColor: Color = bottomColor === 'w' ? 'b' : 'w';
    const who = (c: Color) => (c === 'w' ? g.white : g.black);
    const t = playerBar(s, topColor, who(topColor));
    const b = playerBar(s, bottomColor, who(bottomColor));
    if (t !== this.lastTop) {
      this.lastTop = t;
      this.top.innerHTML = t;
    }
    if (b !== this.lastBottom) {
      this.lastBottom = b;
      this.bottom.innerHTML = b;
    }
  }
}

/** Vertical eval bar flush to the board. role=meter with a clamped valuenow and valuetext. */
export class EvalBar {
  private fill: HTMLElement;
  private label: HTMLElement;
  private last = '';

  constructor(private readonly el: HTMLElement) {
    el.setAttribute('role', 'meter');
    el.setAttribute('aria-label', tr('summary.evaluation'));
    el.setAttribute('aria-valuemin', '0');
    el.setAttribute('aria-valuemax', '100');
    el.innerHTML = `<div class="eb-fill"></div><div class="eb-label"></div>`;
    this.fill = el.querySelector('.eb-fill') as HTMLElement;
    this.label = el.querySelector('.eb-label') as HTMLElement;
  }

  update(s: AppState): void {
    this.el.setAttribute('aria-label', tr('summary.evaluation'));
    const score = displayedScore(s);
    const orient = orientation(s);
    el_hide(this.el, score == null);
    // A meter needs a value. Without one the bar says nothing, so assistive technology skips it.
    if (score) this.el.removeAttribute('aria-hidden');
    else this.el.setAttribute('aria-hidden', 'true');
    if (!score) {
      this.last = '';
      this.label.textContent = '';
      this.fill.style.removeProperty('--share');
      this.el.removeAttribute('aria-valuenow');
      this.el.removeAttribute('aria-valuetext');
      return;
    }
    const m = evalBarModel(score);
    const key = `${m.valueNow}|${m.whiteShare.toFixed(1)}|${m.label}|${m.leader}|${orient}`;
    if (key === this.last) return;
    this.last = key;
    this.el.setAttribute('aria-valuenow', String(m.valueNow));
    this.el.setAttribute('aria-valuetext', m.valueText);
    this.el.dataset['orient'] = orient;
    this.el.dataset['leader'] = m.leader;
    this.fill.style.setProperty('--share', `${m.whiteShare}%`);
    this.label.textContent = m.label;
  }
}

function el_hide(el: HTMLElement, hide: boolean): void {
  el.classList.toggle('is-muted', hide);
}
