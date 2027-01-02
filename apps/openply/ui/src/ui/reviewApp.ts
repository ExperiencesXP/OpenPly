import { t as tr } from '../i18n';
import { bindLabels, label } from '../i18n/labels';
import { speedLabel } from '../logic/library';
import type { AppSource } from '../data/appTypes';
import type { ExplorerDatabase } from '../data/appTypes';
import { isKeyClass, MOVE_CLASSES, type Opening } from '../data/types';
import { describeTimeControl } from '../logic/clock';
import { exploreSteps, hasExploreLine } from '../logic/exploreLine';
import { variationEvaluation, variationLinesHtml } from './variationDock';
import { keyToAction } from '../logic/keyboard';
import { computeLayout, type LayoutMetrics } from '../logic/layout';
import { LiveSearch } from '../logic/liveSearch';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { targetDepth } from '../logic/queue';
import {
  deepenChoices,
  formatDeepenChoice,
  formatDeepenTargets,
  isTimeMode,
  type DeepenChoice,
} from '../logic/timedAnalysis';
import { chooseDepth } from './depthMenu';
import type { ThreatTab } from '../logic/threat';
import { isSpoilerHidden as isReplayHidden } from '../logic/spoilerFree';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { createBranchFromExplore } from '../logic/variationTree';
import { analysisSummary, cloudMarkerAt, type AnalysisSummary } from '../logic/refine';
import { conversionChallengeFromBundle } from '../logic/conversionChallenge';
import { formatRoute, type Route } from '../logic/router';
import { Controller } from '../state/actions';
import type { LiveModel } from '../state/live';
import { accuracyFor, activeFen, effectivePlyAnalysis, effectivePlyNote, effectivePlyPosition, fenAtPly, isJournalBlind, isSpoilerHidden, orientation, totalPlies, visiblePreview } from '../state/selectors';
import { Store, initialState, type AppState } from '../state/store';
import { BoardView } from './board';
import { ClockStrip, EvalGraph } from './charts';
import { reviewLines } from '../logic/lineStudy';
import { openLineStudy } from './lineStudy';
import { CoachCard } from './coach';
import { CoachChatDrawer } from './coachChat';
import { coachAiConfigured, coachTogether } from '../logic/coachChat';
import { NoteRewriter } from '../state/noteRewriter';
import { coachMayAnswer, currentTalk, reviewCoachView } from '../state/coachContext';
import { renderControls } from './controls';
import { ExportPgnDialog } from './exportDialog';
import { GuideBar } from './guideBar';
import { classLabel, fmtAcc } from './format';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { escapeHtml, icons } from './icons';
import { MoveList, MoveStrip } from './moves';
import { OpeningHeader } from './openingHeader';
import { OpeningExplorer } from './openingExplorer';
import { EvalBar, PlayerBars } from './panels';
import { renderLoadError, renderPending } from './pending';
import { PinnedBoardView } from './pinnedBoard';
import { renderAnalysisPending } from './analysisPending';
import {
  renderComparePanel,
  renderDecisionJournalPanel,
  renderFindInGamesPanel,
  renderPlayoutPanel,
  renderSpoilerRevealPanel,
  renderTablebasePanel,
  renderThreatPanel,
  renderWhyNotPanel,
  renderSessionBar,
  renderSessionSetupPanel,
} from './reviewPanels';
import { handleLabelChange, handleSettingsAction, handleVoiceChange, handleVoiceInput, handleVolumeChange, handleVolumeInput, renderSettings } from './settings';
import { SummaryView } from './summary';
import { renderReviewTools } from './reviewTools';
import { ShareImageDialog } from './shareImage';
import { applyBoardSettings } from './boardLook';
import { shareCardModel } from '../logic/shareCard';
import type { SessionKind, SessionScope } from '../logic/session';
import { ReviewBookmarks } from './reviewBookmarks';
import { connectReviewBookmarks, type ReviewBookmark } from '../data/reviewBookmarks';
import { connectDecisionJournal } from '../data/decisionJournal';
import type { ConfidenceLevel, DecisionEntry, EvalAssessment } from '../logic/decisionJournal';
import { connectReviewProgress } from '../data/reviewProgress';
import type { ReviewProgress } from '../logic/reviewProgress';

// PGN Termination can also be arbitrary text entered by the player.
function terminationLabel(reason: string): string {
  switch (reason.toLowerCase()) {
    case 'time forfeit': return tr('boardView.reviewApp.timeForfeit');
    case 'resignation': return tr('boardView.reviewApp.resignation');
    case 'checkmate': return tr('boardView.reviewApp.checkmate');
    case 'stalemate': return tr('boardView.reviewApp.stalemate');
    default: return reason;
  }
}

const SHELL = `
<div class="app" id="appRoot" data-state="pending">
  <header class="topbar" id="topbar"></header>
  <div class="state-panel" id="statePanel" role="region" ${label('boardView.reviewApp.gameStatus', 'aria-label')}></div>
  <div class="stage" id="stage">
    <section class="board-col" ${label('boardView.reviewApp.board', 'aria-label')}>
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
    <aside class="pinned-col" id="pinnedBoard" ${label('boardView.reviewApp.pinnedComparisonBoard', 'aria-label')} hidden></aside>
    <aside class="rail" ${label('nav.review', 'aria-label')}>
      <div id="openingHeader"></div>
      <div id="openingExplorer"></div>
      <div class="session-host" id="sessionBar"></div>
      <section class="guide-host" id="guideBar"></section>
      <div class="review-tools-bar" id="reviewTools"></div>
      <div class="coach" id="coach"></div>
      <div class="review-drawer" id="reviewDrawer"></div>
      <div class="coach-chat-host" id="coachChat"></div>
      <div class="summary" id="summary"></div>
      <div class="moves" id="moves"></div>
      <div class="mstrip" id="mstrip"></div>
      <div class="controls" id="controls"></div>
    </aside>
  </div>
  <div class="analysis-pending-host" id="analysisPending"></div>
  <dialog class="review-bookmarks" id="reviewBookmarks" aria-labelledby="bookmarkTitle"></dialog>
  <dialog class="export-pgn" id="exportPgn" aria-labelledby="exportPgnTitle"></dialog>
  <dialog class="export-pgn share-image" id="shareImage" aria-labelledby="shareTitle"></dialog>
  <div class="settings-host" id="settings"></div>
  <div class="toast" id="toast" role="status" aria-live="polite"></div>
</div>`;

export interface ReviewNav {
  go(route: Route): void;
  /** A replay without spoilers was revealed or left. */
  replayShown?(): void;
  /** The open game was closed (the Review tab goes away). */
  closed?(): void;
  /** A game's saved owner side changed (reload Library and Insights). */
  ownershipChanged?(): void;
}

/** A move or new bundle batched with progress still needs the full render.
 * Status and target changes also affect the guide, summary and grade explanations. */
function onlyReviewIndicators(s: AppState, prev: AppState): boolean {
  if (s.analysis?.status !== prev.analysis?.status || s.analysis?.target !== prev.analysis?.target) return false;
  if (
    s.continuous?.phase !== prev.continuous?.phase ||
    s.continuous?.gameId !== prev.continuous?.gameId ||
    s.continuous?.targetDepth !== prev.continuous?.targetDepth ||
    s.continuous?.targetMs !== prev.continuous?.targetMs
  ) return false;
  for (const key of Object.keys(s) as (keyof AppState)[]) {
    if (s[key] === prev[key]) continue;
    if (
      key !== 'analysis' &&
      key !== 'continuous' &&
      key !== 'analysisQueue' &&
      key !== 'pending' &&
      key !== 'toast' &&
      key !== 'hover'
    ) return false;
  }
  return true;
}

/** The game review: summary and step-through, live while the engine refines the analysis. */
export class ReviewApp {
  readonly store: Store;
  readonly ctl: Controller;
  private toast!: HTMLElement;
  private root!: HTMLElement;
  private board!: BoardView;
  private evalbar!: EvalBar;
  private bars!: PlayerBars;
  private graph!: EvalGraph;
  private strip!: ClockStrip;
  private moveList!: MoveList;
  private moveStrip!: MoveStrip;
  private coach!: CoachCard;
  private guide!: GuideBar;
  private coachChat!: CoachChatDrawer;
  /** The conversation has the move list's room. */
  private coachTalking = false;
  private settingsOpener: HTMLElement | null = null;
  private settingsWasOpen = false;
  private summary!: SummaryView;
  private openingHeader!: OpeningHeader;
  private openingExplorer!: OpeningExplorer;
  private exploreOpenings = new Map<string, Opening | null>();
  private exploreOpeningKey = '';
  private pinnedBoard!: PinnedBoardView;
  private exportDialog!: ExportPgnDialog;
  private lastTop = '';
  private lastPanel = '';
  private lastPendingBar = '';
  private lastTools = '';
  private lastDrawer = '';
  private bookmarks!: ReviewBookmarks;
  private lastControls = '';
  private lastSettingsKey = '';
  private lastBoardSize = 0;
  private active = false;
  private infinite = false;
  private readonly live = new LiveSearch();
  private resizeObserver: ResizeObserver | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly source: AppSource,
    live: LiveModel,
    private readonly nav: ReviewNav,
  ) {
    this.store = new Store(initialState(host.clientWidth || window.innerWidth, host.clientHeight || window.innerHeight));
    this.ctl = new Controller(this.store, source, live, () => this.nav.ownershipChanged?.());
    if (source.listReviewBookmarks && source.saveReviewBookmarks) {
      const store = {
        list: () => source.listReviewBookmarks!(),
        save: (items: ReviewBookmark[]) => source.saveReviewBookmarks!(items),
      };
      void connectReviewBookmarks(store, (error) => {
        console.warn('Saved positions: archive unavailable', error);
        this.ctl.toast(tr('boardView.reviewApp.couldNotSavePositionsToThe'));
      });
    }
    if (source.listDecisionJournal && source.saveDecisionEntry && source.deleteDecisionEntry) {
      const journalStore = {
        list: (gameId?: string) => source.listDecisionJournal!(gameId),
        save: (entry: DecisionEntry) => source.saveDecisionEntry!(entry),
        remove: (id: string) => source.deleteDecisionEntry!(id),
      };
      void connectDecisionJournal(journalStore, (error) => {
        console.warn('Decision journal: archive unavailable', error);
      });
    }
    if (source.getReviewProgress && source.listReviewProgress && source.saveReviewProgress && source.resetReviewProgress) {
      const progressStore = {
        get: (gameId: string) => source.getReviewProgress!(gameId),
        list: () => source.listReviewProgress!(),
        save: (progress: ReviewProgress) => source.saveReviewProgress!(progress),
        reset: (gameId: string) => source.resetReviewProgress!(gameId),
      };
      void connectReviewProgress(progressStore, (error) => {
        console.warn('Review progress: archive unavailable', error);
      });
    }
  }

  /** Build the DOM. Games are opened with `open`. */
  start(): void {
    this.host.innerHTML = SHELL;
    this.root = this.$('appRoot');
    // Other screens show messages too, while this one is hidden.
    this.toast = this.$('toast');
    document.body.append(this.toast);
    const ctl = this.ctl;
    // The platform loads its voices late; rebuild an open settings drawer when they arrive.
    ctl.voice.onVoicesChanged(() => this.renderSettings(this.store.state));
    this.board = new BoardView(this.$('board'), ctl);
    this.evalbar = new EvalBar(this.$('evalbar'));
    this.bars = new PlayerBars(this.$('pbarTop'), this.$('pbarBottom'));
    // The hidden graph is a blank panel: a stray click on it must not jump into the game.
    this.graph = new EvalGraph(this.$('graph'), { onPick: (ply) => { if (!isReplayHidden(this.store.state)) ctl.goto(ply); } });
    this.strip = new ClockStrip(this.$('strip'), { onPick: (ply) => ctl.goto(ply) });
    this.moveList = new MoveList(this.$('moves'));
    this.moveStrip = new MoveStrip(this.$('mstrip'));
    this.coach = new CoachCard(this.$('coach'));
    this.guide = new GuideBar(this.$('guideBar'), () => this.$('controls').querySelector<HTMLElement>('.btn-primary')?.focus());
    this.coachChat = new CoachChatDrawer(
      this.$('coachChat'),
      {
        toggle: (open) => this.ctl.toggleCoachChat(open),
        ask: (question, model) => void this.ctl.askCoach(question, model),
        tell: (reply) => this.ctl.tellCoach(reply),
        clear: () => this.ctl.clearCoachChat(),
        playLine: (fen, line, label) => this.ctl.playCoachLine(fen, line, label),
        goTo: (about) => this.ctl.goToCoachTopic(about),
        act: (action) => {
          if (action.kind === 'retry') this.ctl.practiceMove(action.ply);
          else if (action.kind === 'train') void this.ctl.addToTraining(action.ply);
          else if (action.kind === 'goto') this.ctl.goto(action.ply);
        },
      },
      { scope: 'position', box: 'review', placeholder: () => tr('boardView.reviewApp.askAboutThisMoveOrThe') },
    );
    this.summary = new SummaryView(this.$('summary'), ctl);
    this.bookmarks = new ReviewBookmarks(
      this.$('reviewBookmarks') as HTMLDialogElement,
      (item) => {
        if (this.store.state.bundle?.game.id === item.gameId) ctl.startReview(null, item.ply);
        else this.nav.go({ name: 'review', gameId: item.gameId, ply: item.ply });
      },
      (item, branch, nodeId) => {
        if (this.store.state.bundle?.game.id === item.gameId) ctl.loadSavedBranch(item, branch, nodeId);
        else this.nav.go({ name: 'review', gameId: item.gameId, ply: item.ply });
      },
    );
    this.pinnedBoard = new PinnedBoardView(this.$('pinnedBoard'));
    this.exportDialog = new ExportPgnDialog(
      this.$('exportPgn') as HTMLDialogElement,
      this.source,
      () => this.ctl.openExportPgn(false),
      (msg) => this.store.set({ toast: msg }),
      () => this.store.state.settings,
    );
    this.openingHeader = new OpeningHeader(this.$('openingHeader'));
    this.openingExplorer = new OpeningExplorer(
      this.$('openingExplorer'), this.source,
      (token) => this.ctl.updateSettings({ lichess_explorer_token: token }),
      (fen, data) => void this.ctl.loadTrickySamples({ fen, data }),
    );

    this.bindEvents();
    this.store.subscribe((s, prev) => this.render(s, prev));
    const rewriter = new NoteRewriter(this.store, this.source);
    this.store.subscribe((s) => rewriter.follow(this.active ? s : null));
    this.ctl.expectRewrite = (key) => (this.active ? rewriter.expect(key) : null);
    bindLabels(this.host, () => this.render(this.store.state));
    this.resizeObserver = new ResizeObserver(() => this.onResize());
    this.resizeObserver.observe(this.host);
    this.onResize();
    this.render(this.store.state);
  }

  /** Called by the shell when the Review route becomes (in)active. */
  setActive(active: boolean): void {
    this.active = active;
    this.ctl.setReviewActive(active);
    if (active) {
      this.onResize();
      requestAnimationFrame(() => this.board?.redraw());
    } else {
      this.infinite = false;
      this.live.stop();
      this.bookmarks?.dialog.close();
      this.exportDialog?.dialog.close();
      this.coach?.closeMenus();
      this.ctl.stopAll();
    }
  }

  /**
   * Open a game; with `ply` the step-through opens on that move (a link to a violation or key move).
   * With `spoilerFree` it opens as a replay without spoilers; one already under way carries on.
   */
  open(id: string, ply?: number, spoilerFree = false): void {
    const s = this.store.state;
    const hide = spoilerFree && !isReplayHidden(s);
    if (s.gameId === id && (s.bundle || (s.pending && !hide))) {
      if (hide) this.ctl.startSpoilerFree();
      if (ply != null) this.ctl.openAt(ply);
      // Practice may have imported or replaced a repertoire while this tab was hidden.
      const bundle = this.store.state.bundle;
      if (bundle && hasEngineAnalysis(bundle)) void this.ctl.refresh();
      return;
    }
    void this.ctl.loadGame(id, ply ?? null, spoilerFree);
  }

  /** Close the open game; the shell hides the Review tab and leaves the review screen. */
  close(): void {
    this.bookmarks?.dialog.close();
    this.exportDialog?.dialog.close();
    this.ctl.closeGame();
    this.lastBoardSize = 0;
    this.nav.closed?.();
  }

  get openGameId(): string {
    return this.store.state.gameId;
  }

  /** The open game is being replayed without spoilers and has not been revealed. */
  get replayHidden(): boolean {
    return isReplayHidden(this.store.state);
  }

  private $(id: string): HTMLElement {
    return this.host.querySelector<HTMLElement>(`#${id}`) as HTMLElement;
  }

  private onResize(): void {
    const w = this.host.clientWidth;
    const h = this.host.clientHeight;
    if (w < 10 || h < 10) return;
    const prev = this.store.state.layout;
    const wantPinned = !!this.store.state.pinnedBoard;
    if (prev.width === w && prev.height === h && (prev.pinnedBoard > 0) === wantPinned) return;
    this.store.set({ layout: this.layoutFor(this.store.state, w, h, wantPinned) });
  }

  private layoutFor(s: AppState, width: number, height: number, pinned: boolean): LayoutMetrics {
    return computeLayout(width, height, pinned, s.settings.review_layout !== 'classic', parseFloat(getComputedStyle(document.documentElement).fontSize) / 16 || 1);
  }

  /* ----------------------------------------------------------------- render */

  private render(s: AppState, prev?: AppState): void {
    if (prev && s.bundle && onlyReviewIndicators(s, prev)) {
      if (s.analysis !== prev.analysis || s.continuous !== prev.continuous) this.renderTop(s);
      if (s.pending !== prev.pending || s.analysisQueue !== prev.analysisQueue) this.renderPendingBar(s);
      if (s.toast !== prev.toast) this.renderToast(s);
      if (s.hover !== prev.hover) this.board.update(s);
      return;
    }
    document.documentElement.dataset['theme'] = s.settings.theme;
    applyBoardSettings(s.settings);
    const root = this.root;
    const L = s.layout;
    const wantPinned = !!s.pinnedBoard && s.screen === 'review';
    if (L.width > 10 && L.height > 10) {
      // A board was pinned or unpinned, or the review layout setting changed.
      const layout = this.layoutFor(s, L.width, L.height, wantPinned);
      if (wantPinned !== (L.pinnedBoard > 0) || layout.moves !== L.moves) {
        this.store.set({ layout });
        return;
      }
    }
    const spoilerHidden = isSpoilerHidden(s);
    root.dataset['layout'] = L.mode;
    root.dataset['tall'] = L.tall ? 'yes' : 'no';
    root.dataset['movesCol'] = L.moves ? 'yes' : 'no';
    root.dataset['tight'] = L.tight && s.screen === 'review' ? 'yes' : 'no';
    root.dataset['screen'] = s.screen;
    root.dataset['mode'] = s.playout ? 'playout' : s.compare ? 'compare' : s.threat ? 'threat' : s.whyNot ? 'whynot' : s.explore ? 'explore' : s.retry ? 'retry' : spoilerHidden ? 'spoiler' : 'review';
    root.dataset['pinned'] = wantPinned ? 'yes' : 'no';
    root.dataset['spoiler'] = spoilerHidden ? 'yes' : 'no';
    root.dataset['state'] = s.bundle ? 'ready' : s.pending ? 'pending' : s.loadError ? 'error' : 'pending';
    root.dataset['clock'] = s.bundle && s.bundle.game.time_control.initial_ms > 0 ? 'yes' : 'no';
    const st = root.style;
    st.setProperty('--board', `${L.board}px`);
    st.setProperty('--pinned-board', `${L.pinnedBoard}px`);
    st.setProperty('--rail', `${L.rail}px`);
    st.setProperty('--moves-w', `${L.moves}px`);
    st.setProperty('--coach-h', `${L.coach}px`);
    st.setProperty('--graph-h', `${L.graph}px`);
    st.setProperty('--strip-h', `${L.strip}px`);
    st.setProperty('--eb-w', `${L.evalBar}px`);
    const eb =
      s.settings.eval_bar_location === 'auto' ? (L.mode === 'rail' ? 'right' : 'left') : s.settings.eval_bar_location;
    this.$('boardwrap').dataset['eb'] = eb;
    root.dataset['eb'] = eb;

    if (!s.explore || s.screen !== 'review' || spoilerHidden) this.infinite = false;
    this.live.follow(this.source, this.active && this.infinite ? s.explore?.fen ?? null : null, () => {
      this.renderTop(this.store.state);
      this.updateEvalBar(this.store.state);
      this.updateLiveLines(this.store.state);
    });
    this.renderTop(s);
    this.renderPanel(s);
    this.renderPendingBar(s);
    this.renderToast(s);
    if (s.bundle) {
      const explorerOpen = s.screen === 'review' && !s.guess && !s.variation && s.expanded['openingExplorer'] === true;
      this.syncOpeningHeader(s, explorerOpen);
      this.openingExplorer.update({
        fen: s.explore?.fen ?? fenAtPly(s, s.ply),
        gameId: s.bundle.game.id,
        open: explorerOpen,
        tokenSaved: !!s.settings.lichess_explorer_token?.trim(),
      });
    } else {
      this.exploreOpeningKey = '';
      this.openingHeader.clear();
      this.openingExplorer.update({ fen: '', open: false, tokenSaved: false });
    }
    if (!s.bundle) return;

    this.board.update(s);
    if (L.board !== this.lastBoardSize) {
      this.lastBoardSize = L.board;
      requestAnimationFrame(() => this.board.redraw());
    }
    this.updateEvalBar(s);
    this.bars.update(s);
    this.graph.update(s);
    this.strip.update(s);
    const canAsk = !!this.source.coachChat && coachMayAnswer(s);
    this.guide.update(s, canAsk && coachAiConfigured(s.settings));
    // One conversation: in the coach's card during the review, under the coach's line on the summary.
    this.coachChat.update(currentTalk(s), s.settings, canAsk, { ...reviewCoachView(s, !!this.source.addTrainingPuzzle), canSetUp: !!this.source.coachChat });
    const together = coachTogether(s.settings);
    const inCard = s.screen === 'review' && together;
    if (!together) this.coachChat.home();
    else if (s.screen === 'summary') this.summary.adopt(this.coachChat.root);
    if (s.screen === 'review') this.coach.update(s, !!this.source.analysePosition, !!this.source.reviewCloudEval, !!this.source.addTrainingPuzzle, inCard ? this.coachChat : null);
    else this.summary.update(s);
    this.updateLiveLines(s);
    this.coachChat.settle();
    // After the guide and the coach: the list scrolls to the current move in the height they leave.
    if (L.mode === 'rail') this.moveList.update(s);
    else this.moveStrip.update(s);
    const talking = inCard && !this.coachChat.root.hidden && this.coachChat.root.classList.contains('is-talking');
    if (this.coachTalking && !talking) (L.mode === 'rail' ? this.moveList : this.moveStrip).reveal();
    this.coachTalking = talking;

    this.pinnedBoard.update(s);
    this.renderTools(s);
    this.renderSessionBar(s);
    this.renderDrawer(s);
    if (s.exportOpen && !this.exportDialog.dialog.open) this.exportDialog.open(s.bundle);
    else if (!s.exportOpen && this.exportDialog.dialog.open) this.exportDialog.dialog.close();

    const controls = renderControls(s);
    if (controls !== this.lastControls) {
      this.lastControls = controls;
      this.$('controls').innerHTML = controls;
    }
    this.renderSettings(s);
  }

  private syncOpeningHeader(s: AppState, explorerOpen: boolean): void {
    const bundle = s.bundle;
    if (!bundle) return;
    if (!s.explore) {
      this.exploreOpeningKey = '';
      this.openingHeader.update({
        history: bundle.openings,
        ply: s.ply,
        explorerOpen,
        origin: bundle.game.origin ?? null,
      });
      return;
    }
    const branchFens = s.explore.history.slice(1).map((step) => step.fen);
    const missing = [...new Set(branchFens.filter((fen) => !this.exploreOpenings.has(fen)))];
    if (missing.length && this.source.lookupOpenings) {
      const key = missing.join('\n');
      if (this.exploreOpeningKey !== key) {
        this.exploreOpeningKey = key;
        void this.source.lookupOpenings(missing).then((results) => {
          for (let i = 0; i < missing.length; i += 1) {
            this.exploreOpenings.set(missing[i]!, results[i] ?? null);
          }
          if (this.exploreOpeningKey === key) this.exploreOpeningKey = '';
          const cur = this.store.state;
          if (cur.bundle && cur.explore) {
            const open = cur.screen === 'review' && !cur.guess && !cur.variation && cur.expanded['openingExplorer'] === true;
            this.syncOpeningHeader(cur, open);
          }
        }).catch(() => {
          if (this.exploreOpeningKey === key) this.exploreOpeningKey = '';
        });
      }
    }
    const prefix = Array.from({ length: s.explore.from + 1 }, (_, i) => bundle.openings?.[i] ?? null);
    const branch = branchFens.map((fen) => this.exploreOpenings.get(fen) ?? null);
    const history = [...prefix, ...branch];
    this.openingHeader.update({
      history,
      ply: history.length - 1,
      explorerOpen,
      origin: bundle.game.origin ?? null,
    });
  }

  private renderTools(s: AppState): void {
    const host = this.$('reviewTools');
    if (!s.bundle || s.screen !== 'review') {
      if (this.lastTools) {
        this.lastTools = '';
        host.innerHTML = '';
      }
      return;
    }
    const html = renderReviewTools(s);
    if (html !== this.lastTools) {
      this.lastTools = html;
      host.innerHTML = html;
    }
  }

  private lastSessionBar = '';

  private renderSessionBar(s: AppState): void {
    const html = s.bundle ? renderSessionBar(s) : '';
    if (html === this.lastSessionBar) return;
    this.lastSessionBar = html;
    this.$('sessionBar').innerHTML = html;
  }

  private shareDialog: ShareImageDialog | null = null;

  /** "Share as image": the current move as a PNG card (ui/shareImage.ts). */
  private openShare(): void {
    const s = this.store.state;
    if (!s.bundle) return;
    const model = shareCardModel(s.bundle, s.ply, s.settings);
    if (!model) return;
    this.shareDialog ??= new ShareImageDialog(this.$('shareImage') as HTMLDialogElement, () => {});
    void this.shareDialog.open(model);
  }

  /** Open a stop of the running session (its game, at its move). */
  private goToStop(stop: { gameId: string; ply: number } | null): void {
    if (stop) this.nav.go({ name: 'review', gameId: stop.gameId, ply: stop.ply });
  }

  private renderDrawer(s: AppState): void {
    const host = this.$('reviewDrawer');
    if (!s.bundle || s.screen !== 'review') {
      if (this.lastDrawer) {
        this.lastDrawer = '';
        host.innerHTML = '';
      }
      return;
    }
    const html = isJournalBlind(s)
      ? renderDecisionJournalPanel(s)
      : isSpoilerHidden(s)
        ? ''
        : [
            renderDecisionJournalPanel(s),
            renderComparePanel(s),
            renderThreatPanel(s),
            renderWhyNotPanel(s),
            renderPlayoutPanel(s),
            renderSpoilerRevealPanel(s),
            renderTablebasePanel(s),
            renderFindInGamesPanel(s),
            renderSessionSetupPanel(s),
          ].join('');
    if (html !== this.lastDrawer) {
      this.lastDrawer = html;
      host.innerHTML = html;
    }
  }

  private renderToast(s: AppState): void {
    // A modal covers the body and makes its live regions inert.
    const modal = s.toast && document.activeElement?.closest('dialog:modal');
    const host = modal || document.body;
    if (this.toast.parentElement !== host) host.append(this.toast);
    this.toast.textContent = s.toast ?? '';
    this.toast.classList.toggle('is-visible', !!s.toast);
  }

  private renderPanel(s: AppState): void {
    const html = s.bundle ? '' : s.pending ? renderPending(s.pending) : s.loadError ? renderLoadError(s.loadError) : '';
    if (html === this.lastPanel) return;
    this.lastPanel = html;
    this.$('statePanel').innerHTML = html;
  }

  private renderPendingBar(s: AppState): void {
    const html = renderAnalysisPending(s);
    if (html === this.lastPendingBar) return;
    this.lastPendingBar = html;
    this.$('analysisPending').innerHTML = html;
  }

  /** While the search without a limit runs, the two engine lines follow it. */
  private updateLiveLines(s: AppState): void {
    const evaluation = this.infinite ? this.live.evaluation : null;
    const list = this.host.querySelector('#coach .vd-lines');
    if (!list || !evaluation || evaluation.fen !== s.explore?.fen || evaluation.depth < (variationEvaluation(s)?.depth ?? 0)) return;
    const html = variationLinesHtml(evaluation.fen, evaluation);
    if (list.innerHTML !== html) list.innerHTML = html;
  }

  private updateEvalBar(s: AppState): void {
    const evaluation = this.live.evaluation;
    // Keep the live score separate from the saved branch grade and history.
    this.evalbar.update(evaluation && s.explore?.fen === evaluation.fen
      ? { ...s, explore: { ...s.explore, evaluation, feedback: null } }
      : s);
  }

  private analysisChip(s: AppState, sum: AnalysisSummary | null): string {
    if (s.explore && s.screen === 'review' && this.source.analyseInfinite) {
      const ev = this.infinite ? this.live.evaluation : s.explore.evaluation;
      const best = ev?.lines[0];
      const score = best ? formatScore(toWhitePov(best.score, s.explore.fen.split(' ')[1] === 'w' ? 'w' : 'b')) : '';
      const depth = ev?.depth ? tr('boardView.reviewApp.depth', { value: ev.depth }) : this.live.running ? tr('boardView.reviewApp.searching') : this.infinite ? tr('boardView.reviewApp.finished') : '';
      const status = this.live.error ? tr('boardView.reviewApp.engineUnavailable') : [score, depth].filter(Boolean).join(' · ');
      return `<span class="an-chip" title="${escapeHtml(this.live.error || tr('boardView.reviewApp.localAnalysisOfTheCurrentPosition'))}">
        <span>${escapeHtml(status)}</span>
        <button class="an-deepen" data-action="toggleInfinite" aria-pressed="${this.infinite}">${this.infinite ? tr('insights.stop') : tr('boardView.reviewApp.infinite')}</button>
      </span>`;
    }
    const preview = visiblePreview(s);
    if (s.guess) return '';
    if (preview) {
      return `<span class="an-chip"><span class="an-source is-active">${preview.label}</span><span>${tr('boardView.reviewApp.depth', { value: preview.evaluation.depth })}</span><button class="an-deepen" data-action="previewLine">${icons.play(12)}<span>${tr('boardView.reviewApp.showLine')}</span></button></span>`;
    }
    if (!s.bundle || !sum?.text) return '';
    const marker = cloudMarkerAt(s.bundle.positions, s.ply);
    const cloud = `<span class="an-source${marker.active ? ' is-active' : ''}" title="${escapeHtml(marker.title)}" aria-hidden="${!marker.active}">${escapeHtml(marker.label)}</span>`;
    const stop = sum.busy && !sum.continuousBusy
      ? `<button class="an-stop" data-action="cancelAnalysis" aria-label="${tr('boardView.reviewApp.stopTheAnalysis')}" title="${tr('boardView.reviewApp.stopTheAnalysis')}">${icons.close(12)}</button>`
      : sum.resumable
        ? `<button class="an-stop" data-action="recompute" aria-label="${tr('boardView.reviewApp.continueTheAnalysis')}" title="${tr('boardView.reviewApp.continueTheAnalysis')}">${icons.play(11)}</button>`
        : '';
    const options = sum.deepenTo != null ? this.deepenOptions(s) : [];
    const targets = formatDeepenTargets(options);
    const timeMode = isTimeMode(s.settings);
    const deepenAria = timeMode
      ? tr('timedAnalysis.deepenTooltipTime', { value: targets })
      : tr('boardView.reviewApp.deepenTheAnalysisToDepth', { value: targets });
    const deepenTitle = timeMode
      ? tr('timedAnalysis.deepenTooltipTime', { value: targets })
      : tr('boardView.reviewApp.runTheEngineDeeperToDepth', { value: targets });
    const deepen =
      options.length > 0
        ? `<button class="an-deepen" data-action="deepen"${options.length > 1 ? ' aria-haspopup="menu" aria-expanded="false"' : ''} aria-label="${escapeHtml(deepenAria)}" title="${escapeHtml(deepenTitle)}">${options.length > 1 ? '' : icons.chevronUp(12)}<span>${tr('boardView.reviewApp.deepen')}${options.length > 1 ? '' : `<span class="an-deepen-to"> ${tr('boardView.reviewApp.to', { value: targets })}</span>`}</span>${options.length > 1 ? icons.chevronDown(12) : ''}</button>`
        : '';
    const infOn = s.settings.infinite_review === true;
    const activeCont = s.continuous?.gameId === s.gameId ? s.continuous : null;
    const infRunning = infOn && activeCont?.phase === 'running';
    const infMax = infOn && activeCont?.phase === 'max_reached';
    const infTitle = infMax
      ? tr('continuous.toggleMaxTitle', { depth: activeCont?.currentDepth ?? s.bundle.analysis.depth })
      : infOn
        ? tr('continuous.toggleOnTitle')
        : tr('continuous.toggleOffTitle');
    const infBtn = this.source.setReviewGame
      ? `<button class="an-inf${infOn ? ' is-on' : ''}${infRunning ? ' is-running' : ''}" data-action="toggleContinuous" aria-pressed="${infOn}" aria-label="${escapeHtml(tr('continuous.toggleLabel'))}" title="${escapeHtml(infTitle)}">${icons.infinity(13)}</button>`
      : '';
    return `<span class="an-chip is-${sum.tone}" role="status" aria-live="polite" title="${tr('boardView.reviewApp.engineDepthReachedForThisReview')}">${sum.busy ? `<i class="an-spin" aria-hidden="true"></i>` : '<i class="an-dot" aria-hidden="true"></i>'}${cloud}<span class="an-text"></span>${deepen}${infBtn}${sum.busy ? `<i class="an-prog" aria-hidden="true"></i>` : ''}${stop}</span>`;
  }

  private deepenOptions(s: AppState): DeepenChoice[] {
    return deepenChoices(s.bundle?.analysis?.depth, s.bundle?.analysis?.search_ms, s.settings);
  }

  private renderTop(s: AppState): void {
    const g = s.bundle?.game ?? s.pending?.game ?? null;
    const review = s.screen === 'review' && !!s.bundle;
    const spoiler = isSpoilerHidden(s);
    // Back from a hidden replay leads to the library: the summary would tell the result.
    const toSummary = review && !isReplayHidden(s);
    const graded = !spoiler && s.bundle && hasEngineAnalysis(s.bundle) ? s.bundle.analysis : null;
    const activeCont = s.continuous?.gameId === s.gameId ? s.continuous : null;
    const sum = graded ? analysisSummary(
      s.analysis,
      graded,
      targetDepth('maximum', s.settings.engine_depths),
      targetDepth(s.settings.analysis_depth, s.settings.engine_depths),
      s.settings,
      activeCont,
      s.settings.analysis_depth,
    ) : null;
    const acc = graded && review && !s.explore ? accuracyFor(s) : null;
    const tc = g?.time_control;
    const tcText = tc ? [describeTimeControl(tc) || tc.raw, speedLabel(tc.speed)].filter(Boolean).join(' ') : '';
    const resText = spoiler ? tr('boardView.reviewApp.spoilerFree') : (g?.termination && g.result !== '*' ? `${g.result} ${terminationLabel(g.termination)}` : (g?.result ?? ''));
    const sub = g ? [tcText, resText].filter(Boolean).join(' \u00b7 ') : '';
    const adjusted = (c: 'white' | 'black') => {
      const a = acc?.adjusted?.[c].overall;
      const o = acc?.report[c].overall;
      return a != null && o != null && Math.abs(a - o) >= 0.05 ? ` → ${fmtAcc(a)}` : '';
    };
    const adj = (c: 'white' | 'black') => {
      return adjusted(c) ? `<small class="acc-adj-chip" title="${tr('boardView.reviewApp.adjustedAfterYourRetriedMoves')}">${adjusted(c).trim()}</small>` : '';
    };
    const accChip = acc
      ? `<button class="acc-chip" data-action="backSummary" title="${escapeHtml(tr('boardView.reviewApp.accuracyOpenTheSummary', { value: s.settings.accuracy_method === 'lichess' ? tr('insights.lichessFormula') : tr('insights.chessComStyleEstimate') }))}" aria-label="${tr('boardView.reviewApp.accuracyWhiteBlack', { value: fmtAcc(acc.report.white.overall) + adjusted('white'), value2: fmtAcc(acc.report.black.overall) + adjusted('black') })}"><i class="pl-colour is-white"></i><b>${fmtAcc(acc.report.white.overall)}</b> ${adj('white')} <i class="pl-colour is-black"></i><b>${fmtAcc(acc.report.black.overall)}</b> ${adj('black')}</button>`
      : '';
    const html = `
      <div class="tb-left">
        ${toSummary
          ? `<button class="icon-btn" data-action="backSummary" aria-label="${tr('boardView.reviewApp.backToTheSummary')}" title="${tr('boardView.reviewApp.summary')}">${icons.back(20)}</button>`
          : `<button class="icon-btn" data-action="openLibrary" aria-label="${tr('boardView.reviewApp.backToTheLibrary')}" title="${tr('nav.library')}">${icons.back(20)}</button>`}
        <div class="tb-game">
          <span class="tb-title">${g ? `${escapeHtml(g.white.name)} <span class="vs">${tr('boardView.reviewApp.vs')}</span> ${escapeHtml(g.black.name)}` : s.loadError ? tr('boardView.reviewApp.gameUnavailable') : tr('boardView.reviewApp.openingTheGame')}</span>
          <span class="tb-sub">${escapeHtml(sub)}</span>
        </div>
      </div>
      <div class="tb-mid">${accChip}${spoiler ? '' : this.analysisChip(s, sum)}</div>
      <div class="tb-right">
        <div class="tb-secondary">
        ${review ? `<button class="icon-btn${s.pinnedBoard ? ' is-on' : ''}" data-action="${s.pinnedBoard ? 'unpinBoard' : 'pinBoard'}" aria-pressed="${!!s.pinnedBoard}" aria-label="${s.pinnedBoard ? tr('boardView.reviewApp.unpinComparisonBoard') : tr('boardView.reviewApp.pinComparisonBoard')}" title="${s.pinnedBoard ? tr('boardView.reviewApp.unpinBoard') : tr('boardView.reviewApp.pinBoard')}">${icons.pin(20)}</button>` : ''}
        <button class="icon-btn${s.spoilerFree ? ' is-on' : ''}" data-action="${spoiler ? 'revealSpoilerFree' : 'startSpoilerFree'}" aria-pressed="${!!s.spoilerFree}" aria-label="${spoiler ? tr('boardView.reviewApp.revealGame') : tr('summary.replayWithoutSpoilers')}" title="${spoiler ? tr('boardView.reviewApp.revealGame') : tr('summary.replayWithoutSpoilers')}"${s.bundle ? '' : ' disabled'}>${icons.eyeOff(20)}</button>
        <button class="icon-btn" data-action="openExportPgn" aria-label="${tr('summary.exportAnnotatedPGN')}" title="${tr('summary.exportAnnotatedPGN')}"${s.bundle && !spoiler ? '' : ' disabled'}>${icons.download(20)}</button>
        <button class="icon-btn${s.settings.voice ? ' is-on' : ''}" data-action="voice" aria-pressed="${s.settings.voice}" aria-label="${tr('voiceSettings.readAloud')}" title="${tr('boardView.reviewApp.readTheCoachAloud')}">${s.settings.voice ? icons.speaker(20) : icons.speakerOff(20)}</button>
        <button class="icon-btn" data-action="openBookmarks" aria-label="${tr('boardView.reviewApp.savedPositions')}" title="${tr('boardView.reviewApp.savedPositions')}"${s.bundle ? '' : ' disabled'}>${icons.star(20)}</button>
        <button class="icon-btn" data-action="openAnalysis" aria-label="${tr('boardView.reviewApp.openThisPositionInTheAnalysis')}" title="${tr('boardView.reviewApp.openInAnalysisBoard')}"${s.bundle && !spoiler ? '' : ' disabled'}>${icons.analysis(20)}</button>
        </div>
        ${this.topMenu(s, review, spoiler)}
        <button class="icon-btn" data-action="openSettings" aria-label="${tr('settings.reviewSettings')}" title="${tr('settings.reviewSettings')}">${icons.gear(20)}</button>
        <button class="icon-btn tb-close" data-action="closeGame" aria-label="${tr('boardView.reviewApp.closeThisGame')}" title="${tr('boardView.reviewApp.closeThisGame')}">${icons.close(18)}</button>
      </div>`;
    const top = this.$('topbar');
    if (html !== this.lastTop) {
      this.lastTop = html;
      top.innerHTML = html;
    }
    // Keep focus on the controls and the live region mounted between engine ticks.
    if (!sum) return;
    const text = top.querySelector('.an-text');
    if (text && text.textContent !== sum.text) text.textContent = sum.text;
    const live = s.analysis;
    if (sum.busy && sum.continuousBusy && activeCont) {
      const pct = activeCont.index != null && activeCont.total > 0
        ? Math.round(((activeCont.index + 1) / activeCont.total) * 100)
        : 0;
      top.querySelector<HTMLElement>('.an-prog')?.style.setProperty('--p', `${pct}%`);
    } else if (sum.busy && live) {
      const pct = live.index != null && live.total > 0 ? Math.round(((live.index + 1) / live.total) * 100) : 0;
      top.querySelector<HTMLElement>('.an-prog')?.style.setProperty('--p', `${pct}%`);
    }
  }

  /** Narrow windows: the secondary top-bar icons fold into one menu (CSS picks which is shown). */
  private topMenu(s: AppState, review: boolean, spoiler: boolean): string {
    const item = (action: string, icon: string, label: string, pressed: boolean | null, disabled = false) => {
      const roleAttrs = pressed === null ? 'role="menuitem"' : `role="menuitemcheckbox" aria-checked="${pressed}"`;
      return `<button class="tm-item" ${roleAttrs} data-action="${action}"${disabled ? ' disabled' : ''}><span class="tm-ico">${icon}</span><span class="tm-text"><span class="tm-label">${escapeHtml(label)}</span></span></button>`;
    };
    const items = [
      review ? item(s.pinnedBoard ? 'unpinBoard' : 'pinBoard', icons.pin(16), s.pinnedBoard ? tr('boardView.reviewApp.unpinBoard') : tr('boardView.reviewApp.pinBoard'), !!s.pinnedBoard) : '',
      item(spoiler ? 'revealSpoilerFree' : 'startSpoilerFree', icons.eyeOff(16), spoiler ? tr('boardView.reviewApp.revealGame') : tr('summary.replayWithoutSpoilers'), !!s.spoilerFree, !s.bundle),
      item('openExportPgn', icons.download(16), tr('summary.exportAnnotatedPGN'), null, !s.bundle || spoiler),
      item('voice', s.settings.voice ? icons.speaker(16) : icons.speakerOff(16), tr('boardView.reviewApp.readTheCoachAloud'), s.settings.voice),
      item('openBookmarks', icons.star(16), tr('boardView.reviewApp.savedPositions'), null, !s.bundle),
      item('openAnalysis', icons.analysis(16), tr('boardView.reviewApp.openInAnalysisBoard'), null, !s.bundle || spoiler),
    ].join('');
    return `<details class="tools-more tb-more"><summary class="icon-btn" aria-label="${tr('coach.more')}" title="${tr('coach.more')}">${icons.more(20)}</summary><div class="tm-menu" role="menu">${items}</div></details>`;
  }

  private renderSettings(s: AppState): void {
    const host = this.$('settings');
    const opening = !this.settingsWasOpen && s.settingsOpen;
    const closing = this.settingsWasOpen && !s.settingsOpen;
    if (opening) this.settingsOpener = captureDialogOpener();
    this.settingsWasOpen = s.settingsOpen;
    // Typing into a label field must not rebuild the panel, so labels are excluded from the key.
    const { class_labels: _labels, ...rest } = s.settings;
    void _labels;
    const key = s.settingsOpen ? JSON.stringify([rest, Object.keys(s.settings.class_labels).sort().join(','), !!s.bundle, this.ctl.voice.voices().length, this.ctl.voice.menu().neural]) : '';
    if (key === this.lastSettingsKey) return;
    this.lastSettingsKey = key;
    const scroll = host.querySelector('.drawer-body')?.scrollTop ?? 0;
    const focused = host.querySelector<HTMLInputElement>('[data-action="pauseType"]:focus')?.value;
    host.innerHTML = s.settingsOpen ? renderSettings(s, this.ctl.voice.menu()) : '';
    host.classList.toggle('is-open', s.settingsOpen);
    if (s.settingsOpen) {
      host.querySelector<HTMLElement>('.drawer-body')!.scrollTop = scroll;
      host.querySelector<HTMLElement>(focused ? `[data-action="pauseType"][value="${focused}"]` : '.drawer')?.focus({ preventScroll: true });
    } else if (closing) {
      const opener = this.settingsOpener;
      this.settingsOpener = null;
      restoreDialogOpener(opener);
    }
  }

  /* ----------------------------------------------------------------- events */

  private bindEvents(): void {
    const root = this.host;
    const ctl = this.ctl;
    root.addEventListener('click', (e) => {
      const target = e.target as HTMLElement;
      // The More menu closes on any click outside it and after a pick inside it.
      root.querySelectorAll<HTMLDetailsElement>('details.tools-more[open]').forEach((menu) => {
        const picked = Boolean(target.closest('.tm-item') && menu.contains(target));
        if (!menu.contains(target) || picked) {
          menu.open = false;
          if (picked) menu.querySelector<HTMLElement>('summary')?.focus({ preventScroll: true });
        }
      });
      if (target.closest('details.tools-more > summary')) this.coach.closeMenus();
      const el = target.closest<HTMLElement>('[data-action]');
      if (!el || (el as HTMLButtonElement).disabled) return;
      this.dispatch(el);
    });
    // A More menu ends inside the window, above or below its button, and scrolls. (`toggle` does not bubble.)
    root.addEventListener('toggle', (e) => {
      const details = e.target as HTMLDetailsElement;
      if (!details.open || !details.matches('details.tools-more')) return;
      const menu = details.querySelector<HTMLElement>('.tm-menu');
      if (!menu) return;
      menu.style.maxHeight = '';
      const { top, bottom } = menu.getBoundingClientRect();
      const room = top > details.getBoundingClientRect().top
        ? window.innerHeight - top - 16
        : bottom - (root.querySelector('.topbar')?.getBoundingClientRect().bottom ?? 0) - 8;
      menu.style.maxHeight = `${Math.max(120, room)}px`;
    }, true);

    this.$('settings').addEventListener('keydown', (e) => {
      if (!this.store.state.settingsOpen) return;
      e.stopPropagation();
      if (e.key === 'Escape') {
        e.preventDefault();
        ctl.openSettings(false);
        return;
      }
      const drawer = this.$('settings').querySelector<HTMLElement>('.drawer');
      if (drawer) trapDialogTab(drawer, e);
    });

    root.addEventListener('change', (e) => {
      const target = e.target as HTMLElement;
      if (target.id === 'playoutRating') {
        const val = (target as HTMLSelectElement).value;
        void ctl.startPlayout({ rating: val === 'full' ? null : Number(val) });
        return;
      }
      if (target.id === 'journalMoveInput') {
        ctl.journalPickMoveInput((target as HTMLInputElement).value);
        return;
      }
      if (handleVoiceChange(ctl, target, root) || handleVolumeChange(ctl, target as HTMLInputElement, root)) return;
      handleLabelChange(ctl, target as HTMLInputElement, root);
    });

    root.addEventListener('input', (e) => {
      const target = e.target as HTMLInputElement;
      if (!handleVoiceInput(target, root)) handleVolumeInput(target);
    });

    root.addEventListener('submit', (e) => {
      const form = (e.target as HTMLElement).closest<HTMLFormElement>('[data-whynot-form]');
      if (!form) return;
      e.preventDefault();
      const input = form.querySelector<HTMLInputElement>('#whyNotInput');
      if (input?.value.trim()) void ctl.askWhyNot(input.value);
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
      if (!this.active || this.bookmarks.dialog.open || this.exportDialog.dialog.open || this.shareDialog?.dialog.open) return;
      const openMenu = this.root.querySelector<HTMLDetailsElement>('details.tools-more[open]');
      if (openMenu && e.key === 'Escape') {
        openMenu.open = false;
        openMenu.querySelector<HTMLElement>('summary')?.focus();
        e.preventDefault();
        return;
      }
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
    if (handleSettingsAction(ctl, el, this.host)) return;
    switch (d['action']) {
      case 'addRepertoireReply':
        void ctl.addRepertoireReply(el.closest('.repertoire-note')?.querySelector('select')?.value);
        break;
      case 'practiceMove': ctl.practiceMove(Number(d['ply'])); break;
      case 'convertChallenge': {
        if (!s.bundle) break;
        const challenge = conversionChallengeFromBundle(s.bundle, Number(d['ply']));
        if (!challenge) {
          ctl.toast(tr('boardView.reviewApp.couldNotExtractThatConversionPosition'));
          break;
        }
        ctl.stopAutoplay();
        const route = { name: 'train', section: 'practice' } as const;
        const targetHash = formatRoute(route);
        const fire = () => window.dispatchEvent(new CustomEvent('openply:practice', { detail: { conversionChallenge: challenge } }));
        if (location.hash === targetHash) {
          this.nav.go(route);
          fire();
        } else {
          window.addEventListener('hashchange', () => {
            if (location.hash === targetHash) fire();
          }, { once: true });
          this.nav.go(route);
        }
        break;
      }
      case 'studyLines': {
        const p = effectivePlyAnalysis(s);
        const pos = effectivePlyPosition(s);
        if (!p || !pos || isJournalBlind(s) || isSpoilerHidden(s)) break;
        ctl.stopAutoplay();
        const attempt = s.retry?.solvedWith ?? s.retry?.lastWrong;
        const lines = reviewLines(p, pos, effectivePlyPosition(s, p.ply + 1) ?? undefined, attempt);
        if (lines.length) openLineStudy({ fen: pos.fen_before, orientation: orientation(s), lines });
        else ctl.toast(tr('boardView.reviewApp.noLegalContinuationAvailable'));
        break;
      }
      case 'goto':
        if (d['review']) ctl.startReview(null, Number(d['ply']));
        else ctl.goto(Number(d['ply']));
        break;
      case 'first': ctl.first(); break;
      case 'prev': ctl.prev(); break;
      case 'next': ctl.next(); break;
      case 'last': ctl.last(); break;
      case 'nextKey': ctl.nextKey(); break;
      case 'prevKey': ctl.prevKey(); break;
      case 'finish': ctl.backToSummary(); break;
      case 'autoplay': ctl.toggleAutoplay(); break;
      case 'flip': ctl.flip(); break;
      case 'markSelf':
        if (d['color'] === 'w' || d['color'] === 'b') void ctl.toggleSelfColor(d['color']);
        break;
      case 'startReview': ctl.startReview(); break;
      case 'resumeReview': ctl.resumeReview(); break;
      case 'markReviewed': ctl.markReviewed(); break;
      case 'resetReviewProgress': ctl.resetReviewProgress(); break;
      case 'tour':
        if (d['side'] === 'w' || d['side'] === 'b') ctl.startTour(d['side']);
        else ctl.startTour();
        break;
      case 'openGuide': ctl.openGuide(); break;
      case 'closeGuide': ctl.closeGuide(); break;
      case 'toggleRichNote':
        this.store.set({ richNotesHidden: !this.store.state.richNotesHidden });
        break;
      case 'guideAskCoach':
        if (s.coachCollapsed) this.store.set({ coachCollapsed: false });
        ctl.toggleCoachChat(true);
        this.coachChat.focus();
        break;
      case 'guideSide': ctl.setGuideSide(d['side'] === 'w' || d['side'] === 'b' ? d['side'] : null); break;
      case 'backSummary': ctl.backToSummary(); break;
      case 'clearFilter': ctl.clearFilter(); break;
      case 'classRow': {
        const cls = d['cls'] as (typeof MOVE_CLASSES)[number] | 'tricky';
        ctl.startReview({ cls, color: (d['color'] as 'w' | 'b') || null });
        break;
      }
      case 'coachCollapse': {
        const nextCollapsed = !s.coachCollapsed;
        this.store.set({ coachCollapsed: nextCollapsed });
        if (!nextCollapsed) ctl.noteExaminedExplanation();
        break;
      }
      case 'deeper': ctl.toggleDeeper(); break;
      case 'deeperPin': ctl.toggleDeeperPin(); break;
      case 'toggleShow': ctl.toggleShow(); break;
      case 'best': ctl.best(); break;
      case 'previewLine': ctl.showPreviewLine(); break;
      case 'closePreviewLine': ctl.closePreviewLine(); break;
      case 'firstUncovered': void ctl.firstUncoveredPosition(); break;
      case 'analyseReviewPosition': void ctl.analyseReviewPosition(); break;
      case 'analyseGuess': void ctl.analyseReviewPosition(true); break;
      case 'openBookmarks': {
        const game = s.bundle?.game;
        if (!game) break;
        ctl.stopAutoplay();
        this.bookmarks.open(s.screen === 'review' ? {
          gameId: game.id,
          ply: s.ply,
          position: s.ply === 0 ? tr('summary.startPosition') : tr('boardView.reviewApp.ply', { value: s.ply, value2: game.moves[s.ply - 1]?.san ?? '' }),
          game: `${game.white.name} – ${game.black.name}`,
        } : null);
        break;
      }
      case 'guess': ctl.startGuess(); break;
      case 'endGuess': ctl.endGuess(); break;
      case 'retry': ctl.startRetry(); break;
      case 'retryHint': ctl.retryHint(); break;
      case 'retryReveal': ctl.retryReveal(); break;
      case 'endRetry': ctl.endRetry(); break;
      case 'toggleInfinite':
        this.infinite = !this.infinite;
        this.render(s);
        break;
      case 'startExplore': ctl.startExplore(); break;
      case 'toggleOpeningExplorer':
        this.store.set({ expanded: { ...s.expanded, openingExplorer: s.expanded['openingExplorer'] !== true } });
        break;
      case 'explorerDatabase':
        this.openingExplorer.setDatabase((d['database'] as ExplorerDatabase | undefined) ?? 'masters');
        break;
      case 'saveExplorerToken': {
        const input = this.host.querySelector<HTMLInputElement>('#explorerToken');
        void this.openingExplorer.saveExplorerToken(input?.value ?? '');
        break;
      }
      case 'playOpeningMove':
        if (d['uci']) ctl.exploreMove(d['uci']);
        break;
      case 'openGame':
        if (d['id']) this.nav.go({ name: 'review', gameId: d['id'], ply: d['ply'] ? Number(d['ply']) : undefined });
        break;
      case 'exitExplore': ctl.exitExplore(); break;
      case 'exploreUndo': ctl.exploreUndo(); break;
      case 'exploreStep': ctl.exploreStep(Number(d['index'])); break;
      case 'exploreLine': ctl.exploreLine((d['ucis'] ?? '').split(' ').filter(Boolean)); break;
      case 'toggleVariationLines': ctl.toggleVariationLines(); break;
      case 'saveExploreBranch': {
        const game = s.bundle?.game;
        if (!game || !s.explore || !hasExploreLine(s.explore)) break;
        const suggested = s.explore.feedback?.san ? tr('boardView.reviewApp.after', { value: s.explore.feedback.san }) : tr('boardView.reviewApp.branchFromPly', { value: s.explore.from });
        const branch = createBranchFromExplore(suggested, exploreSteps(s.explore));
        if (!branch) break;
        const fromPly = s.explore.from;
        this.bookmarks.open(
          {
            gameId: game.id,
            ply: fromPly,
            position: fromPly === 0 ? tr('summary.startPosition') : tr('boardView.reviewApp.ply', { value: fromPly, value2: game.moves[fromPly - 1]?.san ?? '' }),
            game: `${game.white.name} – ${game.black.name}`,
          },
          { nameSuggested: branch.name, branch },
        );
        break;
      }
      case 'openCompare': ctl.openCompare(); break;
      case 'closeCompare': ctl.closeCompare(); break;
      case 'compareSelect':
        if (d['id']) ctl.selectCompareCandidate(d['id']);
        break;
      case 'compareStep':
        if (d['id']) ctl.stepCompareCandidate(d['id'], Number(d['delta'] ?? 0));
        break;
      case 'compareJump':
        if (d['id']) ctl.jumpCompareCandidate(d['id'], Number(d['idx'] ?? 0));
        break;
      case 'compareExplore':
        if (d['id']) ctl.exploreFromCompare(d['id']);
        break;
      case 'openThreat': void ctl.openThreat(); break;
      case 'openWhyNot': ctl.openWhyNot(); break;
      case 'closeWhyNot': ctl.closeWhyNot(); break;
      case 'whyNotAgain': ctl.whyNotAgain(); break;
      case 'whyNotRefutation': ctl.showWhyNotRefutation(); break;
      case 'whyNotStep': ctl.stepWhyNot(Number(d['delta'] ?? 0)); break;
      case 'whyNotJump': ctl.jumpWhyNot(Number(d['idx'] ?? 0)); break;
      case 'closeThreat': ctl.closeThreat(); break;
      case 'threatTab':
        if (d['tab']) ctl.selectThreatTab(d['tab'] as ThreatTab);
        break;
      case 'threatStep': ctl.stepThreat(Number(d['delta'] ?? 0)); break;
      case 'threatJump': ctl.jumpThreat(Number(d['idx'] ?? 0)); break;
      case 'startPlayout': void ctl.startPlayout(); break;
      case 'openOrigin':
        if (d['game']) {
          this.nav.go({ name: 'review', gameId: d['game'], ply: Number(d['ply'] ?? 0) });
        }
        break;
      case 'playoutTakeback': void ctl.playoutTakeback(); break;
      case 'playoutHint': void ctl.playoutHint(); break;
      case 'finishPlayout': void ctl.finishPlayout(); break;
      case 'inspectPlayout':
        if (d['side'] === 'original' || d['side'] === 'practice') {
          ctl.inspectPlayout(d['side'], Number(d['offset'] ?? 0));
        }
        break;
      case 'savePlayoutBranch': {
        const input = this.host.querySelector<HTMLInputElement>('#playoutBranchName');
        ctl.savePlayoutAsBranch(input?.value ?? '');
        break;
      }
      case 'closePlayout': ctl.closePlayout(); break;
      case 'startSpoilerFree': ctl.startSpoilerFree(); break;
      case 'revealSpoilerFree': ctl.revealSpoilerFree(); this.nav.replayShown?.(); break;
      case 'exitSpoilerFree': ctl.exitSpoilerFree(); this.nav.replayShown?.(); break;
      case 'toggleTablebase': ctl.toggleTablebase(); break;
      case 'enableTablebase': void ctl.setTablebaseNetwork(true); break;
      case 'playTablebaseMove':
        if (d['uci']) {
          if (!s.explore) ctl.startExplore();
          ctl.exploreMove(d['uci']);
        }
        break;
      case 'toggleFindInGames': ctl.toggleFindInGames(); break;
      case 'morePositionMatches': ctl.morePositionMatches(); break;
      case 'toggleDecisionJournal': ctl.toggleDecisionJournal(); break;
      case 'closeDecisionJournal': ctl.closeDecisionJournal(); break;
      case 'journalTab':
        if (d['tab'] === 'entry' || d['tab'] === 'calibration' || d['tab'] === 'history') {
          ctl.setDecisionJournalTab(d['tab']);
        }
        break;
      case 'journalEval': {
        this.syncJournalInputs();
        if (d['eval']) ctl.setDecisionEval(d['eval'] as EvalAssessment);
        break;
      }
      case 'journalConf': {
        this.syncJournalInputs();
        const level = Number(d['conf']);
        if (level >= 1 && level <= 5) ctl.setDecisionConfidence(level as ConfidenceLevel);
        break;
      }
      case 'journalTag': {
        this.syncJournalInputs();
        if (d['tag']) ctl.toggleDecisionTag(d['tag']);
        break;
      }
      case 'journalSubmit': {
        if (!this.syncJournalInputs()) break;
        ctl.submitDecisionJournal();
        break;
      }
      case 'journalNewAssessment': ctl.startNewDecisionAssessment(); break;
      case 'journalDeleteEntry':
        if (d['id']) ctl.deleteDecisionJournalEntry(d['id']);
        break;
      case 'addToTraining': void ctl.addToTraining(Number(d['ply'])); break;
      case 'openExercise':
        if (d['puzzle']) {
          ctl.stopAutoplay();
          this.nav.go({ name: 'train', section: 'puzzles', puzzleId: d['puzzle'], rating: Number(d['rating']) });
        }
        break;
      case 'shareImage': this.openShare(); break;
      case 'toggleSessionSetup': ctl.toggleSessionSetup(); break;
      case 'sessionKind': ctl.setSessionSpec({ kind: d['value'] as SessionKind }); break;
      case 'sessionScope': ctl.setSessionSpec({ scope: d['value'] as SessionScope }); break;
      case 'startSession': void ctl.startSession().then((stop) => this.goToStop(stop)); break;
      case 'sessionStep': this.goToStop(ctl.sessionStep(Number(d['delta'] ?? 0))); break;
      case 'endSession': ctl.endSession(); break;
      case 'toggleGradeExplain': ctl.toggleGradeExplain(); break;
      case 'pinBoard': ctl.pinCurrentBoard(); break;
      case 'unpinBoard': ctl.unpinBoard(); break;
      case 'jumpPinned': ctl.jumpToPinnedBoard(); break;
      case 'openExportPgn': ctl.openExportPgn(true); break;
      case 'visual': {
        const note = effectivePlyNote(s);
        const b = note?.buttons[Number(d['index'])];
        if (b) ctl.visual(b);
        break;
      }
      case 'openSettings': ctl.openSettings(true); break;
      case 'closeSettings': ctl.openSettings(false); break;
      case 'voice': void ctl.updateSettings({ voice: !s.settings.voice }); break;
      case 'expand': ctl.toggleExpanded(d['key'] as string); break;
      case 'clockOverlay': this.store.set({ clockOverlay: !s.clockOverlay }); break;
      case 'cancelAnalysis': void ctl.cancelAnalysis(); break;
      case 'prioritiseAnalysis': void ctl.prioritiseAnalysis(); break;
      case 'deepen':
        chooseDepth(el, this.deepenOptions(s), formatDeepenChoice, ({ target }) => void ctl.deepen(target));
        break;
      case 'toggleContinuous':
        ctl.toggleContinuousReview();
        break;
      case 'retryAnalysis': ctl.retryAnalysis(); break;
      case 'openLibrary': this.nav.go({ name: 'library' }); break;
      case 'closeGame': this.close(); break;
      case 'openAnalysis':
        if (s.bundle) this.nav.go({
          name: 'analysis',
          fen: activeFen(s),
          sourceGameId: s.bundle.game.id,
          sourcePly: s.ply,
        });
        break;
      case 'goSettings': this.nav.go({ name: 'settings', section: d['section'] }); break;
    }
  }

  /** Sync free-text inputs in the Decision Journal form into the draft without disrupting typing. */
  private syncJournalInputs(): boolean {
    const moveInput = this.host.querySelector<HTMLInputElement>('#journalMoveInput');
    const reasonInput = this.host.querySelector<HTMLTextAreaElement>('#journalReasoning');
    if (reasonInput) this.ctl.updateDecisionDraft({ reasoning: reasonInput.value });
    if (moveInput && moveInput.value.trim()) {
      return this.ctl.journalPickMoveInput(moveInput.value);
    }
    return true;
  }
}

// Re-exported for tests that want the label helper without the DOM.
export { classLabel, isKeyClass, MOVE_CLASSES, totalPlies };
