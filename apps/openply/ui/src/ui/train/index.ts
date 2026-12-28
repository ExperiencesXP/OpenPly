import { onLocaleChange, t as tr } from '../../i18n';
import type { Route } from '../../logic/router';
import './today';
import './puzzles';
import './woodpecker';
import './blunder-shield';
import './practice';
import './calculation';
import './clock';
import { trainSections, type TrainSectionDeps } from './registry';
import { keepTabInView } from '../tabs';
import { TrainCoachPanel } from '../trainCoach';

/** Train hub. Sections register themselves; the hub owns only navigation and mount lifetimes. */
export class TrainView {
  private active = false;
  private activeId = '';
  private exercise: TrainSectionDeps['exercise'];
  private cleanup: (() => void) | null = null;
  private body!: HTMLElement;
  private readonly coach: TrainCoachPanel;

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: TrainSectionDeps,
  ) {
    this.build();
    this.coach = new TrainCoachPanel(this.host.querySelector<HTMLElement>('.train-coach') as HTMLElement, deps);
    onLocaleChange(() => {
      this.host.querySelector('#trainTitle')!.textContent = tr('nav.train');
      this.host.querySelector('.train-tabs')!.setAttribute('aria-label', tr('training.index.trainingSections'));
      if (this.active) this.paintTabs();
    });
  }

  private build(): void {
    this.host.innerHTML = `
      <header class="view-head train-head"><div class="vh-title"><h1 id="trainTitle" tabindex="-1">${tr('nav.train')}</h1></div></header>
      <nav class="tabs train-tabs" aria-label="${tr('training.index.trainingSections')}" role="tablist"></nav>
      <div class="train-body" id="trainPanel" role="tabpanel"></div>
      <div class="train-coach"></div>`;
    this.body = this.host.querySelector<HTMLElement>('.train-body') as HTMLElement;
    this.host.setAttribute('aria-labelledby', 'trainTitle');
    this.host.querySelector('.train-tabs')?.addEventListener('keydown', (event) => this.onTabKey(event as KeyboardEvent));
  }

  setActive(active: boolean, route?: Extract<Route, { name: 'train' }>): void {
    const wasActive = this.active;
    this.active = active;
    if (!active) {
      this.unmount();
      this.activeId = '';
      this.exercise = undefined;
      return;
    }
    const requested = route?.section;
    const section = trainSections.find((candidate) => candidate.id === requested) ?? trainSections[0];
    if (!section) return;
    const puzzleId = route?.puzzleId;
    const newExercise = !!puzzleId && puzzleId !== this.exercise?.puzzleId;
    this.exercise = puzzleId ? { puzzleId, ...(route.rating != null ? { rating: route.rating } : {}) } : undefined;
    if (!wasActive || section.id !== this.activeId || newExercise) this.mount(section.id);
    else this.paintTabs();
  }

  focusTitle(): void {
    if (this.host.querySelector('.train-tabs :focus')) return;
    this.host.querySelector<HTMLElement>('#trainTitle')?.focus({ preventScroll: true });
  }

  private mount(id: string): void {
    this.unmount();
    this.activeId = id;
    const section = trainSections.find((candidate) => candidate.id === id);
    if (!section) return;
    this.paintTabs();
    // Each section gets a fresh mount point: anything a previous section left on its host (a
    // listener its cleanup missed) goes away with the old element instead of reacting to the new one.
    const fresh = this.body.cloneNode(false) as HTMLElement;
    this.body.replaceWith(fresh);
    this.body = fresh;
    this.body.setAttribute('aria-labelledby', `train-tab-${id}`);
    this.cleanup = section.mount(this.body, { ...this.deps, coach: this.coach, ...(this.exercise ? { exercise: this.exercise } : {}) }) ?? null;
  }

  private unmount(): void {
    this.cleanup?.();
    this.cleanup = null;
    this.coach.hide();
    this.body.innerHTML = '';
  }

  private paintTabs(): void {
    const tabs = this.host.querySelector<HTMLElement>('.train-tabs') as HTMLElement;
    const hadFocus = tabs.querySelector(':focus');
    tabs.innerHTML = trainSections
      .map((section) => {
        const selected = section.id === this.activeId;
        const icon = typeof section.icon === 'function' ? section.icon(18) : section.icon;
        return `<a id="train-tab-${section.id}" class="tab" role="tab" aria-selected="${selected}"${selected ? ' aria-controls="trainPanel"' : ''} tabindex="${selected ? 0 : -1}" href="#/train/${section.id}">${icon}<span>${section.label}</span></a>`;
      })
      .join('');
    if (hadFocus) tabs.querySelector<HTMLElement>('[aria-selected="true"]')?.focus({ preventScroll: true });
    keepTabInView(tabs);
  }

  private onTabKey(event: KeyboardEvent): void {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    const tabs = Array.from(this.host.querySelectorAll<HTMLAnchorElement>('.train-tabs .tab'));
    if (tabs.length === 0) return;
    event.preventDefault();
    const current = Math.max(0, tabs.findIndex((tab) => tab.getAttribute('aria-selected') === 'true'));
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : (current + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    tabs[next]?.focus();
    tabs[next]?.click();
  }
}
