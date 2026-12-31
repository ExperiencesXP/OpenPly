import type { AppSource } from '../data/appTypes';
import type { AnalysisDepth } from '../data/types';
import { onLocaleChange, t as tr, type MessageKey } from '../i18n';
import { fasterThreads, nextTip, SLOW_ANALYSIS_MS, type TipId } from '../logic/tips';
import type { Route } from '../logic/router';
import type { Controller } from '../state/actions';
import type { QueueModel } from '../state/queue';
import { activeEntries, ladderDepths } from '../logic/queue';
import { focusDialog, holdDialogKeys } from './dialogFocus';
import { escapeHtml as esc, icons } from './icons';
import './tips.css';

const OFF_KEY = 'openply.tips';
const SEEN_KEY = 'openply.tips.seen';

interface Deps {
  source: AppSource;
  ctl: Controller;
  queue: QueueModel;
  go(route: Route): void;
  /** While the tour is open the screens behind it must not take the focus. */
  touring(on: boolean): void;
  /** False in the browser preview unless it asks for tips. The tour and Settings always work. */
  auto: boolean;
  /** Whether the first-start checklist is still loading, visible, or done/off. */
  checklistState?(): 'pending' | 'active' | 'inactive';
}

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Storage may be unavailable; the choice still holds for this session.
  }
}

const TEXT: Record<TipId, MessageKey> = {
  welcome: 'tips.welcome',
  speed: 'tips.speed',
  import: 'tips.import',
  library: 'tips.library',
  review: 'tips.review',
  coach: 'tips.coach',
  insights: 'tips.insights',
  train: 'tips.train',
  analysis: 'tips.analysis',
  online: 'tips.online',
};

const ACTION: Partial<Record<TipId, MessageKey>> = {
  welcome: 'tips.startTour',
  speed: 'tips.speedAction',
  coach: 'tips.openSetting',
  online: 'tips.openSetting',
};

const TOUR: readonly { route: 'import' | 'library' | 'insights' | 'train' | 'analysis' | 'settings'; title: MessageKey; text: MessageKey }[] = [
  { route: 'import', title: 'nav.import', text: 'tour.import' },
  { route: 'library', title: 'nav.library', text: 'tour.library' },
  { route: 'insights', title: 'nav.insights', text: 'tour.insights' },
  { route: 'train', title: 'nav.train', text: 'tour.train' },
  { route: 'analysis', title: 'nav.analysisBoard', text: 'tour.analysis' },
  { route: 'settings', title: 'nav.settings', text: 'tour.settings' },
];

/**
 * First-time tips: one line above the screen that covers nothing and takes no focus. Also the tour
 * of the interface and the "Faster analysis" dialog, which Settings opens too.
 */
export class Tips {
  private on = read(OFF_KEY) !== 'off';
  private seen = new Set((read(SEEN_KEY) ?? '').split(',').filter(Boolean));
  private current: TipId | null = null;
  private route: Route = { name: 'library' };
  /** One tip for each visit to a screen. */
  private given = false;
  private slow = false;
  private slowTimer: number | null = null;
  private dialogOpen = false;
  private listeners = new Set<(event: 'enabled' | 'restart') => void>();

  constructor(
    private readonly shell: HTMLElement,
    private readonly bar: HTMLElement,
    private readonly deps: Deps,
  ) {
    bar.addEventListener('click', (event) => {
      const action = (event.target as HTMLElement).closest<HTMLElement>('[data-tip]')?.dataset['tip'];
      if (action === 'off') {
        this.setEnabled(false);
        deps.ctl.toast(tr('tips.offToast'));
      } else if (action) {
        const id = this.current;
        this.dismiss();
        if (action === 'act') this.act(id);
      }
    });
    onLocaleChange(() => this.render());
    if (deps.auto) deps.queue.subscribe(() => this.watchAnalysis());
  }

  get enabled(): boolean {
    return this.on;
  }

  subscribe(fn: (event: 'enabled' | 'restart') => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private notify(event: 'enabled' | 'restart'): void {
    for (const fn of this.listeners) fn(event);
  }

  setEnabled(on: boolean): void {
    this.on = on;
    write(OFF_KEY, on ? null : 'off');
    this.current = null;
    this.given = false;
    this.notify('enabled');
    this.pick();
  }

  /** Forget which tips were read and give them all again. */
  restart(): void {
    this.seen.clear();
    write(SEEN_KEY, null);
    this.on = true;
    write(OFF_KEY, null);
    this.current = null;
    this.given = false;
    this.notify('restart');
    this.pick();
  }

  /** Re-evaluate the current screen (e.g. after the first-start checklist settles). */
  refresh(): void {
    const status = this.deps.checklistState?.() ?? 'inactive';
    // The checklist offers the tour itself: once it is done, the welcome must not offer it again.
    if (status === 'active' && !this.seen.has('welcome')) this.markSeen('welcome');
    if (status === 'active' && this.current && this.current !== 'speed') {
      this.current = null;
      this.given = false;
    }
    this.pick();
  }

  /** Keep the tip bar quiet for the rest of this screen visit (e.g. right after dismissing the checklist). */
  suppressCurrentVisit(): void {
    if (this.current === 'speed') return;
    this.current = null;
    this.given = true;
    this.render();
  }

  screen(route: Route): void {
    const moved = route.name !== this.route.name;
    this.route = route;
    if (moved) {
      // Leaving a screen counts as having read its tip. The two that offer something wait for an answer.
      if (this.current && this.current !== 'welcome' && this.current !== 'speed') this.markSeen(this.current);
      this.current = null;
      this.given = false;
    }
    this.pick();
  }

  private pick(): void {
    if (this.deps.auto && this.on && !this.dialogOpen) {
      const checklist = this.deps.checklistState?.() ?? 'inactive';
      if (checklist === 'pending' && !this.slow) {
        this.render();
        return;
      }
      const next = nextTip(this.route.name, this.seen, this.deps.ctl.store.state.settings, this.slow, checklist === 'active');
      if (next && (!this.given || next === 'speed')) {
        this.current = next;
        this.given = true;
      }
    }
    this.render();
  }

  private render(): void {
    const id = this.dialogOpen || !this.on ? null : this.current;
    this.bar.hidden = !id;
    this.bar.setAttribute('aria-label', tr('tips.label'));
    if (!id) {
      this.bar.innerHTML = '';
      return;
    }
    const action = ACTION[id];
    this.bar.innerHTML = `<p>${esc(tr(TEXT[id]))}</p><div class="tip-actions">
      ${action ? `<button class="chip-btn" type="button" data-tip="act" data-primary>${esc(tr(action))}</button>` : ''}
      <button class="chip-btn" type="button" data-tip="ok">${esc(tr(action ? 'tips.notNow' : 'tips.gotIt'))}</button>
      <button class="tip-off" type="button" data-tip="off">${esc(tr('tips.turnOff'))}</button></div>`;
  }

  private markSeen(id: TipId): void {
    this.seen.add(id);
    write(SEEN_KEY, [...this.seen].join(','));
  }

  private dismiss(): void {
    if (this.current) this.markSeen(this.current);
    this.current = null;
    this.render();
  }

  private act(id: TipId | null): void {
    if (id === 'welcome') this.startTour();
    else if (id === 'speed') void this.openSpeed();
    else if (id === 'coach') this.deps.go({ name: 'settings', section: 'coachai' });
    else if (id === 'online') this.deps.go({ name: 'settings', section: 'cloud' });
  }

  private watchAnalysis(): void {
    const { snapshot, paused } = this.deps.queue;
    const busy = !!snapshot && !paused && activeEntries(snapshot).length > 0;
    if (busy && this.slowTimer === null) {
      this.slowTimer = window.setTimeout(() => {
        this.slow = true;
        this.pick();
      }, SLOW_ANALYSIS_MS);
    } else if (!busy && this.slowTimer !== null) {
      window.clearTimeout(this.slowTimer);
      this.slowTimer = null;
      this.slow = false;
    }
  }

  /* ---------------------------------------------------------------- tour */

  startTour(): void {
    if (this.dialogOpen) return;
    const back = this.route;
    let step = 0;
    this.dialogOpen = true;
    this.deps.touring(true);
    this.render();
    const layer = document.createElement('div');
    layer.className = 'tour';
    layer.innerHTML = `<div class="tour-spot" aria-hidden="true"></div>
      <div class="modal tour-card" role="dialog" aria-modal="true" aria-labelledby="tourTitle" aria-describedby="tourText" tabindex="-1"></div>`;
    document.body.appendChild(layer);
    const spot = layer.querySelector<HTMLElement>('.tour-spot')!;
    const card = layer.querySelector<HTMLElement>('.tour-card')!;

    const place = () => {
      const item = this.shell.querySelector<HTMLElement>(`[data-nav-route="${TOUR[step]!.route}"]`);
      if (!item) return;
      item.scrollIntoView({ block: 'nearest', inline: 'center' });
      const box = item.getBoundingClientRect();
      Object.assign(spot.style, { left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px` });
      const size = { width: card.offsetWidth, height: card.offsetHeight };
      const bar = this.shell.dataset['nav'] === 'bar';
      const left = bar ? box.left + box.width / 2 - size.width / 2 : box.right + 14;
      const top = bar ? box.top - size.height - 14 : box.top + box.height / 2 - size.height / 2;
      card.style.left = `${Math.max(8, Math.min(left, innerWidth - size.width - 8))}px`;
      card.style.top = `${Math.max(8, Math.min(top, innerHeight - size.height - 8))}px`;
    };
    const show = () => {
      const { route, title, text } = TOUR[step]!;
      const last = step === TOUR.length - 1;
      this.deps.go({ name: route });
      card.innerHTML = `<header class="modal-head"><h2 id="tourTitle">${esc(tr(title))}</h2><span class="muted">${esc(tr('tour.step', { step: step + 1, total: TOUR.length }))}</span></header>
        <p class="tour-text" id="tourText">${esc(tr(text))}</p>
        <footer class="modal-foot">
          ${last ? '' : `<button class="chip-btn" type="button" data-tour="end">${esc(tr('tour.skip'))}</button>`}
          ${step > 0 ? `<button class="chip-btn" type="button" data-tour="back">${esc(tr('tour.back'))}</button>` : ''}
          <button class="btn-primary" type="button" data-tour="next" autofocus>${esc(tr(last ? 'tour.done' : 'tour.next'))}</button>
        </footer>`;
      place();
      focusDialog(card);
    };
    const end = () => {
      window.removeEventListener('resize', place);
      layer.remove();
      release();
      this.dialogOpen = false;
      this.markSeen('welcome');
      this.deps.touring(false);
      this.deps.go(back);
    };
    layer.addEventListener('click', (event) => {
      const action = (event.target as HTMLElement).closest<HTMLElement>('[data-tour]')?.dataset['tour'];
      if (action === 'end' || (action === 'next' && step === TOUR.length - 1)) end();
      else if (action) {
        step += action === 'next' ? 1 : -1;
        show();
      }
    });
    const release = holdDialogKeys(card, end);
    window.addEventListener('resize', place);
    show();
  }

  /* ---------------------------------------------------------------- faster analysis */

  async openSpeed(): Promise<void> {
    if (this.dialogOpen) return;
    this.dialogOpen = true;
    this.render();
    const { ctl, source } = this.deps;
    const status = await source.engineStatus().catch(() => null);
    const threads = fasterThreads(status?.max_threads);
    const settings = () => ctl.store.state.settings;
    const slowerDepth: AnalysisDepth = settings().analysis_depth === 'fast' ? 'deep' : settings().analysis_depth;
    const scrim = document.createElement('div');
    scrim.className = 'modal-scrim';
    scrim.innerHTML = `<div class="modal speed-card" role="dialog" aria-modal="true" aria-labelledby="speedTitle" aria-describedby="speedIntro" tabindex="-1">
      <header class="modal-head"><span class="modal-ico">${icons.cpu(22)}</span><h2 id="speedTitle">${esc(tr('speed.title'))}</h2></header>
      <p class="tour-text" id="speedIntro">${esc(tr('speed.intro'))}</p><div class="speed-rows" data-speed-rows></div>
      <footer class="modal-foot"><button class="chip-btn" type="button" data-speed="more">${esc(tr('speed.allSettings'))}</button>
        <button class="btn-primary" type="button" data-speed="close">${esc(tr('tour.done'))}</button></footer></div>`;
    const dialog = scrim.querySelector<HTMLElement>('.modal')!;
    const rows = scrim.querySelector<HTMLElement>('[data-speed-rows]')!;

    const isOn = (id: string): boolean => id === 'threads'
      ? (settings().engine_threads ?? 0) >= (threads ?? Infinity)
      : id === 'depth' ? settings().analysis_depth === 'fast' : settings().cloud_evals === true;
    const row = (id: string, label: string, hint: string) => `<div class="set-row"><div class="set-text"><span class="set-label">${esc(label)}</span><span class="set-hint" id="speed-${id}">${esc(hint)}</span></div>
      <button class="switch" type="button" role="switch" data-speed="${id}" aria-checked="${isOn(id)}" aria-label="${esc(label)}" aria-describedby="speed-${id}"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>`;
    const [fast] = ladderDepths(settings().engine_depths);
    rows.innerHTML = `${threads ? row('threads', tr('speed.threads'), tr('speed.threadsHelp', { threads })) : ''}
      ${row('depth', tr('speed.depth'), tr('speed.depthHelp', { fast }))}
      ${row('cloud', tr('speed.cloud'), tr('speed.cloudHelp'))}`;

    const close = () => {
      scrim.remove();
      release();
      this.dialogOpen = false;
      this.render();
    };
    scrim.addEventListener('click', (event) => {
      const target = (event.target as HTMLElement).closest<HTMLElement>('[data-speed]');
      const id = target?.dataset['speed'];
      if (!id) return;
      if (id === 'close') close();
      else if (id === 'more') {
        close();
        this.deps.go({ name: 'settings', section: 'engine' });
      } else {
        const on = !isOn(id);
        void ctl.updateSettings(id === 'threads'
          ? { engine_threads: on ? threads : null }
          : id === 'depth' ? { analysis_depth: on ? 'fast' : slowerDepth } : { cloud_evals: on })
          // The stored value decides, so a failed save shows as it is.
          .then(() => target.setAttribute('aria-checked', String(isOn(id))));
      }
    });
    document.body.appendChild(scrim);
    const release = holdDialogKeys(dialog, close);
  }
}

