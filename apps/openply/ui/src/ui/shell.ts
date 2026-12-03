import type { AppSource, DeepLinkEvent, EngineStatus, Unsubscribe, UpdaterStatus } from '../data/appTypes';
import { baseName, engineHealth } from '../logic/engine';
import { formatRoute, parseRoute, routeFromDeepLink, type Route, type RouteName } from '../logic/router';
import { AccountsModel } from '../state/accounts';
import { LiveModel } from '../state/live';
import { QueueModel } from '../state/queue';
import { AnalysisView } from './analysisView';
import { escapeHtml, icons } from './icons';
import { ImportView } from './importView';
import { InsightsView } from './insightsView';
import { insightsIcon } from './insightsIcon';
import { LibraryView } from './library';
import { PlayerView } from './playerView';
import { ReviewApp } from './reviewApp';
import { SettingsView } from './settingsView';
import { TrainView } from './train';
import { trainIcon } from './train/icon';

const NAV_BAR_BELOW = 720;

const TITLES: Record<RouteName, string> = {
  library: 'Library',
  player: 'Player',
  insights: 'Insights',
  train: 'Train',
  analysis: 'Analysis',
  review: 'Review',
  import: 'Import',
  settings: 'Settings',
};

/**
 * The app frame: a navigation rail (a bottom bar on narrow windows) and the screens. It owns
 * routing, the deep-link handler and the models the screens share.
 */
export class Shell {
  readonly live: LiveModel;
  readonly queue: QueueModel;
  readonly accounts: AccountsModel;
  readonly review: ReviewApp;
  private library!: LibraryView;
  private player!: PlayerView;
  private importView!: ImportView;
  private insights!: InsightsView;
  private train!: TrainView;
  private analysis!: AnalysisView;
  private settings!: SettingsView;
  private route: Route = { name: 'library' };
  private pending: Route | null = null;
  private engine: EngineStatus | null = null;
  private engineTimer: number | null = null;
  private views = new Map<RouteName, HTMLElement>();
  private first = true;
  private unlistenDeep: (() => void) | null = null;
  private unlistenUpdater: Unsubscribe | null = null;
  private lastReadyNotified: string | null = null;

  constructor(
    private readonly host: HTMLElement,
    readonly source: AppSource,
  ) {
    this.live = new LiveModel(source);
    this.queue = new QueueModel(source, this.live);
    this.accounts = new AccountsModel(source);
    host.innerHTML = `
      <div class="shell" id="shell" data-nav="rail" data-route="library">
        <nav class="nav" id="nav" aria-label="Main">
          <a class="nav-logo" href="#/library" aria-label="OpenPly, Library">${icons.logo(30)}</a>
          <ul class="nav-list">
            <li><a class="nav-item" data-nav-route="library" href="#/library">${icons.library(22)}<span>Library</span><b class="nav-badge" id="navQueue" hidden aria-hidden="true"></b></a></li>
            <li><a class="nav-item" data-nav-route="insights" href="#/insights">${insightsIcon(22)}<span>Insights</span></a></li>
            <li><a class="nav-item" data-nav-route="train" href="#/train">${trainIcon(22)}<span>Train</span></a></li>
            <li><a class="nav-item" data-nav-route="analysis" href="#/analysis">${icons.analysis(22)}<span>Analysis</span></a></li>
            <li id="navReviewItem" class="nav-review" hidden><a class="nav-item" data-nav-route="review" id="navReview" href="#/library">${icons.board(22)}<span>Review</span></a><button class="nav-close" id="navReviewClose" aria-label="Close the review" title="Close the review">${icons.close(12)}</button></li>
            <li><a class="nav-item" data-nav-route="import" href="#/import">${icons.importIcon(22)}<span>Import</span></a></li>
            <li><a class="nav-item" data-nav-route="settings" href="#/settings">${icons.gear(22)}<span>Settings</span><i class="nav-dot" id="navUpdateDot" hidden aria-hidden="true"></i></a></li>
          </ul>
          <div class="nav-foot"><button class="nav-engine" id="navEngine" data-health="missing" aria-label="Engine status" title="Engine status" aria-haspopup="dialog" aria-expanded="false" aria-controls="engPop">${icons.cpu(18)}<i class="eng-dot" aria-hidden="true"></i></button>
            <div class="eng-pop" id="engPop" role="dialog" aria-label="Engine" hidden></div></div>
        </nav>
        <div class="views" id="views">
          <section class="view" id="view-library" data-view="library" hidden></section>
          <section class="view" id="view-player" data-view="player" hidden></section>
          <section class="view" id="view-insights" data-view="insights" hidden></section>
          <section class="view" id="view-train" data-view="train" hidden></section>
          <section class="view" id="view-analysis" data-view="analysis" hidden aria-label="Analysis board"></section>
          <section class="view" id="view-review" data-view="review" hidden aria-label="Review"></section>
          <section class="view" id="view-import" data-view="import" hidden></section>
          <section class="view" id="view-settings" data-view="settings" hidden></section>
        </div>
      </div>`;
    for (const name of ['library', 'player', 'insights', 'train', 'analysis', 'review', 'import', 'settings'] as const) {
      this.views.set(name, host.querySelector<HTMLElement>(`#view-${name}`) as HTMLElement);
    }
    const nav = {
      go: (r: Route) => this.navigate(r),
      closed: () => this.onReviewClosed(),
      ownershipChanged: () => {
        this.library.reload();
        this.insights.invalidate();
        this.player.refresh();
      },
    };
    this.review = new ReviewApp(this.view('review'), source, this.live, nav);
    this.review.start();
    const toast = (m: string) => this.review.ctl.toast(m);
    this.library = new LibraryView(this.view('library'), {
      source,
      live: this.live,
      queue: this.queue,
      accounts: this.accounts,
      go: (r) => this.navigate(r),
      toast,
      onGameEdited: (id) => {
        if (this.review.openGameId === id || this.review.store.state.bundle?.game.id === id) this.review.close();
        this.insights.invalidate();
      },
      getAccuracyMethod: () => this.review.store.state.settings.accuracy_method,
      getSettings: () => this.review.store.state.settings,
    });
    this.player = new PlayerView(this.view('player'), source, this.accounts, (route) => this.navigate(route), () => this.insights.invalidate());
    this.importView = new ImportView(this.view('import'), {
      source,
      accounts: this.accounts,
      go: (r) => this.navigate(r),
      gamesChanged: () => {
        this.library.reload();
        this.insights.invalidate();
        this.player.refresh();
      },
      toast,
    });
    this.insights = new InsightsView(this.view('insights'), {
      source,
      live: this.live,
      go: (r) => this.navigate(r),
      toast,
      getAccuracyMethod: () => this.review.store.state.settings.accuracy_method,
      getClassLabels: () => this.review.store.state.settings.class_labels,
      updateAccuracyMethod: (accuracy_method) => this.review.ctl.updateSettings({ accuracy_method }),
    });
    this.train = new TrainView(this.view('train'), {
      source,
      go: (r) => this.navigate(r),
      toast,
    });
    this.analysis = new AnalysisView(this.view('analysis'), {
      source,
      go: (r) => this.navigate(r),
      toast,
      getSettings: () => this.review.store.state.settings,
      saveExplorerToken: async (token) => this.review.ctl.updateSettings({ lichess_explorer_token: token }),
    });
    this.settings = new SettingsView(this.view('settings'), {
      source,
      ctl: this.review.ctl,
      accounts: this.accounts,
      live: this.live,
      go: (r) => this.navigate(r),
    });
  }

  private view(name: RouteName): HTMLElement {
    return this.views.get(name) as HTMLElement;
  }

  async start(): Promise<void> {
    const shell = this.shellEl();
    this.onResize();
    new ResizeObserver(() => this.onResize()).observe(this.host);
    window.addEventListener('hashchange', () => this.onHash());
    this.live.on(() => this.scheduleEngine());
    this.queue.subscribe(() => this.updateQueueBadge());
    this.accounts.subscribe(() => undefined);
    this.queue.subscribe(() => this.renderEnginePop());
    this.bindNav();
    void this.accounts.refresh();
    void this.refreshEngine();
    this.unlistenDeep = await this.source.onDeepLink((link) => this.onDeepLink(link)).catch(() => null);
    if (this.source.onUpdaterStatus) {
      this.unlistenUpdater = await this.source.onUpdaterStatus((status) => this.onUpdaterStatus(status)).catch(() => null);
    }
    void this.source.onWatchedPgnUpdate?.((event) => {
      if (event.games_changed) {
        void this.library.reload();
        this.insights.invalidate();
      }
    }).catch(() => undefined);
    await this.review.ctl.initSettings();
    document.documentElement.dataset['theme'] = this.review.store.state.settings.theme;
    this.apply(parseRoute(location.hash), false);
    shell.dataset['ready'] = 'true';
    document.documentElement.dataset['ready'] = 'true';
    if (this.review.store.state.settings.update_check_on_startup === true) {
      void this.checkUpdatesOnStartup();
    }
  }

  private shellEl(): HTMLElement {
    return this.host.querySelector<HTMLElement>('#shell') as HTMLElement;
  }

  /* ---------------------------------------------------------------- routing */

  navigate(route: Route): void {
    const target = formatRoute(route);
    this.pending = route;
    if (location.hash === target) {
      // Same address (for example a deep link that only differs in its pre-filled PGN).
      this.apply(route, true);
      return;
    }
    location.hash = target;
  }

  private onHash(): void {
    const parsed = parseRoute(location.hash);
    const pending = this.pending;
    this.pending = null;
    this.apply(pending && formatRoute(pending) === formatRoute(parsed) ? pending : parsed, true);
  }

  /** The open game was closed: drop its tab and leave the review screen. */
  private onReviewClosed(): void {
    if (this.route.name === 'review') this.navigate({ name: 'library' });
    else this.updateNav();
  }

  private bindNav(): void {
    this.host.querySelector('#navReviewClose')?.addEventListener('click', (e) => {
      e.preventDefault();
      this.review.close();
    });
    const button = this.host.querySelector<HTMLElement>('#navEngine') as HTMLElement;
    const pop = this.host.querySelector<HTMLElement>('#engPop') as HTMLElement;
    button.addEventListener('click', () => this.toggleEnginePop(pop.hidden !== false));
    pop.addEventListener('click', (e) => void this.onEngineAction(e));
    document.addEventListener('pointerdown', (e) => {
      if (pop.hidden) return;
      const t = e.target as Node;
      if (!pop.contains(t) && !button.contains(t)) this.toggleEnginePop(false);
    });
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && !pop.hidden) {
        this.toggleEnginePop(false);
        button.focus();
      }
    });
  }

  private apply(route: Route, focus: boolean): void {
    this.route = route;
    const shell = this.shellEl();
    shell.dataset['route'] = route.name;
    for (const [name, el] of this.views) el.hidden = name !== route.name;
    this.review.setActive(route.name === 'review');
    if (route.name === 'review') this.review.open(route.gameId, route.ply);
    this.library.setActive(route.name === 'library', route);
    this.player.setActive(route.name === 'player' ? route : null);
    this.insights.setActive(route.name === 'insights');
    this.train.setActive(route.name === 'train', route.name === 'train' ? route : undefined);
    if (route.name === 'train' && route.section === 'practice' && route.repertoireId) {
      window.dispatchEvent(new CustomEvent('openply:practice', { detail: { repertoireId: route.repertoireId } }));
    }
    this.analysis.setActive(route.name === 'analysis', route.name === 'analysis' ? route : undefined);
    this.settings.setActive(route.name === 'settings', route.name === 'settings' ? route : undefined);
    if (route.name === 'import') this.importView.apply(route);
    this.updateNav();
    document.title = `${TITLES[route.name]} \u00b7 OpenPly`;
    if (focus && !this.first) {
      // Keyboard and screen-reader users land on the new screen's heading.
      if (route.name === 'library') this.library.focusTitle();
      else if (route.name === 'player') this.player.focusTitle();
      else if (route.name === 'import') this.importView.focusTitle();
      else if (route.name === 'insights') this.insights.focusTitle();
      else if (route.name === 'train') this.train.focusTitle();
      else if (route.name === 'analysis') this.analysis.focusTitle();
      else if (route.name === 'settings' && !route.section) this.settings.focusTitle();
    }
    this.first = false;
  }

  private updateNav(): void {
    const route = this.route;
    const openId = this.review.openGameId;
    const item = this.host.querySelector<HTMLElement>('#navReviewItem') as HTMLElement;
    const link = this.host.querySelector<HTMLAnchorElement>('#navReview') as HTMLAnchorElement;
    item.hidden = !openId;
    if (openId) link.href = formatRoute({ name: 'review', gameId: openId });
    this.host.querySelectorAll<HTMLElement>('[data-nav-route]').forEach((a) => {
      const on = a.dataset['navRoute'] === route.name;
      if (on) a.setAttribute('aria-current', 'page');
      else a.removeAttribute('aria-current');
    });
  }

  private onDeepLink(link: DeepLinkEvent): void {
    this.navigate(routeFromDeepLink(link));
  }

  /* ------------------------------------------------------------------ layout */

  private onResize(): void {
    const narrow = this.host.clientWidth < NAV_BAR_BELOW;
    this.shellEl().dataset['nav'] = narrow ? 'bar' : 'rail';
  }

  /* ------------------------------------------------------------------ engine */

  private scheduleEngine(): void {
    if (this.engineTimer != null) return;
    this.engineTimer = window.setTimeout(() => {
      this.engineTimer = null;
      void this.refreshEngine();
    }, 1200);
  }

  private async refreshEngine(): Promise<void> {
    try {
      this.engine = await this.source.engineStatus();
    } catch {
      this.engine = null;
    }
    const b = this.host.querySelector<HTMLElement>('#navEngine');
    if (!b) return;
    const health = engineHealth(this.engine);
    b.dataset['health'] = health;
    const text =
      health === 'missing'
        ? 'No chess engine found. Open Settings to choose one.'
        : health === 'busy'
          ? `${this.engine?.name ?? 'Engine'} is analysing${this.engine && this.engine.queued > 0 ? `, ${this.engine.queued} more queued` : ''}.`
          : `${this.engine?.name ?? 'Engine'} is ready.`;
    b.title = text;
    b.setAttribute('aria-label', text);
    this.renderEnginePop();
  }

  private toggleEnginePop(open: boolean): void {
    const pop = this.host.querySelector<HTMLElement>('#engPop');
    const button = this.host.querySelector<HTMLElement>('#navEngine');
    if (!pop || !button) return;
    pop.hidden = !open;
    button.setAttribute('aria-expanded', String(open));
    if (open) {
      void this.refreshEngine();
      void this.queue.refresh();
      this.renderEnginePop();
      pop.querySelector<HTMLElement>('button, a')?.focus();
    }
  }

  /** The engine panel behind the sidebar button: what the engine is doing and what to do about it. */
  private renderEnginePop(): void {
    const pop = this.host.querySelector<HTMLElement>('#engPop');
    if (!pop || pop.hidden) return;
    const e = this.engine;
    const health = engineHealth(e);
    const name = e?.name ?? (e?.path ? baseName(e.path) : null) ?? (e?.candidates[0] ? 'Engine found' : 'No engine');
    const status = health === 'missing' ? 'Not set up' : health === 'busy' ? 'Analysing' : 'Ready';
    const count = this.queue.count;
    const paused = this.queue.paused;
    const view = this.queue.view();
    const active = e?.active ?? null;
    const queueLine = count === 0
      ? '<p class="eng-pop-muted">No games waiting for analysis.</p>'
      : `<p>${paused ? 'Paused' : 'Analysing'} · ${count} ${count === 1 ? 'game' : 'games'} in the queue${view?.detail ? `<br><small>${escapeHtml(view.detail)}</small>` : ''}</p>`;
    const meter = view && count > 0 ? `<div class="eng-pop-meter" role="progressbar" aria-label="Queue progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(view.fraction * 100)}"><i style="width:${Math.round(view.fraction * 100)}%"></i></div>` : '';
    const queueButtons = count === 0
      ? ''
      : `<div class="eng-pop-row">${paused
          ? `<button class="chip-btn" data-eng="resume">${icons.play(14)}<span>Resume</span></button>`
          : `<button class="chip-btn" data-eng="pause">${icons.pause(14)}<span>Pause</span></button>`}<button class="chip-btn" data-eng="stop">${icons.close(14)}<span>Stop all</span></button>${active ? `<button class="chip-btn" data-eng="open" data-id="${escapeHtml(active)}">${icons.board(14)}<span>Open game</span></button>` : ''}</div>`;
    const facts = e && health !== 'missing'
      ? `<dl class="eng-pop-facts"><div><dt>Threads</dt><dd>${e.threads}</dd></div><div><dt>Hash</dt><dd>${e.hash_mb} MB</dd></div>${e.path ? `<div class="is-wide"><dt>Path</dt><dd title="${escapeHtml(e.path)}">${escapeHtml(baseName(e.path))}</dd></div>` : ''}</dl>`
      : '<p class="eng-pop-muted">OpenPly needs a UCI engine such as Stockfish on this computer to analyse games.</p>';
    pop.innerHTML = `
      <header class="eng-pop-head"><span class="eng-dot" data-health="${health}"></span><div><b>${escapeHtml(name)}</b><small>${status}</small></div></header>
      ${facts}
      <section class="eng-pop-queue"><h3>Analysis queue</h3>${queueLine}${meter}${queueButtons}</section>
      <footer class="eng-pop-foot">
        <button class="chip-btn" data-eng="analysis">${icons.analysis(14)}<span>Analysis board</span></button>
        <button class="chip-btn" data-eng="settings"${health === 'missing' ? ' data-primary' : ''}>${icons.gear(14)}<span>${health === 'missing' ? 'Choose an engine' : 'Engine settings'}</span></button>
      </footer>`;
  }

  private async onEngineAction(event: Event): Promise<void> {
    const el = (event.target as HTMLElement).closest<HTMLElement>('[data-eng]');
    if (!el) return;
    const toast = (m: string) => this.review.ctl.toast(m);
    try {
      switch (el.dataset['eng']) {
        case 'pause': await this.queue.pause(); break;
        case 'resume': await this.queue.resume(); break;
        case 'stop': {
          const n = await this.queue.cancelAll();
          toast(n > 0 ? `Stopped ${n} ${n === 1 ? 'game' : 'games'}` : 'Nothing to stop');
          break;
        }
        case 'open':
          this.toggleEnginePop(false);
          this.navigate({ name: 'review', gameId: el.dataset['id'] as string });
          return;
        case 'analysis':
          this.toggleEnginePop(false);
          this.navigate({ name: 'analysis' });
          return;
        case 'settings':
          this.toggleEnginePop(false);
          this.navigate({ name: 'settings', section: 'engine' });
          return;
      }
    } catch (e) {
      toast(`Engine: ${e instanceof Error ? e.message : String(e)}`);
    }
    await this.queue.refresh();
    await this.refreshEngine();
  }

  /** The Library item carries a small count while games are being analysed (and says so to screen readers). */
  private updateQueueBadge(): void {
    const badge = this.host.querySelector<HTMLElement>('#navQueue');
    const link = this.host.querySelector<HTMLElement>('[data-nav-route="library"]');
    if (!badge || !link) return;
    const n = this.queue.count;
    badge.hidden = n === 0;
    badge.textContent = n > 99 ? '99+' : String(n);
    badge.dataset['paused'] = String(this.queue.paused);
    const note = n === 0 ? '' : this.queue.paused ? `, analysis paused with ${n} ${n === 1 ? 'game' : 'games'} waiting` : `, analysing ${n} ${n === 1 ? 'game' : 'games'}`;
    link.setAttribute('aria-label', `Library${note}`);
    link.title = n === 0 ? '' : this.queue.paused ? `Analysis paused: ${n} ${n === 1 ? 'game' : 'games'} waiting` : `Analysing ${n} ${n === 1 ? 'game' : 'games'}`;
  }

  private onUpdaterStatus(status: UpdaterStatus): void {
    const ready = status.job.phase === 'ready_to_install';
    const available = status.last_check?.status === 'update_available';
    this.updateSettingsBadge(ready ? 'ready' : available ? 'available' : null);
    if (ready) {
      const key = status.job.installer_path ?? status.job.target_label ?? 'ready';
      if (this.lastReadyNotified !== key) {
        this.lastReadyNotified = key;
        if (this.route.name !== 'settings') {
          this.review.ctl.toast('Update ready to install — open Settings → Updates');
        }
      }
    }
  }

  private async checkUpdatesOnStartup(): Promise<void> {
    if (!this.source.updaterCheck) return;
    try {
      const st = this.review.store.state.settings;
      const mode = st.update_mode === 'releases' ? 'releases' : 'branch';
      const branch = st.update_branch?.trim() || 'main';
      const check = await this.source.updaterCheck(mode, branch);
      if (check.status === 'update_available') {
        this.updateSettingsBadge('available');
        const label = check.release?.tag ?? (check.branch_info ? `${check.branch_info.branch} @ ${check.branch_info.remote_short_sha}` : 'update');
        this.review.ctl.toast(`Update available (${label}) — open Settings → Updates`);
      }
    } catch {
      // Silent on startup: never disturb opening the app when offline.
    }
  }

  private updateSettingsBadge(state: 'available' | 'ready' | null): void {
    const dot = this.host.querySelector<HTMLElement>('#navUpdateDot');
    const link = this.host.querySelector<HTMLElement>('[data-nav-route="settings"]');
    if (!dot || !link) return;
    dot.hidden = state === null;
    if (state) dot.dataset['state'] = state;
    else delete dot.dataset['state'];
    const note = state === 'ready'
      ? ', update ready to install'
      : state === 'available'
        ? ', update available'
        : '';
    link.setAttribute('aria-label', `Settings${note}`);
    link.title = state === 'ready' ? 'Update ready to install' : state === 'available' ? 'Update available' : '';
  }

  /** For the browser build's console and the tests. */
  emitDeepLink(link: DeepLinkEvent): void {
    this.onDeepLink(link);
  }

  dispose(): void {
    this.unlistenDeep?.();
    this.unlistenUpdater?.();
    this.settings.dispose();
    this.queue.dispose();
    this.live.dispose();
  }
}
