import { localizeError } from '../i18n/errors';
import type { AnalysisProgress, AppSource } from '../data/appTypes';
import type { InsightsReport } from '../data/insightsTypes';
import type { AccuracyMethod, ReviewSettings } from '../data/types';
import { engineHealth } from '../logic/engine';
import {
  AnalyseQueue,
  DEFAULT_INSIGHTS_FILTERS,
  DEFAULT_OPENING_SORT,
  ALL_OPENINGS,
  briefLabel,
  nextSort,
  viewKind,
  wireFilter,
  type ClaimFilter,
  type InsightsFilters,
  type OpeningSort,
  type OpeningSortKey,
} from '../logic/insightsModel';
import { formatPlayed } from '../logic/library';
import type { InsightsViewName, Route } from '../logic/router';
import { claimFocus, focusToday, type TrainingFocus } from '../logic/trainingToday';
import type { LiveModel } from '../state/live';
import { drawLineChart, nearestPoint, pickHighlight, speedColor, toggleHighlight, type ChartDraw, type ChartPoint } from './insightsCharts';
import { initialChartInteraction, reduceChartInteraction, type ChartInteractionState } from './insightsChartInteraction';
import { mountInsightBoards } from './insightsBoards';
import { renderAccuracyMethod, renderAnalysedBar, renderBody, renderDepths, renderFilters, renderOpeningResults, renderViewLinks, type RenderState } from './insightsRender';
import { currentSection, sectionScrollTop } from '../logic/scroll';
import { escapeHtml, icons } from './icons';
import { recapCardModel } from '../logic/shareCard';
import { ShareImageDialog } from './shareImage';
import { CoachChatDrawer } from './coachChat';
import { hasOpenDialog, isSearchFocusKey } from './shortcuts';
import { spansToPlain } from './format';
import { CoachConversation, coachAiConfigured } from '../logic/coachChat';
import { insightsAbout, insightsCoachView, insightsTalk } from '../logic/insightsCoach';
import { trainingVoice } from '../logic/puzzleCoach';
import { scrollBehavior } from './motion';
import { formatDecimal, formatNumber, formatPercentValue, onLocaleChange, t as tr } from '../i18n';
import { regradeAll } from '../logic/gradingUpdate';

interface Deps {
  source: AppSource;
  live: LiveModel;
  go(route: Route): void;
  toast(message: string): void;
  getAccuracyMethod(): AccuracyMethod;
  getClassLabels(): ReviewSettings['class_labels'];
  getSettings(): ReviewSettings;
  updateAccuracyMethod(method: AccuracyMethod): Promise<boolean>;
}

/** Reports older than this are recomputed when the screen is shown again. */
const STALE_MS = 15_000;
/** After a game finishes analysing, wait this long (and for more finishes) before refreshing. */
const REFRESH_DEBOUNCE_MS = 1800;

interface ChartRuntime {
  host: HTMLElement;
  id: 'accuracy' | 'rating';
  draw: ChartDraw;
  state: ChartInteractionState;
}

/**
 * The Insights screen: header with filters and the analysed count, then the report. All markup comes
 * from `insightsRender.ts`; this class owns the data lifecycle, the analyse-the-rest queue, the
 * charts (drawn at the frame width and redrawn when it changes) and event delegation.
 */
export class InsightsView {
  private filters: InsightsFilters = { ...DEFAULT_INSIGHTS_FILTERS };
  private share!: ShareImageDialog;
  private report: InsightsReport | null = null;
  private error: string | null = null;
  private loading = false;
  private refreshing = false;
  private version = 0;
  private loadedAt = 0;
  private dirty = false;
  private active = false;
  private view: InsightsViewName = 'overview';
  /** Scroll position of each view, so Back returns to the place the reader left. */
  private readonly scrolls = new Map<InsightsViewName, number>();
  /** A link was followed inside Insights: the next view opens at its top or at `target`. */
  private followed: { target: string | null } | null = null;
  /** Section to show once the open view has it. */
  private pendingSection: string | null = null;
  private pendingReveal: 'brilliants' | null = null;
  private focusInside = false;
  private openingFilter = { ...ALL_OPENINGS };
  private openingSort: OpeningSort = { ...DEFAULT_OPENING_SORT };
  private claimFilter: ClaimFilter = 'all';
  private expanded = new Set<string>();
  /** Highlighted speed per chart: null until the first report, empty when the reader cleared it. */
  private speedTab: string | null = null;
  private ratingTab: string | null = null;
  private queue: AnalyseQueue | null = null;
  private engineReady = true;
  private refreshTimer: number | null = null;
  private charts: ChartRuntime[] = [];
  private chartStates: Record<'accuracy' | 'rating', ChartInteractionState> = {
    accuracy: { ...initialChartInteraction },
    rating: { ...initialChartInteraction },
  };
  private accuracyMethod: AccuracyMethod;
  private accuracySaving = false;
  private boardCleanup: (() => void) | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private lastWidth = 0;
  /** The section the reader is in; the sidebar highlights it. */
  private section: string | null = null;
  private scrollFrame: number | null = null;
  private readonly chat: CoachConversation;
  private chatDrawer: CoachChatDrawer | null = null;
  private chatShown = false;
  /** The filters the shown report was loaded with; the ones in the header may be ahead of it. */
  private reportFilters: InsightsFilters = { ...DEFAULT_INSIGHTS_FILTERS };

  private els!: { views: HTMLElement; filters: HTMLElement; accuracy: HTMLElement; depths: HTMLElement; analysed: HTMLElement; body: HTMLElement };

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: Deps,
  ) {
    this.accuracyMethod = deps.getAccuracyMethod();
    this.chat = new CoachConversation(deps.source, () => this.paintChat());
    this.build();
    onLocaleChange(() => {
      this.host.querySelector('#insTitle')!.textContent = tr('nav.insights');
      this.els.filters.setAttribute('aria-label', tr('insights.filters'));
      this.els.filters.innerHTML = renderFilters(this.filters);
      this.host.querySelector('#insMeasured span')!.textContent = tr('insights.measured');
      this.paintViews();
      this.paintAccuracyMethod();
      if (this.active) this.render();
    });
    deps.live.on((p) => this.onProgress(p));
  }

  /* ------------------------------------------------------------------ build */

  private build(): void {
    this.host.innerHTML = `
      <header class="view-head ins-head">
        <div class="vh-title"><h1 id="insTitle" tabindex="-1">${tr('nav.insights')}</h1><span class="lib-count" id="insCount" aria-live="polite"></span></div>
        <button id="insShare" type="button" class="chip-btn" disabled>${icons.download(16)}<span>${tr('insights.shareRecap')}</span></button>
      </header>
      <dialog class="export-pgn share-image" id="insRecap" aria-labelledby="recapTitle"></dialog>
      <div class="ins-tools" id="insTools">
        <div class="ins-filters" id="insFilters" role="group" aria-label="${tr('insights.filters')}"></div>
        <details class="ins-more" id="insMeasured"><summary>${icons.chevronRight(14)}<span>${tr('insights.measured')}</span></summary><div class="ins-more-body"><div class="ins-accuracy-method" id="insAccuracyMethod"></div><div id="insDepths"></div></div></details>
        <div id="insAnalysed"></div>
      </div>
      <nav class="ins-views" id="insViews"></nav>
      <div class="ins-stale" id="insStale" hidden></div>
      <!-- Ask Coach mounts here, above the open view and shared by all of them. -->
      <div class="ins-coach-chat" id="insCoachChat"></div>
      <div class="view-body ins-body" id="insBody" tabindex="-1" aria-busy="false"></div>`;
    const q = <T extends HTMLElement>(sel: string) => this.host.querySelector<T>(sel) as T;
    this.els = { views: q('#insViews'), filters: q('#insFilters'), accuracy: q('#insAccuracyMethod'), depths: q('#insDepths'), analysed: q('#insAnalysed'), body: q('#insBody') };
    this.share = new ShareImageDialog(q('#insRecap'), () => q('#insShare').focus());
    q('#insShare').addEventListener('click', () => {
      if (this.report && !this.loading && !this.error) void this.share.open(recapCardModel(this.report, this.filters.period));
    });
    this.host.setAttribute('aria-labelledby', 'insTitle');
    this.chatDrawer = new CoachChatDrawer(
      q('#insCoachChat'),
      {
        toggle: (open) => this.chat.set({ ...this.chat.state, open }),
        // Archive-level chat: the shell grounds it in this filter's established claims and game briefs.
        ask: (question, model) => void this.chat.ask(question, insightsAbout(this.view, this.filters), {
          scope: 'archive',
          insightsFilter: wireFilter(this.filters, Date.now()),
          model: model || null,
        }),
        tell: (reply) => this.chat.tell(reply, spansToPlain(reply.answer, 'best', this.deps.getSettings()), 'best', insightsAbout(this.view, this.reportFilters)),
        clear: () => this.chat.reset(),
        act: (action) => {
          if (action.kind === 'game') this.deps.go({ name: 'review', gameId: action.gameId });
          else if (action.kind === 'train-claim') this.trainClaim(action.claimId);
        },
      },
      { scope: 'archive', box: 'insights', placeholder: () => tr('coachChat.placeholderArchive') },
    );
    this.els.filters.innerHTML = renderFilters(this.filters);
    this.paintViews();
    this.paintAccuracyMethod();

    this.host.addEventListener('click', (e) => this.onClick(e));
    this.host.addEventListener('input', (e) => {
      if (e.target instanceof HTMLInputElement && e.target.id === 'insOpeningSearch') {
        this.openingFilter.query = e.target.value;
        this.paintOpenings();
      }
    });
    this.host.addEventListener('change', (e) => this.onChange(e));
    this.els.body.addEventListener('pointermove', (e) => this.onChartPointer(e));
    this.els.body.addEventListener('scroll', () => this.scheduleSectionUpdate(), { passive: true });
    this.els.body.addEventListener('keydown', (e) => this.onChartKey(e));
    // `toggle` does not bubble. Remember what is open, so a repaint draws it open again.
    this.els.body.addEventListener('toggle', (e) => this.onDisclosure(e), true);
    this.els.body.addEventListener('focusout', (e) => this.onChartFocusOut(e));
    document.addEventListener('click', (e) => this.onDocumentClick(e));
    document.addEventListener('keydown', (e) => this.onDocumentKey(e));
    this.resizeObserver = new ResizeObserver(() => {
      const w = this.els.body.clientWidth;
      if (Math.abs(w - this.lastWidth) >= 2) {
        this.lastWidth = w;
        this.drawCharts();
      }
    });
    this.resizeObserver.observe(this.els.body);
  }

  /* ------------------------------------------------------------------ public */

  setActive(active: boolean, view: InsightsViewName = 'overview'): void {
    const wasActive = this.active;
    this.active = active;
    if (!active) {
      this.share.dialog.close();
      return;
    }
    const followed = this.followed;
    this.followed = null;
    this.focusInside = wasActive;
    if (view !== this.view || followed) {
      // The body is empty while Insights is first loading; there is no position to keep then.
      if (wasActive && this.report) this.scrolls.set(this.view, this.els.body.scrollTop);
      this.view = view;
      this.section = null;
      this.dismissCharts('outside');
      this.paintViews();
      this.pendingSection = null;
      this.render();
      this.els.body.scrollTop = followed ? 0 : this.scrolls.get(view) ?? 0;
      this.pendingSection = followed?.target ?? null;
      this.revealPending();
    }
    if (!this.report && !this.loading) void this.load();
    else if (this.dirty || Date.now() - this.loadedAt > STALE_MS) void this.load();
    else if (!wasActive) this.render();
    void this.checkEngine();
  }

  /** Games were imported, synced or analysed elsewhere. */
  invalidate(): void {
    this.dirty = true;
  }

  /** Recompute now when Insights is visible, not only on the next navigation. */
  refresh(): void {
    this.dirty = true;
    if (this.active) void this.load();
  }

  /** The next load of the Tactics view lands on the Brilliant gallery. */
  showBrilliants(): void {
    this.expanded.add('brilliants:all');
    this.pendingReveal = 'brilliants';
    this.dirty = true;
  }

  /** After following a link inside Insights, focus stays with the view or section it opened. */
  focusTitle(): void {
    if (this.focusInside) {
      const heading = this.section ? this.els.body.querySelector<HTMLElement>(`#ins-s-${CSS.escape(this.section)} h2`) : null;
      (heading ?? this.els.views.querySelector<HTMLElement>('[aria-current]'))?.focus({ preventScroll: true });
      return;
    }
    this.host.querySelector<HTMLElement>('#insTitle')?.focus({ preventScroll: true });
  }

  /* --------------------------------------------------------------- Ask Coach */

  private paintChat(): void {
    const settings = this.deps.getSettings?.();
    if (!this.chatDrawer || !settings) return;
    const { chat, reportFilters: filters } = this;
    if (!this.chatShown) {
      this.chatShown = true;
      // Without a model the questions are all there is, so they are in view from the start.
      if (!coachAiConfigured(settings)) chat.state = { ...chat.state, open: true };
    }
    const report = this.error ? null : this.report;
    // Kept, so a question to the model leaves out what no longer holds.
    chat.state = insightsTalk(chat.state, report, filters);
    const canAsk = !!this.deps.source.coachChat;
    this.chatDrawer.update(chat.state, settings, canAsk,
      insightsCoachView(chat.state, report, this.view, filters, settings, trainingVoice(settings), canAsk));
  }

  /* -------------------------------------------------------------------- data */

  /** Older grades: offer a local update only where the exact profile has saved evals. */
  private async paintStale(): Promise<void> {
    const el = this.host.querySelector<HTMLElement>('#insStale');
    if (!el) return;
    let count = 0;
    let regradable = 0;
    try {
      const status = await this.deps.source.gradingStatus?.();
      count = status?.stale_count ?? 0;
      regradable = status?.regradable_count ?? 0;
    } catch {
      count = 0;
    }
    el.hidden = count === 0;
    if (count === 0) {
      el.innerHTML = '';
      return;
    }
    if (regradable === 0) {
      el.innerHTML = `<span>${escapeHtml(tr('grading.needsReanalysis', { count }))}</span>`;
      return;
    }
    el.innerHTML = `<span>${escapeHtml(tr('grading.banner', { count }))}</span> <button type="button" class="chip-btn" id="insStaleUpdate">${escapeHtml(tr('grading.bannerUpdate'))}</button>`;
    el.querySelector<HTMLButtonElement>('#insStaleUpdate')!.addEventListener('click', async (e) => {
      const button = e.currentTarget as HTMLButtonElement;
      button.disabled = true;
      try {
        const summary = await regradeAll(this.deps.source, regradable, (done, total) => {
          el.querySelector('span')!.textContent = tr('grading.progress', { done, total });
        });
        if (summary.failed > 0) this.deps.toast(tr('grading.failed', { count: summary.failed }));
        await this.deps.source.dismissGradingNotice?.();
        this.refresh();
      } catch {
        this.deps.toast(tr('grading.error'));
      }
      void this.paintStale();
    });
  }

  private async load(method = this.deps.getAccuracyMethod()): Promise<void> {
    void this.paintStale();
    const ticket = ++this.version;
    this.loading = true;
    this.refreshing = this.report != null;
    this.error = null;
    this.els.body.setAttribute('aria-busy', 'true');
    this.render();
    try {
      const filters = { ...this.filters };
      const wire = wireFilter(filters, Date.now());
      const report = await this.deps.source.getInsights(wire, (done, total) => {
        if (ticket !== this.version || !this.loading) return;
        const count = this.host.querySelector<HTMLElement>('#insCount');
        if (count) count.textContent = tr('insightsStart.progress', {
          done: formatNumber(done), total: formatNumber(total),
        });
      });
      if (ticket !== this.version) return;
      this.report = report;
      this.reportFilters = filters;
      this.accuracyMethod = method;
      this.chartStates = { accuracy: { ...initialChartInteraction }, rating: { ...initialChartInteraction } };
      this.loadedAt = Date.now();
      this.dirty = false;
      this.pickTabs(report);
    } catch (e) {
      if (ticket !== this.version) return;
      this.error = localizeError(e);
    }
    this.loading = false;
    this.refreshing = false;
    this.els.body.setAttribute('aria-busy', 'false');
    this.render();
    if (this.pendingReveal === 'brilliants') {
      this.pendingReveal = null;
      this.jumpTo('brilliants');
    }
  }

  private pickTabs(r: InsightsReport): void {
    this.speedTab = pickHighlight(r.trends.accuracy, this.speedTab);
    this.ratingTab = pickHighlight(r.trends.rating, this.ratingTab);
  }

  private async checkEngine(): Promise<void> {
    try {
      this.engineReady = engineHealth(await this.deps.source.engineStatus()) !== 'missing';
    } catch {
      this.engineReady = false;
    }
    this.paintAnalysed();
  }

  /* ------------------------------------------------------------------ render */

  private state(): RenderState {
    const r = this.report;
    const q = this.queue;
    return {
      report: r,
      view: this.view,
      kind: viewKind(r, this.loading, this.error),
      error: this.error,
      refreshing: this.refreshing,
      filters: this.filters,
      openingSort: this.openingSort,
      openingFilter: this.openingFilter,
      claimFilter: this.claimFilter,
      expanded: this.expanded,
      speedTab: this.speedTab ?? '',
      ratingTab: this.ratingTab ?? '',
      accuracyMethod: this.accuracyMethod,
      classLabels: this.deps.getClassLabels(),
      analyse: q
        ? { running: q.running, finished: q.finished, failed: q.failed, total: q.total, pending: q.pending }
        : null,
      engineReady: this.engineReady,
      now: Date.now(),
      section: this.section,
    };
  }

  private render(): void {
    this.paintChat();
    const s = this.state();
    this.host.querySelector<HTMLButtonElement>('#insShare')!.disabled = this.loading || !!this.error || !this.report?.games_considered;
    const body = this.els.body;
    const top = body.scrollTop;
    this.boardCleanup?.();
    this.boardCleanup = null;
    body.innerHTML = renderBody(s);
    body.dataset['state'] = s.kind;
    body.dataset['view'] = this.view;
    this.host.dataset['state'] = s.kind;
    body.scrollTop = top;
    this.paintAnalysed();
    const count = this.host.querySelector<HTMLElement>('#insCount');
    if (count) {
      const r = this.report;
      count.textContent = r && r.games_considered > 0 ? `${formatNumber(r.games_considered)} ${r.games_considered === 1 ? tr('insights.game') : tr('insights.games')}` : '';
    }
    this.host.querySelector<HTMLElement>('#insTools')?.toggleAttribute('hidden', s.kind === 'empty-archive');
    this.els.views.hidden = s.kind === 'empty-archive';
    this.paintAccuracyMethod();
    this.drawCharts();
    this.boardCleanup = mountInsightBoards(body);
    this.revealPending();
  }

  private revealPending(): void {
    if (this.pendingSection && this.els.body.querySelector(`#ins-s-${CSS.escape(this.pendingSection)}`)) {
      const id = this.pendingSection;
      this.pendingSection = null;
      this.jumpTo(id, 'instant');
    }
  }

  private paintViews(): void {
    this.els.views.setAttribute('aria-label', tr('insights.views'));
    this.els.views.innerHTML = renderViewLinks(this.view);
    const current = this.els.views.querySelector<HTMLElement>('[aria-current]');
    if (current) this.els.views.scrollLeft = current.offsetLeft - (this.els.views.clientWidth - current.offsetWidth) / 2;
  }

  private onDisclosure(e: Event): void {
    const details = e.target;
    if (!(details instanceof HTMLDetailsElement) || !details.dataset['more']) return;
    const key = `more:${details.dataset['more']}`;
    if (details.open) this.expanded.add(key);
    else this.expanded.delete(key);
  }

  /** Redraw after a speed toggle and keep focus on it, so the keyboard can press it again. */
  private renderSpeedToggle(trigger: HTMLElement): void {
    const selector = `.ins-tab[data-action="${trigger.dataset['action']}"][data-series="${CSS.escape(trigger.dataset['series'] ?? '')}"]`;
    this.render();
    this.els.body.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true });
  }

  private paintAnalysed(): void {
    this.els.depths.innerHTML = renderDepths(this.report);
    this.els.analysed.innerHTML = renderAnalysedBar(this.state());
  }

  private paintAccuracyMethod(): void {
    this.els.accuracy.innerHTML = renderAccuracyMethod(this.accuracyMethod, this.accuracySaving);
  }

  private drawCharts(): void {
    this.charts = [];
    const r = this.report;
    if (!r) return;
    for (const host of this.els.body.querySelectorAll<HTMLElement>('.ins-chart')) {
      const id = host.dataset['chart'] as 'accuracy' | 'rating';
      const frame = host.querySelector<HTMLElement>('.ins-chart-host');
      if (!frame) continue;
      const width = host.clientWidth || frame.clientWidth;
      if (width < 40) continue;
      const accuracy = id === 'accuracy';
      const series = accuracy ? r.trends.accuracy : r.trends.rating;
      const active = (accuracy ? this.speedTab : this.ratingTab) ?? '';
      const draw = drawLineChart(series, {
        width,
        height: width < 520 ? 200 : 232,
        fmtY: (v) => (accuracy ? `${Math.round(v)}` : `${Math.round(v)}`),
        label: accuracy ? tr('insights.accuracyPerGameOverTime') : tr('insights.ratingOverTime'),
        active,
        ...(accuracy ? { yMax: 100 } : {}),
      });
      frame.innerHTML = draw.svg;
      host.tabIndex = 0;
      host.setAttribute('aria-label', tr('insights.chartArrowKeysMoveBetween', { value: accuracy ? tr('summary.accuracy') : tr('insights.rating') }));
      let state = this.chartStates[id];
      if (state.index != null && state.index >= draw.points.length) {
        state = { ...initialChartInteraction };
        this.chartStates[id] = state;
      }
      const chart: ChartRuntime = { host, id, draw, state };
      this.charts.push(chart);
      host.onpointerleave = () => {
        const current = this.chartAt(host);
        if (current) this.transitionChart(current, { type: 'leave' });
      };
      this.paintChartCursor(chart);
    }
  }

  /* ------------------------------------------------------------ chart cursor */

  private chartAt(target: EventTarget | null): ChartRuntime | undefined {
    const host = (target as HTMLElement | null)?.closest<HTMLElement>('.ins-chart');
    return host ? this.charts.find((c) => c.host === host) : undefined;
  }

  private transitionChart(chart: ChartRuntime, event: Parameters<typeof reduceChartInteraction>[1]): void {
    const next = reduceChartInteraction(chart.state, event, chart.draw.points.length);
    if (next === chart.state) return;
    chart.state = next;
    this.chartStates[chart.id] = next;
    this.paintChartCursor(chart);
  }

  private paintChartCursor(chart: ChartRuntime): void {
    const p = chart.state.index == null ? undefined : chart.draw.points[chart.state.index];
    if (p) this.showCursor(chart, p);
    else this.hideCursor(chart);
  }

  private onChartPointer(e: PointerEvent): void {
    const chart = this.chartAt(e.target);
    if (!chart || (e.target as Element).closest('.ins-tip')) return;
    const rect = chart.host.getBoundingClientRect();
    const p = nearestPoint(chart.draw.points, e.clientX - rect.left);
    const index = p ? chart.draw.points.indexOf(p) : -1;
    if (index >= 0) this.transitionChart(chart, { type: 'hover', index });
  }

  private onChartKey(e: KeyboardEvent): void {
    const chart = this.chartAt(e.target);
    if (!chart || (e.target as HTMLElement) !== chart.host) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      this.transitionChart(chart, { type: 'step', key: e.key, shift: e.shiftKey });
    } else if (e.key === 'Enter') {
      e.preventDefault();
      this.transitionChart(chart, { type: 'toggle-lock' });
    }
  }

  private onChartFocusOut(e: FocusEvent): void {
    const chart = this.chartAt(e.target);
    if (!chart || (e.relatedTarget instanceof Node && chart.host.contains(e.relatedTarget))) return;
    this.transitionChart(chart, { type: 'leave' });
  }

  private onDocumentClick(e: MouseEvent): void {
    if ((e.target as Element | null)?.closest('.ins-chart')) return;
    this.dismissCharts('outside');
  }

  private onDocumentKey(e: KeyboardEvent): void {
    if (this.active && !e.defaultPrevented && isSearchFocusKey(e) && !hasOpenDialog(document)) {
      const search = this.els.body.querySelector<HTMLInputElement>('#insOpeningSearch');
      if (search) {
        e.preventDefault();
        search.focus();
        search.select();
        return;
      }
    }
    if (e.key !== 'Escape') return;
    if (!this.charts.some((c) => c.state.index != null)) return;
    e.preventDefault();
    this.dismissCharts('escape');
  }

  private dismissCharts(type: 'escape' | 'outside'): void {
    for (const chart of this.charts) this.transitionChart(chart, { type });
    this.chartStates = { accuracy: { ...initialChartInteraction }, rating: { ...initialChartInteraction } };
  }

  private showCursor(chart: ChartRuntime, p: ChartPoint): void {
    const cursor = chart.host.querySelector<SVGGElement>('.ch-cursor');
    const tip = chart.host.querySelector<HTMLButtonElement>('.ins-tip');
    if (!cursor || !tip) return;
    cursor.removeAttribute('hidden');
    cursor.classList.toggle('is-locked', chart.state.locked);
    const line = cursor.querySelector<SVGLineElement>('.ch-cursor-line');
    const dot = cursor.querySelector<SVGCircleElement>('.ch-cursor-dot');
    line?.setAttribute('x1', String(p.x));
    line?.setAttribute('x2', String(p.x));
    dot?.setAttribute('cx', String(p.x));
    dot?.setAttribute('cy', String(p.y));
    dot?.setAttribute('fill', speedColor(p.series.split(':')[0]!));
    const brief = this.report?.games[p.gameId];
    const game = brief ? briefLabel(brief, p.gameId) : p.gameId;
    const accuracy = chart.id === 'accuracy';
    tip.innerHTML = `<b>${accuracy ? formatPercentValue(p.value, 1) : Math.round(p.value)}</b><span>${accuracy ? tr('insights.averagePercent', { value: formatDecimal(p.rolling, 1) }) : tr('insights.average', { value: Math.round(p.rolling) })}</span><small>${escapeHtml(formatPlayed(p.t))} · ${escapeHtml(game)}</small><small class="ins-tip-pin">${chart.state.locked ? tr('insights.unpinChart') : tr('insights.clickTheChartToPin')}</small><small class="ins-tip-go">${tr('insights.openGameInReview')}</small>`;
    tip.setAttribute('aria-label', tr('insights.openInReview', { game }));
    tip.hidden = false;
    const w = chart.host.clientWidth;
    const tw = tip.offsetWidth;
    const left = Math.max(4, Math.min(w - tw - 4, p.x - tw / 2));
    tip.style.left = `${left}px`;
    tip.style.top = `${Math.max(0, p.y - tip.offsetHeight - 14)}px`;
    chart.host.dataset['game'] = p.gameId;
    chart.host.dataset['locked'] = String(chart.state.locked);
  }

  private hideCursor(chart: ChartRuntime): void {
    chart.host.querySelector('.ch-cursor')?.setAttribute('hidden', '');
    const tip = chart.host.querySelector<HTMLButtonElement>('.ins-tip');
    if (tip) tip.hidden = true;
    delete chart.host.dataset['game'];
    delete chart.host.dataset['locked'];
  }

  private openGame(id: string): void {
    this.deps.go({ name: 'review', gameId: id });
  }

  /* ------------------------------------------------------------------ events */

  private paintOpenings(trigger?: HTMLElement): void {
    const host = this.els.body.querySelector<HTMLElement>('#insOpeningResults');
    if (!host || !this.report) return;
    const left = host.querySelector('.ins-table-wrap')?.scrollLeft ?? 0;
    host.innerHTML = renderOpeningResults(this.report, this.state());
    const wrap = host.querySelector('.ins-table-wrap');
    if (wrap) wrap.scrollLeft = left;
    if (trigger) {
      const selector = `button[data-action="${trigger.dataset['action']}"][data-key="${CSS.escape(trigger.dataset['key'] ?? '')}"]`;
      host.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true });
    }
    this.scheduleSectionUpdate();
  }

  private onChange(e: Event): void {
    const t = e.target as HTMLSelectElement;
    if (t.id === 'insOpeningMin') {
      this.openingFilter.minimum = Number(t.value);
      this.paintOpenings();
      return;
    }
    const key = t.dataset['insFilter'];
    if (!key) return;
    this.filters = { ...this.filters, [key]: t.value } as InsightsFilters;
    this.syncFilterControls();
    this.queue?.stop();
    this.queue = null;
    void this.load();
  }

  private async changeAccuracyMethod(method: AccuracyMethod): Promise<void> {
    if (this.accuracySaving || (method !== 'lichess' && method !== 'chess_com_style') || method === this.accuracyMethod) return;
    this.accuracySaving = true;
    this.paintAccuracyMethod();
    try {
      if (await this.deps.updateAccuracyMethod(method)) await this.load(method);
    } finally {
      this.accuracySaving = false;
      this.paintAccuracyMethod();
    }
  }

  private syncFilterControls(): void {
    this.host.querySelectorAll<HTMLSelectElement>('select[data-ins-filter]').forEach((sel) => {
      sel.value = String(this.filters[sel.dataset['insFilter'] as keyof InsightsFilters] ?? '');
    });
  }

  private onClick(e: MouseEvent): void {
    const target = e.target as HTMLElement;
    const chart = this.chartAt(target);
    if (chart) {
      if (target.closest('.ins-tip')) {
        if (chart.host.dataset['game']) this.openGame(chart.host.dataset['game']);
        return;
      }
      if (!target.closest('a, button')) {
        const rect = chart.host.getBoundingClientRect();
        const p = nearestPoint(chart.draw.points, e.clientX - rect.left);
        const index = p ? chart.draw.points.indexOf(p) : -1;
        if (index >= 0) this.transitionChart(chart, { type: 'click', index });
        return;
      }
    }
    const link = target.closest<HTMLElement>('a[data-ins-view]');
    // A modified click opens the address elsewhere and leaves this view as it is.
    if (link && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey) {
      const section = link.dataset['insTarget'] ?? null;
      if (link.dataset['insView'] !== this.view) this.followed = { target: section };
      else if (section) {
        e.preventDefault();
        this.jumpTo(section);
      }
      return;
    }
    const jump = target.closest<HTMLElement>('[data-ins-jump]');
    if (jump) {
      e.preventDefault();
      this.jumpTo(jump.dataset['insJump'] as string);
      return;
    }
    const el = target.closest<HTMLElement>('[data-action]');
    if (!el) return;
    const action = el.dataset['action'];
    switch (action) {
      case 'reload':
        void this.load();
        break;
      case 'go-import':
        this.deps.go({ name: 'import' });
        break;
      case 'reset-filters':
        this.filters = { ...DEFAULT_INSIGHTS_FILTERS };
        this.syncFilterControls();
        void this.load();
        break;
      case 'analyse-rest':
        this.analyseRest();
        break;
      case 'stop-analyse':
        this.queue?.stop();
        this.render();
        break;
      case 'accuracy-method':
        void this.changeAccuracyMethod(el.dataset['method'] as AccuracyMethod);
        break;
      case 'accuracy-tab':
        this.speedTab = toggleHighlight(this.speedTab, el.dataset['series'] ?? '');
        this.renderSpeedToggle(el);
        break;
      case 'rating-tab':
        this.ratingTab = toggleHighlight(this.ratingTab, el.dataset['series'] ?? '');
        this.renderSpeedToggle(el);
        break;
      case 'train-claim': {
        this.trainClaim(el.dataset['id']);
        break;
      }
      case 'train-opening': {
        const row = this.report?.trends.openings.find((item) => `${item.color}:${item.name}` === el.dataset['key']);
        if (row) this.train({ title: row.name, color: row.color, phase: 'opening',
          gameIds: [...new Set([...row.example_ids, ...row.game_ids])] });
        break;
      }
      case 'train-position': {
        const position = this.report?.recurring_positions?.find((item) => item.fen === el.dataset['fen']);
        if (position) this.train({
          title: tr('insights.recurringPosition'),
          position: { fen: position.fen, color: position.fen.split(' ')[1] === 'b' ? 'b' : 'w' },
          gameIds: position.choices.flatMap((choice) => choice.examples.map((example) => example.game_id)),
        });
        break;
      }
      case 'reset-openings': {
        this.openingFilter = { ...ALL_OPENINGS };
        this.openingSort = { ...DEFAULT_OPENING_SORT };
        const search = this.els.body.querySelector<HTMLInputElement>('#insOpeningSearch');
        const minimum = this.els.body.querySelector<HTMLSelectElement>('#insOpeningMin');
        if (search) search.value = '';
        if (minimum) minimum.value = String(ALL_OPENINGS.minimum);
        this.paintOpenings();
        search?.focus();
        break;
      }
      case 'sort-openings':
        this.openingSort = nextSort(this.openingSort, el.dataset['key'] as OpeningSortKey);
        this.paintOpenings(el);
        break;
      case 'toggle-opening': {
        const key = `op:${el.dataset['key']}`;
        if (!this.expanded.delete(key)) this.expanded.add(key);
        this.paintOpenings(el);
        break;
      }
      case 'toggle-games':
        this.toggle(`cl:${el.dataset['id']}`);
        break;
      case 'toggle-brilliants':
        this.toggle('brilliants:all');
        break;
      case 'toggle-motif':
        this.toggle(`motif:${el.dataset['key']}`);
        break;
      case 'toggle-ladder':
        this.toggle(`ladder:${el.dataset['key']}`);
        break;
      case 'toggle-band':
        this.toggle(`band:${el.dataset['key']}`);
        break;
      case 'claim-filter':
        this.claimFilter = (el.dataset['filter'] as ClaimFilter) ?? 'all';
        this.render();
        this.els.body.querySelector<HTMLElement>(`[data-action="claim-filter"][data-filter="${this.claimFilter}"]`)?.focus({ preventScroll: true });
        break;
    }
  }

  private trainClaim(id: string | undefined): void {
    const claim = this.report?.claims.find((item) => item.id === id);
    if (claim) this.train(claimFocus(claim));
  }

  private train(focus: TrainingFocus): void {
    focusToday(focus);
    this.deps.go({ name: 'train', section: 'today' });
  }

  /* ---------------------------------------------------------- section nav */

  /** Height of the section list when it sticks across the top (narrow windows), else 0. */
  private stickyNavHeight(): number {
    const nav = this.els.body.querySelector<HTMLElement>('.ins-nav');
    if (!nav || getComputedStyle(nav).flexDirection !== 'row') return 0;
    // Measured to its bottom edge, so the body's own padding above a stuck list is included.
    return Math.max(0, nav.getBoundingClientRect().bottom - this.els.body.getBoundingClientRect().top);
  }

  private jumpTo(id: string, behavior: ScrollBehavior = scrollBehavior()): void {
    const body = this.els.body;
    const el = body.querySelector<HTMLElement>(`#ins-s-${CSS.escape(id)}`);
    if (!el) return;
    // Scroll only the report body: scrollIntoView would also move the view and carry the
    // header and filters off screen.
    body.scrollTo({
      top: sectionScrollTop({
        cardTop: el.getBoundingClientRect().top,
        bodyTop: body.getBoundingClientRect().top,
        scrollTop: body.scrollTop,
        maxScroll: Math.max(0, body.scrollHeight - body.clientHeight),
        stickyOffset: this.stickyNavHeight(),
        gap: 12,
      }),
      behavior,
    });
    this.markSection(id);
    const heading = el.querySelector<HTMLElement>('h2');
    if (heading) {
      heading.tabIndex = -1;
      heading.focus({ preventScroll: true });
    }
  }

  private markSection(id: string): void {
    this.section = id;
    this.els.body.querySelectorAll<HTMLElement>('.ins-nav a').forEach((a) => {
      const on = a.dataset['insJump'] === id;
      a.classList.toggle('is-current', on);
      if (on) {
        a.setAttribute('aria-current', 'true');
        // Keep the highlighted chip in view when the list scrolls sideways.
        const nav = a.parentElement;
        if (nav && nav.scrollWidth > nav.clientWidth) nav.scrollTo({ left: a.offsetLeft - nav.clientWidth / 2 + a.offsetWidth / 2 });
      } else a.removeAttribute('aria-current');
    });
  }

  private scheduleSectionUpdate(): void {
    if (this.scrollFrame != null) return;
    this.scrollFrame = requestAnimationFrame(() => {
      this.scrollFrame = null;
      const body = this.els.body;
      const anchors = [...body.querySelectorAll<HTMLElement>('.ins-anchor')];
      if (anchors.length === 0) return;
      const edge = body.getBoundingClientRect().top + this.stickyNavHeight() + 16;
      const tops = anchors.map((a) => ({ id: a.dataset['insSection'] as string, top: a.getBoundingClientRect().top }));
      const id = currentSection(tops, edge, body.scrollTop + body.clientHeight >= body.scrollHeight - 2);
      if (id && id !== this.section) this.markSection(id);
    });
  }

  private toggle(key: string): void {
    if (this.expanded.has(key)) this.expanded.delete(key);
    else this.expanded.add(key);
    const focus = document.activeElement instanceof HTMLElement ? document.activeElement.dataset['key'] ?? document.activeElement.dataset['id'] : undefined;
    this.render();
    if (focus) this.els.body.querySelector<HTMLElement>(`[data-key="${CSS.escape(focus)}"], [data-action="toggle-games"][data-id="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  }

  /* --------------------------------------------------------- analyse the rest */

  private analyseRest(): void {
    const r = this.report;
    if (!r || r.unanalysed_ids.length === 0) return;
    this.queue?.stop();
    const ids = r.unanalysed_ids;
    this.queue = new AnalyseQueue(
      ids,
      (id) => this.deps.source.requestAnalysis(id),
      () => {
        this.paintAnalysed();
        if (this.queue && !this.queue.running) this.scheduleRefresh(250);
      },
    );
    this.queue.start();
    this.render();
    this.deps.toast(tr('insights.analysingInTheBackground', { length: formatNumber(ids.length), value: ids.length === 1 ? tr('insights.game') : tr('insights.games') }));
  }

  private onProgress(p: AnalysisProgress): void {
    this.queue?.onProgress(p);
    if (p.index == null && (p.status === 'complete' || p.status === 'partial')) {
      this.dirty = true;
      if (this.active && this.report) this.scheduleRefresh(REFRESH_DEBOUNCE_MS);
    }
  }

  private scheduleRefresh(ms: number): void {
    if (this.refreshTimer != null) window.clearTimeout(this.refreshTimer);
    this.refreshTimer = window.setTimeout(() => {
      this.refreshTimer = null;
      if (this.active) void this.load();
    }, ms);
  }
}
