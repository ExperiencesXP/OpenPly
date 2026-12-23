import { formatPercent, t as tr, tn } from '../i18n';
import type { Color } from '../data/types';
import type { GuideMoment, GuideNotice, GuideView } from '../logic/guide';
import { practicePlan } from '../logic/practicePlan';
import { guideView } from '../state/selectors';
import type { AppState } from '../state/store';
import { classLabel } from './format';
import { classBadge, escapeHtml, icons } from './icons';
import { scrollBehavior } from './motion';

const sideName = (c: Color) => (c === 'w' ? tr('summary.white') : tr('summary.black'));

/** Why the list may still change or is not whole; empty for a finished analysis. */
export function guideNoticeText(notice: GuideNotice): string {
  switch (notice?.kind) {
    case 'coverage': return tr('guide.coverage', { covered: notice.covered, total: notice.total });
    case 'running': return tr('guide.running');
    case 'partial': return tr('guide.partial');
    default: return '';
  }
}

function sideButtons(v: GuideView): string {
  const own = v.owner;
  const other: Color = own === 'w' ? 'b' : 'w';
  const options: [Color | null, string][] = own
    ? [[own, tr('settings.you')], [other, tr('settings.opponent')], [null, tr('settings.both')]]
    : [['w', tr('summary.white')], ['b', tr('summary.black')], [null, tr('settings.both')]];
  return `<div class="seg seg-sm gd-side" role="group" aria-label="${escapeHtml(tr('guide.whose'))}">${options
    .map(([side, text]) => `<button data-action="guideSide" data-side="${side ?? ''}" data-gk="side:${side ?? ''}" aria-pressed="${v.side === side}">${escapeHtml(text)}</button>`)
    .join('')}</div>`;
}

function chip(s: AppState, m: GuideMoment, current: boolean): string {
  const label = [
    m.label,
    classLabel(s.settings, m.cls),
    m.reason === 'tricky' ? tr('guide.tricky') : m.reason === 'book_end' ? tr('guide.bookEnd') : '',
    m.regraded ? tr('guide.regraded') : '',
    m.seen && !current ? tr('guide.seen') : '',
  ].filter(Boolean).join(', ');
  return `<li><button class="gd-chip${m.seen ? ' is-seen' : ''}" data-action="goto" data-ply="${m.ply}" data-gk="ply:${m.ply}"${current ? ' aria-current="step"' : ''} aria-label="${escapeHtml(label)}" title="${escapeHtml(label)}">${classBadge(m.cls, 14)}<span>${escapeHtml(m.label)}</span>${m.regraded ? '<i class="gd-dot" aria-hidden="true"></i>' : ''}${m.seen && !current ? icons.check(11) : ''}</button></li>`;
}

/** The stored figures behind a stop. The coach card below keeps the explanation. */
function facts(m: GuideMoment): string {
  const side = sideName(m.color);
  const before = formatPercent(m.before);
  const after = formatPercent(m.after);
  return [
    m.reason === 'tricky' ? tr('guide.tricky') : m.reason === 'book_end' ? tr('guide.bookEnd') : '',
    before === after ? tr('guide.expectedSame', { side, value: after }) : tr('guide.expected', { side, before, after }),
    m.drop === 'largest' ? tr('guide.biggestDrop') : m.drop === 'tied' ? tr('guide.biggestDropTied') : '',
  ].filter(Boolean).join(' \u00b7 ');
}

function emptyText(v: GuideView): string {
  if (v.empty === 'no_analysis') return tr('guide.noAnalysis');
  if (v.empty === 'no_types') return tr('guide.noTypes');
  return v.notice ? tr('guide.noneSoFar') : tr('guide.none');
}

/** After the last stop: what was skipped, then the errors here that Retry can still train. */
function finish(s: AppState, v: GuideView): string {
  if (!v.moments.length || v.next != null || s.retry) return '';
  const parts = v.firstUnseen != null
    ? [`<button class="chip-btn" data-action="goto" data-ply="${v.firstUnseen}" data-gk="unseen">${icons.eye(13)}<span>${escapeHtml(tn('guide.unseen', v.moments.length - v.seenCount))}</span></button>`]
    : [`<span>${escapeHtml(tn(v.notice ? 'guide.allSeenSoFar' : 'guide.allSeen', v.moments.length))}</span>`];
  const here = new Set(v.moments.map((m) => m.ply));
  const retries = practicePlan(s.bundle!, s.retried).remaining.filter((p) => here.has(p.ply));
  if (v.firstUnseen == null && retries[0]) {
    parts.push(`<button class="chip-btn" data-action="practiceMove" data-ply="${retries[0].ply}" data-gk="practice">${icons.retry(13)}<span>${escapeHtml(tn('guide.practice', retries.length))}</span></button>`);
  }
  return `<div class="gd-finish">${parts.join('')}</div>`;
}

/** What a screen reader hears when the stop changes; the coach card announces its own text. */
export function guideStatus(v: GuideView): string {
  const m = v.moments[v.index];
  if (m) return tr('guide.current', { index: v.index + 1, total: v.moments.length, move: m.label });
  return v.empty ? emptyText(v) : v.dropped ? tr('guide.dropped') : '';
}

export function renderGuide(s: AppState, v: GuideView | null = guideView(s), canAsk = false): string {
  if (!v) return '';
  const current = v.moments[v.index];
  const position = current
    ? tr('guide.position', { index: v.index + 1, total: v.moments.length })
    : v.moments.length ? tn('guide.count', v.moments.length) : '';
  const nav = (action: string, icon: string, text: string, disabled = false) =>
    `<button class="icon-btn" data-action="${action}" data-gk="${action}" aria-label="${escapeHtml(text)}" title="${escapeHtml(text)}"${disabled ? ' disabled' : ''}>${icon}</button>`;
  const line = v.empty ? emptyText(v) : current ? facts(current) : v.dropped ? tr('guide.dropped') : '';
  const notice = v.empty === 'no_types' ? '' : guideNoticeText(v.notice);
  return `<div class="gd-head">
      <h3 class="gd-title">${escapeHtml(tr('summary.keyMoments'))}</h3>
      <span class="gd-pos">${escapeHtml(position)}</span>
      ${sideButtons(v)}
      <span class="gd-nav">${canAsk && current ? nav('guideAskCoach', icons.bulb(16), tr('coachChat.guideAsk')) : ''}${nav('prevKey', icons.chevronLeft(18), tr('guide.previous'), v.prev == null)}${nav('nextKey', icons.chevronRight(18), tr('guide.next'), v.next == null)}${nav('closeGuide', icons.close(15), tr('guide.close'))}</span>
    </div>
    ${v.moments.length ? `<ol class="gd-track">${v.moments.map((m, i) => chip(s, m, i === v.index)).join('')}</ol>` : ''}
    ${line ? `<p class="gd-line">${escapeHtml(line)}</p>` : ''}
    ${v.empty === 'no_types' ? `<button class="chip-btn" data-action="openSettings" data-gk="types">${escapeHtml(tr('guide.chooseTypes'))}</button>` : ''}
    ${notice ? `<p class="gd-note">${escapeHtml(notice)}</p>` : ''}
    ${finish(s, v)}`;
}

/** The guide's host. Rebuilt markup keeps keyboard focus and the track's scroll position. */
export class GuideBar {
  private last = '';
  private current: string | undefined;
  private readonly body: HTMLElement;
  private readonly status: HTMLElement;

  constructor(
    private readonly el: HTMLElement,
    /** Where focus goes when the guide closes under it. */
    private readonly focusAfterClose: () => void,
  ) {
    el.hidden = true;
    el.innerHTML = '<div class="gd-body"></div><p class="sr-only" role="status"></p>';
    this.body = el.querySelector('.gd-body') as HTMLElement;
    this.status = el.querySelector('[role="status"]') as HTMLElement;
    // Browsers leave a focused stop that already shows in part where it is, cut off by the track.
    this.body.addEventListener('focusin', (e) => {
      const chip = (e.target as HTMLElement).closest<HTMLElement>('.gd-chip');
      const track = chip?.closest<HTMLElement>('.gd-track');
      if (!chip || !track) return;
      const room = 4;
      const c = chip.getBoundingClientRect();
      const t = track.getBoundingClientRect();
      if (c.left < t.left + room) track.scrollLeft += c.left - t.left - room;
      else if (c.right > t.right - room) track.scrollLeft += c.right - t.right + room;
    });
  }

  /** `canAsk`: Ask Coach is set up and may answer about this stop. */
  update(s: AppState, canAsk = false): void {
    const view = guideView(s);
    const html = renderGuide(s, view, canAsk);
    if (html === this.last) return;
    const opened = !this.last;
    this.last = html;
    const held = this.body.contains(document.activeElement)
      ? (document.activeElement as HTMLElement).dataset['gk'] ?? ''
      : null;
    const scroll = this.body.querySelector('.gd-track')?.scrollLeft ?? 0;
    this.el.hidden = !html;
    if (html) this.el.setAttribute('aria-label', tr('summary.keyMoments'));
    this.body.innerHTML = html;
    const status = view ? guideStatus(view) : '';
    if (this.status.textContent !== status) this.status.textContent = status;
    if (!html) {
      this.current = undefined;
      if (held !== null) this.focusAfterClose();
      return;
    }
    const track = this.body.querySelector<HTMLElement>('.gd-track');
    const chipNow = track?.querySelector<HTMLElement>('[aria-current]');
    if (track) track.scrollLeft = scroll;
    if (track && chipNow && (opened || chipNow.dataset['ply'] !== this.current)) {
      const left = chipNow.offsetLeft - (track.clientWidth - chipNow.offsetWidth) / 2;
      track.scrollTo({ left: Math.max(0, left), behavior: opened ? 'auto' : scrollBehavior() });
    }
    this.current = chipNow?.dataset['ply'];
    if (held === null) return;
    // The held button may be gone or disabled now (the last stop has no next one).
    const target = [...this.body.querySelectorAll<HTMLButtonElement>('[data-gk]')].find((b) => b.dataset['gk'] === held && !b.disabled)
      ?? chipNow ?? this.body.querySelector<HTMLElement>('[data-gk="closeGuide"]');
    target?.focus({ preventScroll: true });
  }
}
