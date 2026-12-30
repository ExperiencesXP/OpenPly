import type { AppSource, EngineStatus } from '../data/appTypes';
import { readAllReviewProgress, subscribeReviewProgress } from '../data/reviewProgress';
import { onLocaleChange, t as tr, type MessageKey } from '../i18n';
import { evaluateChecklist, type ChecklistFacts, type ChecklistState, type ChecklistStepId } from '../logic/checklist';
import { engineHealth } from '../logic/engine';
import type { Route } from '../logic/router';
import type { AccountsState } from '../state/accounts';
import { escapeHtml as esc, icons } from './icons';
import type { Tips } from './tips';
import './checklist.css';

const DISMISSED_KEY = 'openply.checklist.dismissed';
const REVIEWED_KEY = 'openply.checklist.reviewed';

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

interface Deps {
  source: AppSource;
  tips: Pick<Tips, 'enabled' | 'startTour' | 'subscribe'>;
  auto: boolean;
  go(route: Route): void;
  openFirstGame(): Promise<void>;
  onChange(): void;
  onDismiss(): void;
  onHiddenWithFocus?(): void;
}

const TITLE: Record<ChecklistStepId, MessageKey> = {
  engine: 'checklist.engineTitle',
  games: 'checklist.gamesTitle',
  review: 'checklist.reviewTitle',
};

const ACTION: Record<ChecklistStepId, MessageKey> = {
  engine: 'checklist.engineAction',
  games: 'checklist.gamesAction',
  review: 'checklist.reviewAction',
};

/**
 * First-start checklist on the Library screen: three steps ticked automatically from real state.
 * Shares the "Show first-time tips" setting and stays out of sight for existing users.
 */
export class FirstStartChecklist {
  private dismissed = read(DISMISSED_KEY) === '1';
  private openedReview = read(REVIEWED_KEY) === '1';
  private engineReady = false;
  private hasEngine = false;
  private accountsReady = false;
  private hasAccount = false;
  private archiveReady = false;
  private gameCount = 0;
  private hasAnalysedGame = false;
  private hasReviewProgress = readAllReviewProgress().length > 0;
  private slot: HTMLElement | null = null;
  private lastHtml = '';
  private archiveRequest = 0;
  private unsubTips: () => void;
  private unsubProgress: () => void;
  private unsubLocale: () => void;

  constructor(private readonly deps: Deps) {
    this.unsubTips = deps.tips.subscribe((event) => {
      if (event === 'restart') {
        this.dismissed = false;
        write(DISMISSED_KEY, null);
      }
      this.sync();
    });
    this.unsubProgress = subscribeReviewProgress((_id, progress) => {
      if (progress) {
        this.hasReviewProgress = true;
        this.sync();
      }
    });
    this.unsubLocale = onLocaleChange(() => this.render());
  }

  attach(slot: HTMLElement): void {
    this.slot = slot;
    slot.addEventListener('click', (event) => {
      const action = (event.target as HTMLElement).closest<HTMLElement>('[data-checklist]')?.dataset['checklist'];
      if (!action) return;
      if (action === 'engine') this.deps.go({ name: 'settings', section: 'engine' });
      else if (action === 'games') this.deps.go({ name: 'import' });
      else if (action === 'review') void this.deps.openFirstGame();
      else if (action === 'tour') this.deps.tips.startTour();
      else if (action === 'dismiss') this.dismiss();
    });
    this.render();
  }

  get facts(): ChecklistFacts {
    return {
      ready: this.engineReady && this.accountsReady && this.archiveReady,
      hasEngine: this.hasEngine,
      hasAccount: this.hasAccount,
      gameCount: this.gameCount,
      hasReview: this.openedReview || this.hasReviewProgress || this.hasAnalysedGame,
      tipsEnabled: this.deps.tips.enabled,
      dismissed: this.dismissed,
      auto: this.deps.auto,
    };
  }

  get state(): ChecklistState {
    return evaluateChecklist(this.facts);
  }

  get visible(): boolean {
    return this.state.visible;
  }

  /** Used by `Tips` to avoid flashing a welcome tip while real state is still loading or duplicating the checklist. */
  get status(): 'pending' | 'active' | 'inactive' {
    const f = this.facts;
    if (!f.auto || !f.tipsEnabled || f.dismissed) return 'inactive';
    if (!f.ready) return 'pending';
    return this.state.visible ? 'active' : 'inactive';
  }

  setEngine(engine: EngineStatus | null): void {
    this.engineReady = true;
    this.hasEngine = engineHealth(engine) !== 'missing';
    this.sync();
  }

  setAccounts(accounts: AccountsState): void {
    if (!accounts.loaded || accounts.error != null) return;
    this.accountsReady = true;
    this.hasAccount = accounts.accounts.length > 0;
    this.sync();
  }

  setGameCount(total: number): void {
    if (this.gameCount === total && this.archiveReady) return;
    this.gameCount = total;
    this.sync();
  }

  noteReviewOpened(): void {
    if (this.openedReview) return;
    this.openedReview = true;
    write(REVIEWED_KEY, '1');
    this.sync();
  }

  async refreshArchive(): Promise<void> {
    const req = ++this.archiveRequest;
    try {
      const [total, analysed, progress] = await Promise.all([
        this.deps.source.countLibrary({}),
        this.deps.source.countLibrary({ analysed_only: true }),
        this.deps.source.listReviewProgress ? this.deps.source.listReviewProgress() : Promise.resolve(null),
      ]);
      if (req !== this.archiveRequest) return;
      this.gameCount = total;
      this.hasAnalysedGame = analysed > 0;
      if (progress && progress.length > 0) this.hasReviewProgress = true;
      this.archiveReady = true;
      this.sync();
    } catch {
      // If the archive cannot be read yet, keep the checklist hidden rather than flashing it to an existing user.
    }
  }

  dismiss(): void {
    this.dismissed = true;
    write(DISMISSED_KEY, '1');
    this.render();
    this.deps.onDismiss();
    this.deps.onChange();
  }

  private sync(): void {
    this.render();
    this.deps.onChange();
  }

  private hintFor(id: ChecklistStepId, done: boolean): string {
    if (done) return '';
    if (id === 'engine') return tr('checklist.engineHint');
    if (id === 'games') return tr('checklist.gamesHint');
    return this.gameCount > 0 ? tr('checklist.reviewHint') : tr('checklist.reviewNeedsGame');
  }

  private render(): void {
    if (!this.slot) return;
    const st = this.state;
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    const hadFocus = Boolean(active && typeof this.slot.contains === 'function' && this.slot.contains(active));
    const focusedAction = hadFocus && active instanceof HTMLElement
      ? active.closest<HTMLElement>('[data-checklist]')?.dataset['checklist'] ?? null
      : null;
    this.slot.hidden = !st.visible;
    if (!st.visible) {
      this.slot.removeAttribute('aria-labelledby');
      if (this.lastHtml !== '') {
        this.slot.innerHTML = '';
        this.lastHtml = '';
      }
      if (hadFocus) this.deps.onHiddenWithFocus?.();
      return;
    }
    this.slot.setAttribute('aria-labelledby', 'checklistTitle');
    const items = st.steps.map((step) => {
      const hint = this.hintFor(step.id, step.done);
      const primary = st.nextStep === step.id ? ' data-primary' : '';
      const statusText = tr(step.done ? 'checklist.stepDone' : 'checklist.stepTodo');
      return `<li class="checklist-step${step.done ? ' is-done' : ''}" data-step="${step.id}">
        <span class="checklist-mark" aria-hidden="true">${step.done ? icons.check(12) : ''}</span>
        <span class="checklist-body">
          <span class="checklist-label"><span class="sr-only">${esc(statusText)} </span>${esc(tr(TITLE[step.id]))}</span>
          ${hint ? `<span class="checklist-hint">${esc(hint)}</span>` : ''}
        </span>
        ${step.actionable ? `<button class="chip-btn" type="button" data-checklist="${step.id}"${primary}>${esc(tr(ACTION[step.id]))}</button>` : ''}
      </li>`;
    }).join('');
    const html = `
      <header class="checklist-head">
        <div class="checklist-title-wrap">
          <h2 id="checklistTitle">${esc(tr('checklist.title'))}</h2>
          <span class="checklist-progress" aria-live="polite" aria-atomic="true">${esc(tr('checklist.progress', { done: st.doneCount, total: st.totalCount }))}</span>
        </div>
        <div class="checklist-head-actions">
          <button class="chip-btn" type="button" data-checklist="tour">${esc(tr('tips.startTour'))}</button>
          <button class="chip-btn" type="button" data-checklist="dismiss">${esc(tr('checklist.dismiss'))}</button>
        </div>
      </header>
      <ol class="checklist-steps">${items}</ol>`;
    if (html === this.lastHtml) return;
    this.slot.innerHTML = html;
    this.lastHtml = html;
    if (hadFocus && typeof this.slot.querySelector === 'function') {
      const nextFocus = (focusedAction ? this.slot.querySelector<HTMLElement>(`[data-checklist="${focusedAction}"]`) : null)
        ?? this.slot.querySelector<HTMLElement>('[data-checklist]');
      nextFocus?.focus({ preventScroll: true });
    }
  }

  dispose(): void {
    this.unsubTips();
    this.unsubProgress();
    this.unsubLocale();
  }
}
