import type { ReviewSource } from '../data/source';
import { isKeyClass, MOVE_CLASSES, type ArrowMode, type MoveClass, type ReviewSettings } from '../data/types';
import { keyToAction } from '../logic/keyboard';
import { computeLayout } from '../logic/layout';
import { Controller } from '../state/actions';
import { accuracyFor, totalPlies } from '../state/selectors';
import { Store, initialState, type AppState } from '../state/store';
import { BoardView } from './board';
import { ClockStrip, EvalGraph } from './charts';
import { CoachCard } from './coach';
import { renderControls } from './controls';
import { classLabel, fmtAcc } from './format';
import { escapeHtml, icons } from './icons';
import { MoveList, MoveStrip } from './moves';
import { EvalBar, PlayerBars } from './panels';
import { renderSettings } from './settings';
import { SummaryView } from './summary';

const SHELL = `
<div class="app" id="appRoot">
  <header class="topbar" id="topbar"></header>
  <main class="stage" id="stage">
    <section class="board-col" aria-label="Board">
      <div class="pbar pbar-top" id="pbarTop"></div>
      <div class="boardwrap" id="boardwrap">
        <div class="evalbar" id="evalbar"></div>
        <div class="board-sq" id="board"></div>
      </div>
      <div class="pbar pbar-bottom" id="pbarBottom"></div>
      <div class="under" id="under">
        <div class="graph" id="graph"></div>
        <div class="strip" id="strip"></div>
      </div>
    </section>
    <aside class="rail" aria-label="Review">
      <div class="coach" id="coach"></div>
      <div class="summary" id="summary"></div>
      <div class="moves" id="moves"></div>
      <div class="mstrip" id="mstrip"></div>
      <div class="controls" id="controls"></div>
    </aside>
  </main>
  <div class="settings-host" id="settings"></div>
  <div class="toast" id="toast" role="status" aria-live="polite"></div>
  <div class="load-error" id="loadError" hidden></div>
</div>`;

function $(id: string): HTMLElement {
  return document.getElementById(id) as HTMLElement;
}

export class App {
  readonly store: Store;
  readonly ctl: Controller;
  private board!: BoardView;
  private evalbar!: EvalBar;
  private bars!: PlayerBars;
  private graph!: EvalGraph;
  private strip!: ClockStrip;
  private moveList!: MoveList;
  private moveStrip!: MoveStrip;
  private coach!: CoachCard;
  private summary!: SummaryView;
  private lastTop = '';
  private lastControls = '';
  private lastSettingsKey = '';
  private lastBoardSize = 0;

  constructor(
    private readonly host: HTMLElement,
    source: ReviewSource,
  ) {
    this.store = new Store(initialState(window.innerWidth, window.innerHeight));
    this.ctl = new Controller(this.store, source);
  }

  async start(): Promise<void> {
    this.host.innerHTML = SHELL;
    const ctl = this.ctl;
    this.board = new BoardView($('board'), ctl);
    this.evalbar = new EvalBar($('evalbar'));
    this.bars = new PlayerBars($('pbarTop'), $('pbarBottom'));
    this.graph = new EvalGraph($('graph'), { onPick: (ply) => ctl.goto(ply) });
    this.strip = new ClockStrip($('strip'), { onPick: (ply) => ctl.goto(ply) });
    this.moveList = new MoveList($('moves'));
    this.moveStrip = new MoveStrip($('mstrip'));
    this.coach = new CoachCard($('coach'));
    this.summary = new SummaryView($('summary'), ctl);

    this.bindEvents();
    this.store.subscribe((s) => this.render(s));
    window.addEventListener('resize', () => this.onResize());
    this.onResize();
    this.render(this.store.state);
    await ctl.init();
    document.documentElement.dataset['ready'] = 'true';
  }

  private onResize(): void {
    this.store.set({ layout: computeLayout(window.innerWidth, window.innerHeight) });
  }

  /* ----------------------------------------------------------------- render */

  private render(s: AppState): void {
    document.documentElement.dataset['theme'] = s.settings.theme;
    const root = $('appRoot');
    const L = s.layout;
    root.dataset['layout'] = L.mode;
    root.dataset['screen'] = s.screen;
    root.dataset['mode'] = s.explore ? 'explore' : s.retry ? 'retry' : 'review';
    root.dataset['clock'] = s.bundle && s.bundle.game.time_control.initial_ms > 0 ? 'yes' : 'no';
    const st = root.style;
    st.setProperty('--board', `${L.board}px`);
    st.setProperty('--rail', `${L.rail}px`);
    st.setProperty('--coach-h', `${L.coach}px`);
    st.setProperty('--graph-h', `${L.graph}px`);
    st.setProperty('--strip-h', `${L.strip}px`);
    st.setProperty('--eb-w', `${L.evalBar}px`);
    const eb =
      s.settings.eval_bar_location === 'auto' ? (L.mode === 'rail' ? 'right' : 'left') : s.settings.eval_bar_location;
    $('boardwrap').dataset['eb'] = eb;
    root.dataset['eb'] = eb;

    const err = $('loadError');
    err.hidden = !s.loadError;
    err.textContent = s.loadError ?? '';

    this.renderTop(s);
    if (!s.bundle) return;

    this.board.update(s);
    if (L.board !== this.lastBoardSize) {
      this.lastBoardSize = L.board;
      requestAnimationFrame(() => this.board.redraw());
    }
    this.evalbar.update(s);
    this.bars.update(s);
    this.graph.update(s);
    this.strip.update(s);
    if (L.mode === 'rail') this.moveList.update(s);
    else this.moveStrip.update(s);
    if (s.screen === 'review') this.coach.update(s);
    else this.summary.update(s);

    const controls = renderControls(s);
    if (controls !== this.lastControls) {
      this.lastControls = controls;
      $('controls').innerHTML = controls;
    }

    this.renderSettings(s);
    const toast = $('toast');
    toast.textContent = s.toast ?? '';
    toast.classList.toggle('is-visible', !!s.toast);
  }

  private renderTop(s: AppState): void {
    const g = s.bundle?.game;
    const review = s.screen === 'review';
    const acc = s.bundle ? accuracyFor(s) : null;
    const tc = g?.time_control;
    const sub = g
      ? [g.opening?.name, tc ? `${tc.raw.replace('+', '+')} ${tc.speed ?? ''}`.trim() : '', g.termination && g.result !== '*' ? `${g.result} ${g.termination.toLowerCase()}` : g.result]
          .filter(Boolean)
          .join(' \u00b7 ')
      : '';
    const adj = (c: 'white' | 'black') => {
      const a = acc?.adjusted?.[c].overall;
      const o = acc?.report[c].overall;
      return a != null && o != null && Math.abs(a - o) >= 0.05 ? `<small class="acc-adj-chip" title="Adjusted after your retried moves">\u2192 ${fmtAcc(a)}</small>` : '';
    };
    const accChip = acc
      ? `<button class="acc-chip" data-action="backSummary" title="${escapeHtml(`Accuracy (${s.settings.accuracy_method === 'lichess' ? 'Lichess formula' : 'chess.com-style estimate'}). Open the summary.`)}" aria-label="Accuracy: White ${fmtAcc(acc.report.white.overall)}, Black ${fmtAcc(acc.report.black.overall)}"><i class="pl-colour is-white"></i><b>${fmtAcc(acc.report.white.overall)}</b>${adj('white')}<i class="pl-colour is-black"></i><b>${fmtAcc(acc.report.black.overall)}</b>${adj('black')}</button>`
      : '';
    const picker = s.gamePickerOpen
      ? `<div class="picker" role="listbox" aria-label="Choose a game">${s.games
          .map(
            (x) =>
              `<button class="picker-item" role="option" aria-selected="${x.id === s.gameId}" data-action="loadGame" data-id="${x.id}"><span class="pi-title">${escapeHtml(x.title)}</span><span class="pi-sub">${escapeHtml(x.subtitle)}</span>${x.id === s.gameId ? icons.check(16) : ''}</button>`,
          )
          .join('')}</div>`
      : '';
    const html = `
      <div class="tb-left">
        ${review ? `<button class="icon-btn" data-action="backSummary" aria-label="Back to the summary" title="Summary">${icons.back(20)}</button>` : `<span class="tb-logo">${icons.logo(26)}</span>`}
        <div class="tb-game">
          <button class="game-btn" data-action="picker" aria-haspopup="listbox" aria-expanded="${s.gamePickerOpen}">
            <span class="tb-title">${g ? `${escapeHtml(g.white.name)} <span class="vs">vs</span> ${escapeHtml(g.black.name)}` : 'OpenPly Review'}</span>
            <span class="tb-sub">${escapeHtml(sub)}</span>
          </button>
          ${s.games.length > 1 ? `<span class="tb-chev">${icons.chevronDown(16)}</span>` : ''}
          ${picker}
        </div>
      </div>
      <div class="tb-mid">${review ? accChip : ''}</div>
      <div class="tb-right">
        <button class="icon-btn${s.settings.voice ? ' is-on' : ''}" data-action="voice" aria-pressed="${s.settings.voice}" aria-label="Read aloud" title="Read the coach aloud">${s.settings.voice ? icons.speaker(20) : icons.speakerOff(20)}</button>
        <button class="icon-btn" data-action="openSettings" aria-label="Review settings" title="Settings">${icons.gear(20)}</button>
      </div>`;
    if (html !== this.lastTop) {
      this.lastTop = html;
      $('topbar').innerHTML = html;
    }
  }

  private renderSettings(s: AppState): void {
    const host = $('settings');
    // Typing into a label field must not rebuild the panel, so labels are excluded from the key.
    const { class_labels: _labels, ...rest } = s.settings;
    void _labels;
    const key = s.settingsOpen ? JSON.stringify([rest, Object.keys(s.settings.class_labels).sort().join(',')]) : '';
    if (key === this.lastSettingsKey) return;
    this.lastSettingsKey = key;
    host.innerHTML = s.settingsOpen ? renderSettings(s) : '';
    host.classList.toggle('is-open', s.settingsOpen);
    if (s.settingsOpen) host.querySelector<HTMLElement>('.drawer')?.focus();
  }

  /* ----------------------------------------------------------------- events */

  private bindEvents(): void {
    const root = this.host;
    const ctl = this.ctl;
    root.addEventListener('click', (e) => {
      const el = (e.target as HTMLElement).closest<HTMLElement>('[data-action]');
      if (!el || (el as HTMLButtonElement).disabled) {
        if (this.store.state.gamePickerOpen && !(e.target as HTMLElement).closest('.tb-game')) ctl.toggleGamePicker();
        return;
      }
      this.dispatch(el);
    });

    root.addEventListener('change', (e) => {
      const t = e.target as HTMLInputElement;
      if (t.classList?.contains('lbl-input')) {
        void ctl.setClassLabel(t.dataset['class'] as MoveClass, t.value);
        const reset = root.querySelector<HTMLButtonElement>(`[data-action="resetLabel"][data-class="${t.dataset['class']}"]`);
        if (reset) reset.disabled = !t.value.trim();
      }
    });

    const hover = (e: Event, on: boolean) => {
      const el = (e.target as HTMLElement).closest<HTMLElement>('[data-hover-uci],[data-hover-square]');
      if (!el) return;
      this.store.set({
        hover: on ? { uci: el.dataset['hoverUci'], square: el.dataset['hoverSquare'] } : null,
      });
    };
    root.addEventListener('mouseover', (e) => hover(e, true));
    root.addEventListener('mouseout', (e) => hover(e, false));
    root.addEventListener('focusin', (e) => hover(e, true));
    root.addEventListener('focusout', (e) => hover(e, false));

    document.addEventListener('keydown', (e) => {
      const target = e.target as HTMLElement | null;
      const action = keyToAction({
        key: e.key,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        altKey: e.altKey,
        target: target
          ? { tagName: target.tagName, isContentEditable: target.isContentEditable, type: (target as HTMLInputElement).type }
          : null,
      });
      if (!action) return;
      // Space/Enter on a focused control must keep activating that control.
      if (action === 'toggleShow' && target && /^(BUTTON|A|SUMMARY)$/.test(target.tagName)) return;
      e.preventDefault();
      ctl.handleKey(action);
    });
  }

  private dispatch(el: HTMLElement): void {
    const ctl = this.ctl;
    const d = el.dataset;
    const s = this.store.state;
    switch (d['action']) {
      case 'goto':
        if (d['review']) ctl.startReview(null, Number(d['ply']));
        else ctl.goto(Number(d['ply']));
        break;
      case 'first': ctl.first(); break;
      case 'prev': ctl.prev(); break;
      case 'next': ctl.next(); break;
      case 'last': ctl.last(); break;
      case 'nextKey': ctl.nextKey(); break;
      case 'finish': ctl.backToSummary(); break;
      case 'autoplay': ctl.toggleAutoplay(); break;
      case 'flip': ctl.flip(); break;
      case 'startReview': ctl.startReview(); break;
      case 'tour': ctl.startReview(null); break;
      case 'backSummary': ctl.backToSummary(); break;
      case 'clearFilter': ctl.clearFilter(); break;
      case 'classRow': {
        const cls = d['cls'] as MoveClass;
        ctl.startReview({ cls, color: (d['color'] as 'w' | 'b') || null });
        break;
      }
      case 'coachCollapse': this.store.set({ coachCollapsed: !s.coachCollapsed }); break;
      case 'deeper': this.store.set({ deeperOpen: !s.deeperOpen }); break;
      case 'toggleShow': ctl.toggleShow(); break;
      case 'best': ctl.best(); break;
      case 'retry': ctl.startRetry(); break;
      case 'retryHint': ctl.retryHint(); break;
      case 'retryReveal': ctl.retryReveal(); break;
      case 'endRetry': ctl.endRetry(); break;
      case 'startExplore': ctl.startExplore(); break;
      case 'exitExplore': ctl.exitExplore(); break;
      case 'exploreUndo': ctl.exploreUndo(); break;
      case 'visual': {
        const note = s.bundle?.coach[s.ply - 1];
        const b = note?.buttons[Number(d['index'])];
        if (b) ctl.visual(b);
        break;
      }
      case 'picker': ctl.toggleGamePicker(); break;
      case 'loadGame': void ctl.loadGame(d['id'] as string); break;
      case 'openSettings': ctl.openSettings(true); break;
      case 'closeSettings': ctl.openSettings(false); break;
      case 'voice': void ctl.updateSettings({ voice: !s.settings.voice }); break;
      case 'expand': ctl.toggleExpanded(d['key'] as string); break;
      case 'clockOverlay': this.store.set({ clockOverlay: !s.clockOverlay }); break;
      case 'accMethod': void ctl.updateSettings({ accuracy_method: d['method'] as ReviewSettings['accuracy_method'] }); break;
      case 'set': {
        const key = d['key'] as keyof ReviewSettings;
        void ctl.updateSettings({ [key]: d['value'] as ArrowMode } as Partial<ReviewSettings>);
        break;
      }
      case 'toggleSetting': {
        const key = d['key'] as keyof ReviewSettings;
        void ctl.updateSettings({ [key]: !s.settings[key] } as Partial<ReviewSettings>);
        break;
      }
      case 'resetLabel': {
        const cls = d['class'] as MoveClass;
        void ctl.setClassLabel(cls, '');
        const input = this.host.querySelector<HTMLInputElement>(`.lbl-input[data-class="${cls}"]`);
        if (input) input.value = '';
        (el as HTMLButtonElement).disabled = true;
        break;
      }
    }
  }
}

// Re-exported for tests that want the label helper without the DOM.
export { classLabel, isKeyClass, MOVE_CLASSES, totalPlies };
