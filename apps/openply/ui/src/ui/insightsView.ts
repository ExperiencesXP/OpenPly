import type { AnalysisProgress, AppSource } from '../data/appTypes';
import type { InsightsReport } from '../data/insightsTypes';
import { engineHealth } from '../logic/engine';
import {
  AnalyseQueue,
  DEFAULT_INSIGHTS_FILTERS,
  DEFAULT_OPENING_SORT,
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
import type { Route } from '../logic/router';
import type { LiveModel } from '../state/live';
import { drawLineChart, nearestPoint, speedColor, type ChartDraw, type ChartPoint } from './insightsCharts';
import { renderAnalysedBar, renderBody, renderFilters, type RenderState } from './insightsRender';
import { escapeHtml } from './icons';

interface Deps {
  source: AppSource;
  live: LiveModel;
  go(route: Route): void;
  toast(message: string): void;
}

/** Reports older than this are recomputed when the screen is shown again. */
const STALE_MS = 15_000;
/** After a game finishes analysing, wait this long (and for more finishes) before refreshing. */
const REFRESH_DEBOUNCE_MS = 1800;

interface ChartRuntime {
  host: HTMLElement;
  id: 'accuracy' | 'rating';
  draw: ChartDraw;
  index: number;
}

/**
 * The Insights screen: header with filters and the analysed count, then the report. All markup comes
 * from `insightsRender.ts`; this class owns the data lifecycle, the analyse-the-rest queue, the
 * charts (drawn at the frame width and redrawn when it changes) and event delegation.
 */
export class InsightsView {
  private filters: InsightsFilters = { ...DEFAULT_INSIGHTS_FILTERS };
  private report: InsightsReport | null = null;
  private error: string | null = null;
  private loading = false;
  private refreshing = false;
  private version = 0;
  private loadedAt = 0;
  private dirty = false;
  private active = false;
  private openingSort: OpeningSort = { ...DEFAULT_OPENING_SORT };
  private claimFilter: ClaimFilter = 'all';
  private expanded = new Set<string>();
  private speedTab = '';
  private ratingTab = '';
  private queue: AnalyseQueue | null = null;
  private engineReady = true;
  private refreshTimer: number | null = null;
  private charts: ChartRuntime[] = [];
  private resizeObserver: ResizeObserver | null = null;
  private lastWidth = 0;
  private pendingScroll: string | null = null;

  private els!: { head: HTMLElement; filters: HTMLElement; analysed: HTMLElement; body: HTMLElement };

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: Deps,
  ) {
    this.build();
    deps.live.on((p) => this.onProgress(p));
  }

  /* ------------------------------------------------------------------ build */

  private build(): void {
    this.host.innerHTML = `
      <header class="view-head ins-head">
        <div class="vh-title"><h1 id="insTitle" tabindex="-1">Insights</h1><span class="lib-count" id="insCount" aria-live="polite"></span></div>
      </header>
      <div class="ins-tools" id="insTools">
        <div class="ins-filters" id="insFilters" role="group" aria-label="Filters"></div>
        <div id="insAnalysed"></div>
      </div>
      <div class="view-body ins-body" id="insBody" tabindex="-1" aria-live="polite" aria-busy="false"></div>`;
    const q = <T extends HTMLElement>(sel: string) => this.host.querySelector<T>(sel) as T;
    this.els = { head: q('.ins-head'), filters: q('#insFilters'), analysed: q('#insAnalysed'), body: q('#insBody') };
    this.host.setAttribute('aria-labelledby', 'insTitle');
    this.els.filters.innerHTML = renderFilters(this.filters);

    this.host.addEventListener('click', (e) => this.onClick(e));
    this.host.addEventListener('change', (e) => this.onChange(e));
    this.els.body.addEventListener('pointermove', (e) => this.onChartPointer(e));
    this.els.body.addEventListener('pointerleave', () => this.hideCursor());
    this.els.body.addEventListener('keydown', (e) => this.onChartKey(e));
    this.els.body.addEventListener('focusout', (e) => {
      if ((e.target as HTMLElement).closest('.ins-chart')) this.hideCursor();
    });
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

  setActive(active: boolean): void {
    this.active = active;
    if (!active) return;
    if (!this.report && !this.loading) void this.load();
    else if (this.dirty || Date.now() - this.loadedAt > STALE_MS) void this.load();
    else this.drawCharts();
    void this.checkEngine();
  }

  /** Games were imported, synced or analysed elsewhere. */
  invalidate(): void {
    this.dirty = true;
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#insTitle')?.focus({ preventScroll: true });
  }

  /* -------------------------------------------------------------------- data */

  private async load(): Promise<void> {
    const ticket = ++this.version;
    this.loading = true;
    this.refreshing = this.report != null;
    this.error = null;
    this.els.body.setAttribute('aria-busy', 'true');
    this.render();
    try {
      const wire = wireFilter(this.filters, Date.now(), new Date().getTimezoneOffset());
      const report = await this.deps.source.getInsights(wire);
      if (ticket !== this.version) return;
      this.report = report;
      this.loadedAt = Date.now();
      this.dirty = false;
      this.pickTabs(report);
    } catch (e) {
      if (ticket !== this.version) return;
      this.error = e instanceof Error ? e.message : String(e);
    }
    this.loading = false;
    this.refreshing = false;
    this.els.body.setAttribute('aria-busy', 'false');
    this.render();
  }

  /** The speed with the most points opens first; a tab that no longer exists falls back to it. */
  private pickTabs(r: InsightsReport): void {
    const best = (series: { speed: string; points: unknown[] }[]): string =>
      [...series].sort((a, b) => b.points.length - a.points.length)[0]?.speed ?? '';
    if (!r.trends.accuracy.some((s) => s.speed === this.speedTab)) this.speedTab = best(r.trends.accuracy);
    if (!r.trends.rating.some((s) => s.speed === this.ratingTab)) this.ratingTab = best(r.trends.rating);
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
      kind: viewKind(r, this.loading, this.error),
      error: this.error,
      refreshing: this.refreshing,
      filters: this.filters,
      openingSort: this.openingSort,
      claimFilter: this.claimFilter,
      expanded: this.expanded,
      speedTab: this.speedTab,
      ratingTab: this.ratingTab,
      analyse: q
        ? { running: q.running, finished: q.finished, failed: q.failed, total: q.total, pending: q.pending }
        : null,
      engineReady: this.engineReady,
      now: Date.now(),
    };
  }

  private render(): void {
    const s = this.state();
    const body = this.els.body;
    const top = body.scrollTop;
    body.innerHTML = renderBody(s);
    body.dataset['state'] = s.kind;
    this.host.dataset['state'] = s.kind;
    body.scrollTop = top;
    this.paintAnalysed();
    const count = this.host.querySelector<HTMLElement>('#insCount');
    if (count) {
      const r = this.report;
      count.textContent = r && r.games_considered > 0 ? `${r.games_considered.toLocaleString('en-US')} ${r.games_considered === 1 ? 'game' : 'games'}` : '';
    }
    this.host.querySelector<HTMLElement>('#insTools')?.toggleAttribute('hidden', s.kind === 'empty-archive');
    this.drawCharts();
    if (this.pendingScroll) {
      const id = this.pendingScroll;
      this.pendingScroll = null;
      const el = body.querySelector<HTMLElement>(`[data-claim="${CSS.escape(id)}"]`);
      el?.scrollIntoView({ block: 'start', behavior: 'smooth' });
      el?.classList.add('is-flash');
      window.setTimeout(() => el?.classList.remove('is-flash'), 1800);
    }
  }

  private paintAnalysed(): void {
    this.els.analysed.innerHTML = renderAnalysedBar(this.state());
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
      const active = accuracy ? this.speedTab : this.ratingTab;
      const draw = drawLineChart(series, {
        width,
        height: width < 520 ? 200 : 232,
        fmtY: (v) => (accuracy ? `${Math.round(v)}` : `${Math.round(v)}`),
        label: accuracy ? 'Accuracy per game over time' : 'Rating over time',
        active,
        ...(accuracy ? { yMax: 100 } : {}),
      });
      frame.innerHTML = draw.svg;
      host.tabIndex = 0;
      host.setAttribute('aria-label', `${accuracy ? 'Accuracy' : 'Rating'} chart. Arrow keys move between games, Enter opens the game.`);
      this.charts.push({ host, id, draw, index: -1 });
    }
  }

  /* ------------------------------------------------------------ chart cursor */

  private chartAt(target: EventTarget | null): ChartRuntime | undefined {
    const host = (target as HTMLElement | null)?.closest<HTMLElement>('.ins-chart');
    return host ? this.charts.find((c) => c.host === host) : undefined;
  }

  private onChartPointer(e: PointerEvent): void {
    const chart = this.chartAt(e.target);
    if (!chart) return;
    const rect = chart.host.getBoundingClientRect();
    const p = nearestPoint(chart.draw.points, e.clientX - rect.left);
    if (p) this.showCursor(chart, p);
  }

  private onChartKey(e: KeyboardEvent): void {
    const chart = this.chartAt(e.target);
    if (!chart || (e.target as HTMLElement) !== chart.host) return;
    const pts = chart.draw.points;
    if (pts.length === 0) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      const step = e.shiftKey ? 10 : 1;
      let i = chart.index < 0 ? pts.length - 1 : chart.index;
      if (e.key === 'ArrowLeft') i -= step;
      else if (e.key === 'ArrowRight') i += step;
      else i = e.key === 'Home' ? 0 : pts.length - 1;
      i = Math.max(0, Math.min(pts.length - 1, i));
      chart.index = i;
      this.showCursor(chart, pts[i] as ChartPoint);
    } else if (e.key === 'Enter' && chart.index >= 0) {
      e.preventDefault();
      this.openGame((pts[chart.index] as ChartPoint).gameId);
    }
  }

  private showCursor(chart: ChartRuntime, p: ChartPoint): void {
    chart.index = chart.draw.points.indexOf(p);
    const cursor = chart.host.querySelector<SVGGElement>('.ch-cursor');
    const tip = chart.host.querySelector<HTMLElement>('.ins-tip');
    if (!cursor || !tip) return;
    cursor.removeAttribute('hidden');
    const line = cursor.querySelector<SVGLineElement>('.ch-cursor-line');
    const dot = cursor.querySelector<SVGCircleElement>('.ch-cursor-dot');
    line?.setAttribute('x1', String(p.x));
    line?.setAttribute('x2', String(p.x));
    dot?.setAttribute('cx', String(p.x));
    dot?.setAttribute('cy', String(p.y));
    dot?.setAttribute('fill', speedColor(p.series));
    const brief = this.report?.games[p.gameId];
    const accuracy = chart.id === 'accuracy';
    tip.innerHTML = `<b>${accuracy ? `${p.value.toFixed(1)}%` : Math.round(p.value)}</b><span>${accuracy ? `average ${p.rolling.toFixed(1)}%` : `average ${Math.round(p.rolling)}`}</span><small>${escapeHtml(formatPlayed(p.t))}${brief ? ` \u00b7 ${escapeHtml(briefLabel(brief, p.gameId))}` : ''}</small><small class="ins-tip-go">Click to open the game</small>`;
    tip.hidden = false;
    const w = chart.host.clientWidth;
    const tw = tip.offsetWidth;
    const left = Math.max(4, Math.min(w - tw - 4, p.x - tw / 2));
    tip.style.left = `${left}px`;
    tip.style.top = `${Math.max(0, p.y - tip.offsetHeight - 14)}px`;
    chart.host.dataset['game'] = p.gameId;
  }

  private hideCursor(): void {
    for (const c of this.charts) {
      c.host.querySelector('.ch-cursor')?.setAttribute('hidden', '');
      const tip = c.host.querySelector<HTMLElement>('.ins-tip');
      if (tip) tip.hidden = true;
      delete c.host.dataset['game'];
    }
  }

  private openGame(id: string): void {
    this.deps.go({ name: 'review', gameId: id });
  }

  /* ------------------------------------------------------------------ events */

  private onChange(e: Event): void {
    const t = e.target as HTMLSelectElement;
    const key = t.dataset['insFilter'];
    if (!key) return;
    this.filters = { ...this.filters, [key]: t.value } as InsightsFilters;
    this.syncFilterControls();
    this.queue?.stop();
    this.queue = null;
    void this.load();
  }

  private syncFilterControls(): void {
    this.host.querySelectorAll<HTMLSelectElement>('select[data-ins-filter]').forEach((sel) => {
      sel.value = String(this.filters[sel.dataset['insFilter'] as keyof InsightsFilters] ?? '');
    });
  }

  private onClick(e: MouseEvent): void {
    const target = e.target as HTMLElement;
    const chart = target.closest<HTMLElement>('.ins-chart');
    if (chart && !target.closest('a, button') && chart.dataset['game']) {
      this.openGame(chart.dataset['game']);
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
        this.paintAnalysed();
        break;
      case 'accuracy-tab':
        this.speedTab = el.dataset['speed'] ?? this.speedTab;
        this.render();
        break;
      case 'rating-tab':
        this.ratingTab = el.dataset['speed'] ?? this.ratingTab;
        this.render();
        break;
      case 'sort-openings':
        this.openingSort = nextSort(this.openingSort, el.dataset['key'] as OpeningSortKey);
        this.render();
        break;
      case 'toggle-opening':
        this.toggle(`op:${el.dataset['key']}`);
        break;
      case 'toggle-games':
        this.toggle(`cl:${el.dataset['id']}`);
        break;
      case 'claim-filter':
        this.claimFilter = (el.dataset['filter'] as ClaimFilter) ?? 'all';
        this.render();
        break;
      case 'goto-claim':
        this.claimFilter = 'all';
        this.pendingScroll = el.dataset['id'] ?? null;
        this.expanded.add(`cl:${el.dataset['id']}`);
        this.render();
        break;
    }
  }

  private toggle(key: string): void {
    if (this.expanded.has(key)) this.expanded.delete(key);
    else this.expanded.add(key);
    const focus = document.activeElement instanceof HTMLElement ? document.activeElement.dataset['key'] ?? document.activeElement.dataset['id'] : undefined;
    this.render();
    if (focus) this.els.body.querySelector<HTMLElement>(`[data-key="${CSS.escape(focus)}"], [data-id="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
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
    this.deps.toast(`Analysing ${ids.length.toLocaleString('en-US')} ${ids.length === 1 ? 'game' : 'games'} in the background`);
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
