import { localizeError } from '../i18n/errors';
import { connectTrainingResults } from '../data/trainingResults';
import type { AppSource, DeepLinkEvent, EngineStatus, Unsubscribe, UpdaterStatus } from '../data/appTypes';
import { baseName, engineHealth, type EngineHealth } from '../logic/engine';
import { liveSearchRunning, onLiveSearch } from '../logic/liveSearch';
import { formatRoute, parseRoute, routeFromDeepLink, withoutReplayFlag, type Route, type RouteName } from '../logic/router';
import { documentLanguage, formatNumber, onLocaleChange, t, tn, type MessageKey } from '../i18n';
import { AccountsModel } from '../state/accounts';
import { LiveModel } from '../state/live';
import { QueueModel } from '../state/queue';
import { AnalysisView } from './analysisView';
import { applyBoardSettings } from './boardLook';
import { focusDialog, trapDialogTab } from './dialogFocus';
import { escapeHtml, icons } from './icons';
import { EngineInstaller } from './engineInstall';
import { ImportView } from './importView';
import { InsightsView } from './insightsView';
import { insightsIcon } from './insightsIcon';
import { LibraryView } from './library';
import { PlayerView } from './playerView';
import { OpeningView } from './openingView';
import { installReadSelection } from './readSelection';
import { ReviewApp } from './reviewApp';
import { SettingsView } from './settingsView';
import { TrainView } from './train';
import { openGradingUpdateModal } from './gradingUpdate';
import { showUpgradeNotice } from './upgradeNotice';
import { shouldShowGradingNotice } from '../logic/gradingUpdate';
import { trainIcon } from './train/icon';
import { FirstStartChecklist } from './checklist';
import { Tips } from './tips';
import { openShortcutsModal } from './modal';
import { bindShortcutHelp, shortcutGroupsFor } from './shortcuts';

const NAV_BAR_BELOW = 720;

const TITLES: Record<RouteName, MessageKey> = {
  library: 'nav.library',
  player: 'nav.player',
  opening: 'nav.opening',
  insights: 'nav.insights',
  train: 'nav.train',
  analysis: 'nav.analysis',
  review: 'nav.review',
  import: 'nav.import',
  settings: 'nav.settings',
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
  private opening!: OpeningView;
  private importView!: ImportView;
  private insights!: InsightsView;
  private train!: TrainView;
  private analysis!: AnalysisView;
  private settings!: SettingsView;
  private route: Route = { name: 'library' };
  private pending: Route | null = null;
  private readonly installer: EngineInstaller;
  private engine: EngineStatus | null = null;
  private continuousActive = false;
  private engineWarningShown = false;
  private engineTimer: number | null = null;
  private views = new Map<RouteName, HTMLElement>();
  private first = true;
  private unlistenDeep: (() => void) | null = null;
  private unlistenUpdater: Unsubscribe | null = null;
  private lastReadyNotified: string | null = null;
  private uninstallReadSelection: (() => void) | null = null;
  readonly tips: Tips;
  readonly checklist: FirstStartChecklist;
  private touring = false;

  constructor(
    private readonly host: HTMLElement,
    readonly source: AppSource,
    showTips = false,
  ) {
    this.installer = new EngineInstaller(source, () => this.renderInstaller(), () => this.engine?.path);
    this.live = new LiveModel(source);
    this.queue = new QueueModel(source, this.live, () => this.review.store.state.settings);
    this.accounts = new AccountsModel(source);
    host.innerHTML = `
      <div class="shell" id="shell" data-nav="rail" data-route="library">
        <nav class="nav" id="nav" aria-label="${t('nav.main')}">
          <a class="nav-logo" href="#/library" aria-label="${t('nav.home')}">${icons.logo(30)}</a>
          <ul class="nav-list">
            <li><a class="nav-item" data-nav-route="library" href="#/library">${icons.library(22)}<span>${t('nav.library')}</span><b class="nav-badge" id="navQueue" hidden aria-hidden="true"></b></a></li>
            <li><a class="nav-item" data-nav-route="insights" href="#/insights">${insightsIcon(22)}<span>${t('nav.insights')}</span></a></li>
            <li><a class="nav-item" data-nav-route="train" href="#/train">${trainIcon(22)}<span>${t('nav.train')}</span></a></li>
            <li><a class="nav-item" data-nav-route="analysis" href="#/analysis">${icons.analysis(22)}<span>${t('nav.analysis')}</span></a></li>
            <li id="navReviewItem" class="nav-review" hidden><a class="nav-item" data-nav-route="review" id="navReview" href="#/library">${icons.board(22)}<span>${t('nav.review')}</span></a><button class="nav-close" id="navReviewClose" aria-label="${t('nav.closeReview')}" title="${t('nav.closeReview')}">${icons.close(12)}</button></li>
            <li><a class="nav-item" data-nav-route="import" href="#/import">${icons.importIcon(22)}<span>${t('nav.import')}</span></a></li>
            <li><a class="nav-item" data-nav-route="settings" href="#/settings">${icons.gear(22)}<span>${t('nav.settings')}</span><i class="nav-dot" id="navUpdateDot" hidden aria-hidden="true"></i></a></li>
            <li class="nav-help-item"><button class="nav-item nav-help" id="navHelp" type="button" aria-label="${t('shortcuts.nav')}" title="${t('shortcuts.title')}"><kbd aria-hidden="true">?</kbd><span>${t('shortcuts.nav')}</span></button></li>
          </ul>
          <div class="nav-foot"><button class="nav-engine" id="navEngine" data-health="missing" aria-label="${t('engine.label')}" title="${t('engine.label')}" aria-haspopup="dialog" aria-expanded="false" aria-controls="engPop">${icons.cpu(18)}<i class="eng-dot" aria-hidden="true"></i></button>
            <div class="eng-pop" id="engPop" role="dialog" aria-label="${t('engine.dialog')}" hidden></div></div>
        </nav>
        <main class="views" id="views">
          <aside class="tip" id="tip" hidden></aside>
          <section class="view" id="view-library" data-view="library" hidden></section>
          <section class="view" id="view-player" data-view="player" hidden></section>
          <section class="view" id="view-opening" data-view="opening" hidden></section>
          <section class="view" id="view-insights" data-view="insights" hidden></section>
          <section class="view" id="view-train" data-view="train" hidden></section>
          <section class="view" id="view-analysis" data-view="analysis" hidden aria-label="${t('nav.analysisBoard')}"></section>
          <section class="view" id="view-review" data-view="review" hidden aria-label="${t('nav.review')}"></section>
          <section class="view" id="view-import" data-view="import" hidden></section>
          <section class="view" id="view-settings" data-view="settings" hidden></section>
        </main>
      </div>`;
    for (const name of ['library', 'player', 'opening', 'insights', 'train', 'analysis', 'review', 'import', 'settings'] as const) {
      this.views.set(name, host.querySelector<HTMLElement>(`#view-${name}`) as HTMLElement);
    }
    const nav = {
      go: (r: Route) => this.navigate(r),
      closed: () => this.onReviewClosed(),
      replayShown: () => this.onReplayShown(),
      ownershipChanged: () => {
        this.library.reload();
        this.insights.invalidate();
        this.player.refresh();
        this.opening.refresh();
      },
    };
    this.review = new ReviewApp(this.view('review'), source, this.live, nav);
    this.review.start();
    const toast = (m: string) => this.review.ctl.toast(m);
    this.tips = new Tips(this.shellEl(), host.querySelector<HTMLElement>('#tip')!, {
      source,
      ctl: this.review.ctl,
      queue: this.queue,
      go: (r) => this.navigate(r),
      touring: (on) => {
        this.touring = on;
      },
      auto: showTips,
      checklistState: () => this.checklist?.status ?? 'inactive',
    });
    this.checklist = new FirstStartChecklist({
      source,
      tips: this.tips,
      auto: showTips,
      go: (r) => this.navigate(r),
      openFirstGame: () => this.openFirstLibraryGame(),
      onChange: () => {
        this.renderInstaller();
        this.tips.refresh();
      },
      onDismiss: () => {
        this.tips.suppressCurrentVisit();
        this.library.focusTitle();
      },
      onHiddenWithFocus: () => this.library.focusTitle(),
    });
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
      onGamesDeleted: () => void this.checklist.refreshArchive(),
      onUnfilteredCount: (total) => this.checklist.setGameCount(total),
      getAccuracyMethod: () => this.review.store.state.settings.accuracy_method,
      getSettings: () => this.review.store.state.settings,
    });
    this.checklist.attach(this.library.checklistSlot());
    this.player = new PlayerView(this.view('player'), source, this.accounts, (route) => this.navigate(route), () => this.insights.invalidate());
    this.opening = new OpeningView(this.view('opening'), source, this.accounts, (route) => this.navigate(route));
    const gamesChanged = () => {
      this.library.reload();
      this.insights.invalidate();
      this.player.refresh();
      this.opening.refresh();
      void this.checklist.refreshArchive();
    };
    this.accounts.onGamesRemoved = (ids) => {
      const open = this.review.openGameId ?? this.review.store.state.bundle?.game.id;
      if (open && ids.includes(open)) this.review.close();
      gamesChanged();
      toast(tn('accounts.removal.done', ids.length));
    };
    this.importView = new ImportView(this.view('import'), {
      source,
      accounts: this.accounts,
      go: (r) => this.navigate(r),
      gamesChanged,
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
      getSettings: () => this.review.store.state.settings,
    });
    this.train = new TrainView(this.view('train'), {
      getSettings: () => this.review.store.state.settings,
      source,
      go: (r) => this.navigate(r),
      toast,
      speakText: (text) => this.review.ctl.voice.speak(text, this.review.store.state.settings.voice_options),
      speakNote: (note) => this.review.ctl.voice.speakNote(note, this.review.store.state.settings),
      stopSpeech: () => this.review.ctl.voice.cancel(),
    });
    this.analysis = new AnalysisView(this.view('analysis'), {
      source,
      go: (r) => this.navigate(r),
      toast,
      getSettings: () => this.review.store.state.settings,
      saveExplorerToken: async (token) => this.review.ctl.updateSettings({ lichess_explorer_token: token }),
      ownNames: () => this.accounts.names(),
      gamesChanged,
    });
    this.settings = new SettingsView(this.view('settings'), {
      installHtml: (layout) => this.installer.html(layout),
      engineChanged: () => void this.refreshEngine(),
      engineSearching: () => this.engineSearching(),
      source,
      ctl: this.review.ctl,
      accounts: this.accounts,
      live: this.live,
      go: (r) => this.navigate(r),
      openShortcuts: () => openShortcutsModal(shortcutGroupsFor(this.route)),
      tips: this.tips,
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
    this.accounts.subscribe((state) => this.checklist.setAccounts(state));
    const engineWorkChanged = (): void => {
      this.renderEngineButton();
      this.settings.engineWorkChanged();
    };
    this.queue.subscribe(engineWorkChanged);
    onLiveSearch(engineWorkChanged);
    if (typeof this.source.onContinuousAnalysis === 'function') {
      void this.source.onContinuousAnalysis((status) => {
        const running = status.phase === 'running';
        if (running !== this.continuousActive) {
          this.continuousActive = running;
          engineWorkChanged();
        }
        if (status.passCompleted && status.gameId) {
          this.library.updateAnalysisInPlace(status.gameId, status.currentDepth, status.targetMs);
          this.insights.invalidate();
        }
      });
    }
    this.bindNav();
    const { ctl, store } = this.review;
    store.subscribe((state, prev) => {
      if (state.settings.analysis_layout !== prev.settings.analysis_layout) this.analysis.fitColumns();
    });
    this.uninstallReadSelection = installReadSelection({
      voice: ctl.voice,
      options: () => store.state.settings.voice_options,
      toast: (m) => ctl.toast(m),
    });
    this.host.addEventListener('click', this.openExternalLink);
    this.host.addEventListener('click', this.installEngine);
    void this.installer.load();
    connectTrainingResults(this.source).catch((error: unknown) => console.warn('Training results: archive unavailable', error));
    let language = documentLanguage();
    onLocaleChange(() => {
      if (language !== documentLanguage()) {
        language = documentLanguage();
        void this.review.ctl.languageChanged();
      }
      document.title = t('title.page', { page: t(TITLES[this.route.name]) });
      this.host.querySelector('#nav')!.setAttribute('aria-label', t('nav.main'));
      this.host.querySelector('.nav-logo')!.setAttribute('aria-label', t('nav.home'));
      this.host.querySelector('#engPop')!.setAttribute('aria-label', t('engine.dialog'));
      this.host.querySelectorAll<HTMLElement>('[data-nav-route]').forEach((link) => {
        link.querySelector('span')!.textContent = t(TITLES[link.dataset['navRoute'] as RouteName]);
      });
      const close = this.host.querySelector<HTMLElement>('#navReviewClose')!;
      close.title = t('nav.closeReview');
      close.setAttribute('aria-label', close.title);
      const help = this.host.querySelector<HTMLElement>('#navHelp')!;
      help.title = t('shortcuts.title');
      help.setAttribute('aria-label', t('shortcuts.nav'));
      help.querySelector('span')!.textContent = t('shortcuts.nav');
      this.view('analysis').setAttribute('aria-label', t('nav.analysisBoard'));
      this.view('review').setAttribute('aria-label', t('nav.review'));
      this.updateQueueBadge();
      const state = this.host.querySelector<HTMLElement>('#navUpdateDot')?.dataset['state'];
      this.updateSettingsBadge(state === 'ready' || state === 'available' ? state : null);
      this.syncNavBar();
      void this.refreshEngine();
    });
    void this.accounts.refresh();
    void this.refreshEngine();
    void this.checklist.refreshArchive();
    this.unlistenDeep = await this.source.onDeepLink((link) => this.onDeepLink(link)).catch((error: unknown) => {
      this.review.ctl.toast(t('engine.linksUnavailable', { error: localizeError(error) }));
      return null;
    });
    if (this.source.onUpdaterStatus) {
      this.unlistenUpdater = await this.source.onUpdaterStatus((status) => this.onUpdaterStatus(status)).catch(() => null);
    }
    void this.source.onWatchedPgnUpdate?.((event) => {
      if (event.games_changed) {
        void this.library.reload();
        this.insights.invalidate();
        void this.checklist.refreshArchive();
      }
    }).catch(() => undefined);
    await this.review.ctl.initSettings();
    document.documentElement.dataset['theme'] = this.review.store.state.settings.theme;
    applyBoardSettings(this.review.store.state.settings);
    this.apply(parseRoute(location.hash), false);
    shell.dataset['ready'] = 'true';
    document.documentElement.dataset['ready'] = 'true';
    if (this.review.store.state.settings.update_check_on_startup === true) {
      void this.checkUpdatesOnStartup();
    }
    void showUpgradeNotice(this.source, () => this.navigate({ name: 'settings', section: 'backup' }))
      .catch(() => undefined)
      .then(() => this.maybeShowGradingNotice());
  }

  /** First launch after the grading rules changed: offer to regrade the archive (see gradingUpdate). */
  private async maybeShowGradingNotice(): Promise<void> {
    try {
      const status = await this.source.gradingStatus?.();
      if (!status || !shouldShowGradingNotice(status)) return;
      await openGradingUpdateModal(this.source, status, {
        updated: () => {
          this.insights.refresh();
          this.library.reload();
        },
        viewInsights: () => {
          this.insights.showBrilliants();
          this.navigate({ name: 'insights', view: 'tactics' });
        },
      });
    } catch {
      // The notice is a courtesy; the Insights banner still offers the update.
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
    const openShortcuts = () => openShortcutsModal(shortcutGroupsFor(this.route));
    this.host.querySelector<HTMLButtonElement>('#navHelp')?.addEventListener('click', openShortcuts);
    bindShortcutHelp(openShortcuts, document);
    this.host.querySelector('#navReviewClose')?.addEventListener('click', (e) => {
      e.preventDefault();
      this.review.close();
    });
    this.host.querySelector('.nav-list')?.addEventListener('scroll', () => this.updateNavScrollHint(), { passive: true });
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
      if (pop.hidden) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        this.toggleEnginePop(false);
        button.focus();
      } else if (e.key === 'Tab') {
        e.stopPropagation();
        trapDialogTab(pop, e);
      }
    });
  }

  private apply(route: Route, focus: boolean): void {
    this.route = route;
    const shell = this.shellEl();
    shell.dataset['route'] = route.name;
    for (const [name, el] of this.views) el.hidden = name !== route.name;
    if (route.name === 'review') {
      this.review.open(route.gameId, route.ply, route.spoilerFree);
      this.review.setActive(true);
      this.checklist.noteReviewOpened();
    } else {
      this.review.setActive(false);
    }
    this.library.setActive(route.name === 'library', route);
    this.player.setActive(route.name === 'player' ? route : null);
    this.opening.setActive(route.name === 'opening' ? route.opening : null);
    this.insights.setActive(route.name === 'insights', route.name === 'insights' ? route.view : undefined);
    this.train.setActive(route.name === 'train', route.name === 'train' ? route : undefined);
    if (route.name === 'train' && route.section === 'practice' && route.repertoireId) {
      window.dispatchEvent(new CustomEvent('openply:practice', { detail: { repertoireId: route.repertoireId, fen: route.fen } }));
    }
    this.analysis.setActive(route.name === 'analysis', route.name === 'analysis' ? route : undefined);
    this.settings.setActive(route.name === 'settings', route.name === 'settings' ? route : undefined);
    if (route.name === 'import') this.importView.apply(route);
    this.updateNav();
    document.title = t('title.page', { page: t(TITLES[route.name]) });
    this.tips.screen(route);
    if (focus && !this.first && !this.touring) {
      // Keyboard and screen-reader users land on the new screen's heading.
      if (route.name === 'library') this.library.focusTitle();
      else if (route.name === 'player') this.player.focusTitle();
      else if (route.name === 'opening') this.opening.focusTitle();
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
    if (openId) link.href = formatRoute({ name: 'review', gameId: openId, ...(this.review.replayHidden ? { spoilerFree: true } : {}) });
    this.host.querySelectorAll<HTMLElement>('[data-nav-route]').forEach((a) => {
      const on = a.dataset['navRoute'] === route.name;
      if (on) a.setAttribute('aria-current', 'page');
      else a.removeAttribute('aria-current');
    });
    this.syncNavBar();
  }

  /** Keep the active bottom-bar tab in view and show edge hints when the bar scrolls. */
  private syncNavBar(): void {
    const shell = this.shellEl();
    const list = this.host.querySelector<HTMLElement>('.nav-list');
    if (shell.dataset['nav'] !== 'bar' || !list) {
      this.updateNavScrollHint();
      return;
    }
    const active = list.querySelector<HTMLElement>('[aria-current="page"]');
    if (active) {
      const item = active.closest<HTMLElement>('li') ?? active;
      const listRect = list.getBoundingClientRect();
      const itemRect = item.getBoundingClientRect();
      const target = itemRect.left - listRect.left + list.scrollLeft - (list.clientWidth - itemRect.width) / 2;
      const max = Math.max(0, list.scrollWidth - list.clientWidth);
      list.scrollLeft = Math.max(0, Math.min(max, target));
    }
    this.updateNavScrollHint();
  }

  private updateNavScrollHint(): void {
    const nav = this.host.querySelector<HTMLElement>('#nav');
    const list = this.host.querySelector<HTMLElement>('.nav-list');
    if (!nav || !list) return;
    const isBar = this.shellEl().dataset['nav'] === 'bar';
    const left = isBar && list.scrollLeft > 2;
    const right = isBar && list.scrollLeft + list.clientWidth < list.scrollWidth - 2;
    if (left) nav.dataset['scrollLeft'] = 'true';
    else delete nav.dataset['scrollLeft'];
    if (right) nav.dataset['scrollRight'] = 'true';
    else delete nav.dataset['scrollRight'];
  }

  /** Rewrites the current history entry; `replaceState` does not fire `hashchange`. */
  private onReplayShown(): void {
    const route = withoutReplayFlag(this.route);
    if (route === this.route) return;
    this.route = route;
    history.replaceState(history.state, '', formatRoute(route));
    this.updateNav();
  }

  private onDeepLink(link: DeepLinkEvent): void {
    this.navigate(routeFromDeepLink(link));
  }

  /* ------------------------------------------------------------------ layout */

  private onResize(): void {
    const narrow = this.host.clientWidth < NAV_BAR_BELOW;
    this.shellEl().dataset['nav'] = narrow ? 'bar' : 'rail';
    this.syncNavBar();
  }

  /* ------------------------------------------------------------------ engine */

  private renderInstaller(): void {
    const missing = !!this.engine && engineHealth(this.engine) === 'missing';
    const showLibrarySetup = missing && this.checklist.status === 'inactive';
    const library = this.host.querySelector<HTMLElement>('.lib-engine-setup [data-engine-install]');
    const keepOpen = (slot: HTMLElement | null, render: () => void) => {
      // Progress re-renders the slot; keep "Other versions" open while it does.
      const open = !!slot?.querySelector('details[open]');
      render();
      if (open) slot?.querySelector('details')?.setAttribute('open', '');
    };
    keepOpen(library, () => this.library.showEngineSetup(showLibrarySetup ? this.installer.html() : ''));
    for (const slot of this.host.querySelectorAll<HTMLElement>('#engPop [data-engine-install], #view-settings [data-engine-install]')) {
      const pop = slot.closest<HTMLElement>('#engPop');
      const hadFocus = Boolean(pop && !pop.hidden && slot.contains(document.activeElement));
      keepOpen(slot, () => {
        slot.innerHTML = this.installer.html(slot.dataset['engineInstall'] === 'full' ? 'full' : 'compact');
      });
      if (hadFocus && pop && !pop.contains(document.activeElement)) focusDialog(pop);
    }
  }

  private openExternalLink = (event: Event): void => {
    const link = (event.target as Element).closest<HTMLAnchorElement>('a[target="_blank"]');
    if (!link || !this.source.openExternalLink) return;
    event.preventDefault();
    void this.source.openExternalLink(link.href).catch(() => this.review.ctl.toast(t('boardView.analysis.couldNotOpenTheBrowser')));
  };

  private installEngine = async (event: Event): Promise<void> => {
    if ((event.target as Element).closest('[data-check-stockfish]')) {
      await this.installer.load(true);
      return;
    }
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-install-stockfish]');
    if (!button) return;
    const status = await this.installer.install(button.dataset['version']);
    if (!status) return;
    // The command has already persisted the path. Subsequent settings saves must retain it.
    const store = this.review.store;
    store.set({ settings: { ...store.state.settings, engine_path: status.path } });
    this.engine = status;
    this.settings.showInstalledEngine(status);
    this.review.ctl.toast(t('settings.engineReady', { name: status.name ?? 'Stockfish' }));
    this.renderInstaller();
    await this.refreshEngine();
  };

  private scheduleEngine(): void {
    if (this.engineTimer != null) return;
    this.engineTimer = window.setTimeout(() => {
      this.engineTimer = null;
      void this.refreshEngine();
    }, 1200);
  }

  private async openFirstLibraryGame(): Promise<void> {
    const loaded = this.library.firstGameId();
    if (loaded) {
      this.navigate({ name: 'review', gameId: loaded });
      return;
    }
    try {
      const [first] = await this.source.listLibrary({ limit: 1, offset: 0 });
      if (first) this.navigate({ name: 'review', gameId: first.id });
    } catch {
      this.library.focusTitle();
    }
  }

  private async refreshEngine(): Promise<void> {
    try {
      this.engine = await this.source.engineStatus();
      if (this.engine.configured_unavailable && !this.engineWarningShown) {
        this.engineWarningShown = true;
        this.review.ctl.toast(t(this.engine.path ? 'engine.sessionFallback' : 'engine.savedUnavailable'));
      }
      this.checklist.setEngine(this.engine);
    } catch {
      this.engine = null;
    }
    this.renderInstaller();
    this.renderEngineButton();
  }

  /** Whether the engine has work now: a game of the queue, continuous review deepening, or a live board search. */
  private engineSearching(): boolean {
    const games = this.queue.snapshot ? (this.queue.view()?.searching ?? 0) > 0 : this.engine?.active != null;
    return games || liveSearchRunning() || this.continuousActive || this.engine?.continuous_active === true;
  }

  private engineHealth(): EngineHealth {
    return engineHealth(this.engine, this.engineSearching());
  }

  private renderEngineButton(): void {
    const b = this.host.querySelector<HTMLElement>('#navEngine');
    if (!b) return;
    const health = this.engineHealth();
    b.dataset['health'] = health;
    const engineName = this.engine?.name ?? t('engine.fallbackName');
    const queued = this.queue.snapshot?.queuedCount ?? this.engine?.queued ?? 0;
    const text =
      health === 'missing'
        ? t('engine.missing')
        : health === 'busy'
          ? queued > 0
            ? tn('engine.busyQueued', queued, { name: engineName })
            : t('engine.busy', { name: engineName })
          : t('engine.ready', { name: engineName });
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
      this.renderEnginePop(true);
      void this.refreshEngine();
      void this.queue.refresh();
    }
  }

  /** The engine panel behind the sidebar button: what the engine is doing and what to do about it. */
  private renderEnginePop(focus = false): void {
    const pop = this.host.querySelector<HTMLElement>('#engPop');
    if (!pop || pop.hidden) return;
    const active = document.activeElement instanceof HTMLElement && pop.contains(document.activeElement)
      ? document.activeElement
      : null;
    const keepKey = active?.dataset['eng']
      ? `[data-eng="${active.dataset['eng']}"]`
      : active?.dataset['installStockfish'] !== undefined
        ? `[data-install-stockfish][data-version="${active.dataset['version'] ?? ''}"]`
        : undefined;
    const hadFocus = focus || Boolean(active) || document.activeElement === document.body;
    const e = this.engine;
    const health = this.engineHealth();
    const name = e?.name ?? (e?.path ? baseName(e.path) : null) ?? (e?.candidates[0] ? t('engine.found') : t('engine.none'));
    const status = t(health === 'missing' ? 'engine.status.missing' : health === 'busy' ? 'engine.status.busy' : 'engine.status.ready');
    const count = this.queue.count;
    const paused = this.queue.paused;
    const view = this.queue.view();
    const activeJob = e?.active ?? null;
    const queueLine = this.queue.error != null
      ? `<p class="eng-pop-muted">${escapeHtml(t('reviewAction.couldNotReadQueue', { error: localizeError(this.queue.error) }))}</p>`
      : count === 0
      ? this.continuousActive
        ? `<p>${t('continuous.enginePopNote')}</p>`
        : `<p class="eng-pop-muted">${t('engine.queue.empty')}</p>`
      : `<p>${tn(paused ? 'engine.queue.paused' : 'engine.queue.running', count)}${view?.detail ? `<br><small>${escapeHtml(view.detail)}</small>` : ''}</p>`;
    const meter = view && count > 0 ? `<div class="eng-pop-meter" role="progressbar" aria-label="${t('engine.queue.progress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(view.fraction * 100)}"><i style="width:${Math.round(view.fraction * 100)}%"></i></div>` : '';
    const queueButtons = count === 0
      ? ''
      : `<div class="eng-pop-row">${paused
          ? `<button class="chip-btn" data-eng="resume">${icons.play(14)}<span>${t('engine.resume')}</span></button>`
          : `<button class="chip-btn" data-eng="pause">${icons.pause(14)}<span>${t('engine.pause')}</span></button>`}<button class="chip-btn" data-eng="stop">${icons.close(14)}<span>${t('libraryView.library.cancelAll')}</span></button>${activeJob ? `<button class="chip-btn" data-eng="open" data-id="${escapeHtml(activeJob)}">${icons.board(14)}<span>${t('engine.openGame')}</span></button>` : ''}</div>`;
    const facts = e && health !== 'missing'
      ? `<dl class="eng-pop-facts"><div><dt>${t('engine.threads')}</dt><dd>${formatNumber(e.threads)}</dd></div><div><dt>${t('engine.hash')}</dt><dd>${t('engine.hashValue', { mb: e.hash_mb })}</dd></div>${e.path ? `<div class="is-wide"><dt>${t('engine.path')}</dt><dd title="${escapeHtml(e.path)}">${escapeHtml(baseName(e.path))}</dd></div>` : ''}</dl>`
      : `<p class="eng-pop-muted">${t('engine.needed')}</p>`;
    pop.innerHTML = `
      <header class="eng-pop-head"><span class="eng-dot" data-health="${health}"></span><div><b>${escapeHtml(name)}</b><small>${status}</small></div></header>
      ${facts}
      ${e && health === 'missing' ? `<div data-engine-install>${this.installer.html()}</div>` : ''}
      <section class="eng-pop-queue"><h3>${t('engine.queue.title')}</h3>${queueLine}${meter}${queueButtons}</section>
      <footer class="eng-pop-foot">
        <button class="chip-btn" data-eng="analysis">${icons.analysis(14)}<span>${t('nav.analysisBoard')}</span></button>
        <button class="chip-btn" data-eng="settings">${icons.gear(14)}<span>${t(health === 'missing' ? 'engine.choose' : 'engine.settings')}</span></button>
      </footer>`;
    if (hadFocus) focusDialog(pop, keepKey);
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
          toast(n > 0 ? tn('engine.stopped', n) : t('engine.nothingToStop'));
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
      toast(t('engine.error', { message: localizeError(e) }));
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
    const queueKey = this.queue.paused ? 'nav.queue.paused' : 'nav.queue.running';
    link.setAttribute('aria-label', n === 0 ? t('nav.library') : `${t('nav.library')}, ${tn(queueKey, n)}`);
    link.title = n === 0 ? '' : tn(queueKey, n);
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
          this.review.ctl.toast(t('update.readyToast'));
        }
      }
    }
  }

  private async checkUpdatesOnStartup(): Promise<void> {
    if (!this.source.updaterCheck) return;
    try {
      const st = this.review.store.state.settings;
      const mode = st.update_mode === 'branch' ? 'branch' : 'releases';
      const branch = st.update_branch?.trim() || 'main';
      const check = await this.source.updaterCheck(mode, branch);
      if (check.status === 'update_available') {
        this.updateSettingsBadge('available');
        const label = check.release?.tag ?? (check.branch_info ? `${check.branch_info.branch} @ ${check.branch_info.remote_short_sha}` : 'update');
        this.review.ctl.toast(t('update.availableToast', { label }));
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
    const note = state === 'ready' ? t('nav.updateReady') : state === 'available' ? t('nav.updateAvailable') : '';
    link.setAttribute('aria-label', note ? `${t('nav.settings')}, ${note}` : t('nav.settings'));
    link.title = note;
  }

  /** For the browser build's console and the tests. */
  emitDeepLink(link: DeepLinkEvent): void {
    this.onDeepLink(link);
  }

  dispose(): void {
    this.host.removeEventListener('click', this.openExternalLink);
    this.host.removeEventListener('click', this.installEngine);
    this.uninstallReadSelection?.();
    this.unlistenDeep?.();
    this.unlistenUpdater?.();
    this.checklist.dispose();
    this.settings.dispose();
    this.queue.dispose();
    this.accounts.dispose();
    this.live.dispose();
  }
}
