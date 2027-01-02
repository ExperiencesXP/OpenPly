import { localizeError } from '../i18n/errors';
import { bindLabels, label } from '../i18n/labels';
import { formatDecimal, formatPercentValue, t as tr } from '../i18n';
import type { AnalysisProgress, AppSource, LibraryRow } from '../data/appTypes';
import { PLATFORM_LABEL } from '../data/appTypes';
import type { AnalysisDepth, ReviewSettings } from '../data/types';
import {
  DEFAULT_FILTERS,
  LIBRARY_SELECTS as SELECTS,
  OUTCOME_LABEL,
  PAGE_SIZE,
  activeFilterCount,
  filterChips,
  formatCount,
  formatLibraryCount,
  formatPlayed,
  formatTimeControl,
  hiddenFilterCount,
  isPassDone,
  isPrimaryFilter,
  needsMore,
  openingFromSubtitle,
  originLabel,
  queryFromFilters,
  resultBadge,
  rowAnalysis,
  rowFacts,
  speedLabel,
  virtualWindow,
  withoutSpoilerFilters,
  withoutSpoilers,
  type LibraryFilters,
  type RowAnalysis,
  type VirtualWindow,
} from '../logic/library';
import { accuracyReportFor } from '../logic/accuracy';
import { batchDeepenChoices, batchFacts, formatEta, needsAnalysis, rangeIds, targetDepth, toggled, type BatchFacts } from '../logic/queue';
import {
  deepenChoices,
  formatConfiguredTarget,
  formatDeepenChoice,
  formatDeepenTargets,
  formatSeconds,
  isTimeMode,
  targetTimeMs,
} from '../logic/timedAnalysis';
import { chooseDepth } from './depthMenu';
import { isPlayerPlatform } from '../logic/player';
import { formatRoute, type Route } from '../logic/router';
import type { AccountsModel } from '../state/accounts';
import type { LiveModel } from '../state/live';
import type { QueueModel } from '../state/queue';
import { captureDialogOpener, restoreDialogOpener, trapDialogTab } from './dialogFocus';
import { escapeHtml, icons } from './icons';
import { LibraryExportDialog } from './libraryExport';
import { LibraryTagsDialog } from './libraryTags';
import { openConfirmModal } from './modal';
import { downloadPgnFile, PgnEditDialog } from './pgnEditDialog';
import { replaceHtml } from './replaceHtml';
import { hasOpenDialog, isSearchFocusKey } from './shortcuts';
import { readSpoilerFreeLibrary, writeSpoilerFreeLibrary } from '../data/libraryPrefs';
import { readReviewProgress, subscribeReviewProgress } from '../data/reviewProgress';
import { flushReviewBookmarks, forgetReviewBookmarksOfGames } from '../data/reviewBookmarks';
import { flushDecisionJournal, forgetDecisionEntriesOfGames } from '../data/decisionJournal';
import type { ReviewStatus } from '../logic/reviewProgress';

export const ROW_HEIGHT = 76;
export const ROW_HEIGHT_COMPACT = 108;
const CONCURRENCY = 3;

/** What `get_game` / `get_analysis` add to a list row until `list_games` returns it directly. */
type Detail = Pick<LibraryRow, 'white' | 'black' | 'user_color' | 'time_control_raw' | 'opening' | 'favourite' | 'analysis_depth' | 'ply_count'> & {
  accuracy?: number | null;
};

interface Deps {
  source: AppSource;
  live: LiveModel;
  queue: QueueModel;
  accounts: AccountsModel;
  go(route: Route): void;
  toast(message: string): void;
  onGameEdited(id: string): void;
  onGamesDeleted?(): void;
  onUnfilteredCount?(total: number): void;
  getAccuracyMethod(): 'lichess' | 'chess_com_style';
  getSettings(): ReviewSettings;
}

/** What the batch actions need to know about every game in the current view, loaded or not. */
interface ViewRow {
  id: string;
  title: string;
  analysed: boolean;
  analysis_depth: number | null;
  analysis_search_ms?: number | null;
  favourite?: boolean;
}

function selectHtml(f: LibraryFilters, s: (typeof SELECTS)[number]): string {
  const value = String(f[s.key]);
  return `<label class="sel"><span class="sr-only">${s.label}</span><select data-filter="${s.key}" aria-label="${s.label}">${s.options
    .map(([v, l]) => `<option value="${v}"${v === value ? ' selected' : ''}>${l}</option>`)
    .join('')}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`;
}

/**
 * Opens the game, as a replay without spoilers when asked. It has no visible text: it lies over the
 * row body (`.lr-main`), so a row has one game link and the names keep their room.
 */
export function gameLink(gameId: string, facts: string, spoilerFree = false): string {
  return `<a class="lr-main" href="${formatRoute({ name: 'review', gameId, ...(spoilerFree ? { spoilerFree: true } : {}) })}" aria-label="${tr('libraryView.library.openGameFor', { value: escapeHtml(facts) })}"></a>`;
}

/** Opens the player's page, or plain text for a source without player pages. */
export function playerLink(platform: string, name: string): string {
  if (!name.trim() || !isPlayerPlatform(platform)) return escapeHtml(name);
  const text = tr('libraryView.library.playerPageFor', { value: escapeHtml(name) });
  return `<a class="lr-player-link" href="${formatRoute({ name: 'player', platform, username: name })}" aria-label="${text}" title="${text}">${escapeHtml(name)}</a>`;
}

/** The archive's games: filtered, sorted, paged from the backend and windowed in the DOM. */
export class LibraryView {
  private filters: LibraryFilters = { ...DEFAULT_FILTERS };
  /** Hide results and open games as a replay without spoilers. */
  private spoilerFree = readSpoilerFreeLibrary();
  private query = queryFromFilters(this.filters, 0);
  private items: LibraryRow[] = [];
  private total: number | null = null;
  private countFailed = false;
  private done = false;
  private loading = false;
  private error: string | null = null;
  private version = 0;
  private details = new Map<string, Detail>();
  /** Games whose stored analysis changed since the list was read: their accuracy is read again. */
  private stale = new Set<string>();
  private wanted: string[] = [];
  private inflight = new Set<string>();
  private active = false;
  private focusIndex = 0;
  private compact = false;
  /** Half of any extra text size goes into the rows: at 200 % text three lines still fit. */
  private rowScale = 1;
  private lastWindow: VirtualWindow | null = null;
  private nodes = new Map<string, HTMLElement>();
  private sigs = new Map<string, string>();
  private searchTimer: number | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private readonly pgnEditor: PgnEditDialog;
  private readonly tagsEditor: LibraryTagsDialog;
  private readonly exportDialog: LibraryExportDialog;
  private libraryTags: string[] = [];
  private tagRequest = 0;
  private collections = new Map<string, Partial<LibraryFilters>>();
  private currentCollection = '';
  private savingCollection = false;
  private collectionOpener: HTMLElement | null = null;
  private loaded = false;
  private filtersOpen = false;
  private viewRows: ViewRow[] = [];
  private selected = new Set<string>();
  private anchor: string | null = null;
  private batchHtml = '';
  private queueHtml = '';
  private queueFrame: number | null = null;
  private busy = false;
  private syncingAccounts = false;

  private els!: {
    root: HTMLElement;
    tools: HTMLElement;
    count: HTMLElement;
    active: HTMLElement;
    batch: HTMLElement;
    queue: HTMLElement;
    scroll: HTMLElement;
    spacer: HTMLElement;
    rows: HTMLElement;
    overlay: HTMLElement;
    search: HTMLInputElement;
    sync: HTMLButtonElement;
    syncStatus: HTMLElement;
  };

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: Deps,
  ) {
    this.build();
    bindLabels(this.host, () => {
      for (const select of SELECTS) {
        const node = this.host.querySelector(`select[data-filter="${select.key}"]`);
        if (node?.parentElement) node.parentElement.outerHTML = selectHtml(this.filters, select);
      }
      const saved = this.host.querySelector<HTMLOptionElement>('#libCollections option');
      if (saved) saved.text = tr('libraryView.library.savedFilters');
      this.sigs.clear();
      this.syncControls();
      this.renderSyncButton();
      this.paint();
    });
    this.pgnEditor = new PgnEditDialog(deps.source, (id, analysisInvalidated) => {
      if (analysisInvalidated) deps.live.forget(id);
      this.reload();
      deps.onGameEdited(id);
    }, () => this.focusTitle());
    this.tagsEditor = new LibraryTagsDialog(deps.source, () => this.reload(), () => this.focusTitle());
    this.exportDialog = new LibraryExportDialog(
      this.host.querySelector<HTMLDialogElement>('#libExportDialog') as HTMLDialogElement,
      deps.source,
      {
        getSettings: () => this.deps.getSettings(),
        titleOf: (id) => this.titleOf(id),
        onToast: (message) => this.deps.toast(message),
        onBusy: (busy) => {
          this.busy = busy;
          this.renderBatch();
        },
      },
    );
    deps.live.on((p) => this.onProgress(p));
    deps.queue.subscribe(() => this.scheduleQueue());
    this.renderSyncButton();
    deps.accounts.subscribe(() => {
      this.renderSyncButton();
      this.refreshVisible();
    });
    deps.accounts.onGamesChanged = () => this.reload();
    window.addEventListener('focus', () => void this.checkForNewGames());
    deps.accounts.onOwnershipChanged = () => this.reload();
    subscribeReviewProgress((gameId, progress) => {
      const idx = this.items.findIndex((r) => r.id === gameId);
      if (idx >= 0) {
        const cur = this.items[idx]!;
        this.items[idx] = {
          ...cur,
          review_status: progress?.status ?? 'unreviewed',
          review_examined_count: progress?.examinedPlies.length ?? 0,
          review_total_count: progress?.keyMomentsTotal ?? 0,
        };
        this.sigs.delete(gameId);
        if (this.filters.reviewStatus) this.reload();
        else if (this.active) this.paint();
      } else if (this.filters.reviewStatus) {
        this.reload();
      }
    });
  }

  showEngineSetup(html: string): void {
    const card = this.host.querySelector<HTMLElement>('.lib-engine-setup')!;
    card.hidden = !html;
    card.querySelector<HTMLElement>('[data-engine-install]')!.innerHTML = html;
  }

  checklistSlot(): HTMLElement {
    return this.host.querySelector<HTMLElement>('#libChecklist')!;
  }

  firstGameId(): string | null {
    return this.items[0]?.id ?? null;
  }

  /* ------------------------------------------------------------------ build */

  private build(): void {
    const f = this.filters;
    const source = this.deps.source;
    this.host.innerHTML = `
      <header class="view-head">
        <div class="vh-title"><h1 id="libTitle" tabindex="-1" ${label('nav.library')}></h1><span class="lib-count" id="libCount" aria-live="polite"></span></div>
        <div class="lib-head-actions">
          <button class="chip-btn" id="libSync" data-action="syncAccounts" disabled>${icons.retry(14)}<span ${label('libraryView.library.syncAccounts')}></span></button>
          <button class="chip-btn" data-action="goImport" data-primary>${icons.plus(14)}<span ${label('insights.importGames')}></span></button>
        </div>
      </header>
      <p class="lib-sync-status muted" id="libSyncStatus" role="status"></p>
      <section class="checklist" id="libChecklist" hidden></section>
      <section class="lib-engine-setup" ${label('libraryView.library.engineSetup', 'aria-label')} hidden>
        <div><b ${label('libraryView.library.setUpGameAnalysis')}></b><div class="muted" ${label('libraryView.library.runStockfishLocallyToReviewYour')}></div>
          <a href="#/settings?section=engine" ${label('libraryView.library.chooseAnEngineFileManually')}></a>
        </div>
        <div data-engine-install></div>
      </section>
      <div class="lib-tools" id="libTools">
        <label class="search"><span class="sr-only" ${label('libraryView.library.searchPlayers')}></span>${icons.search(16)}<input type="search" id="libSearch" ${label('libraryView.library.searchPlayers', 'placeholder')} ${label('libraryView.library.searchPlayers', 'aria-label')} autocomplete="off" spellcheck="false" /></label>
        <div class="lib-primary" id="libPrimary">
          ${SELECTS.filter((s) => isPrimaryFilter(s.key)).map((s) => selectHtml(f, s)).join('')}
        </div>
        <button class="tgl" data-action="toggleSpoilerFree" aria-pressed="${this.spoilerFree}" ${label('libraryView.library.spoilerFreeHint', 'title')}>${icons.eyeOff(14)}<span ${label('libraryView.library.spoilerFree')}></span></button>
        <label class="sel sel-sort"><span class="sr-only" ${label('libraryView.library.sort')}></span><select data-filter="sort" ${label('libraryView.library.sortGames', 'aria-label')}><option value="newest_first" ${label('libraryView.library.newestFirst')}></option><option value="oldest_first" ${label('libraryView.library.oldestFirst')}></option><option value="accuracy_first" ${label('libraryView.library.highestAccuracy')}></option><option value="rating_first" ${label('libraryView.library.highestRated')}></option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
        <button class="chip-btn lib-filter-btn" data-action="toggleFilters" aria-expanded="false" aria-controls="libPrimary libFilters">${icons.filter(14)}<span ${label('libraryView.library.moreFilters')}></span><b class="badge-n badge-wide" hidden></b><b class="badge-n badge-narrow" hidden></b></button>
        <div class="lib-filters" id="libFilters">
          <label class="eco"><span class="sr-only" ${label('libraryView.library.openingOrEco')}></span><input type="text" data-filter="eco" ${label('libraryView.library.openingOrEco', 'placeholder')} maxlength="60" ${label('libraryView.library.openingOrEco', 'aria-label')} autocomplete="off" spellcheck="false" /></label>
          ${SELECTS.filter((s) => !isPrimaryFilter(s.key)).map((s) => selectHtml(f, s)).join('')}
          ${source.listLibraryTags ? `<label class="sel"><span class="sr-only" ${label('libraryView.library.gameTag')}></span><select data-filter="tag" ${label('libraryView.library.gameTag', 'aria-label')}><option value="" ${label('libraryView.library.anyTag')}></option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>` : ''}
          <span class="lib-range"><span aria-hidden="true" ${label('libraryView.library.played')}></span><input type="date" data-filter="dateFrom" min="1000-01-01" max="9999-12-31" ${label('libraryView.library.playedFrom', 'aria-label')} /><span aria-hidden="true">–</span><input type="date" data-filter="dateTo" min="1000-01-01" max="9999-12-31" ${label('libraryView.library.playedTo', 'aria-label')} /></span>
          <span class="lib-range" role="group" ${label('libraryView.library.opponentRating', 'aria-label')} ${label('libraryView.library.opponentRatingHint', 'title')}><span aria-hidden="true" ${label('libraryView.library.opponentRating')}></span><input type="number" inputmode="numeric" data-filter="opponentFrom" min="0" max="9999" step="50" ${label('libraryView.library.opponentFrom', 'aria-label')} /><span aria-hidden="true">–</span><input type="number" inputmode="numeric" data-filter="opponentTo" min="0" max="9999" step="50" ${label('libraryView.library.opponentTo', 'aria-label')} /></span>
          <button class="tgl" data-action="toggleFav" aria-pressed="false">${icons.star(14)}<span ${label('libraryView.library.favourites')}></span></button>
          <label class="sel"><span class="sr-only" ${label('libraryView.library.analysisStatus')}></span><select id="libAnalysisFilter" ${label('libraryView.library.analysisStatus', 'aria-label')}><option value="" ${label('libraryView.library.anyAnalysisStatus')}></option><option value="analysed" ${label('insights.analysed')}></option><option value="unanalysed" ${label('libraryView.library.unanalysed')}></option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
          <button class="tgl" data-action="togglePractice" aria-pressed="false" ${label('libraryView.library.showOnlyPracticeAndPlayOut', 'title')}>${icons.swords(14)}<span ${label('libraryView.library.practice')}></span></button>
        ${source.listLibraryCollections && source.saveLibraryCollection ? `
          <div class="lib-collections">
            <label class="sel"><span class="sr-only" ${label('libraryView.library.savedFilters')}></span><select id="libCollections" ${label('libraryView.library.savedFilters', 'aria-label')}><option value="" ${label('libraryView.library.savedFilters')}></option></select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
            <button type="button" class="chip-btn" data-action="openSaveCollection" ${label('libraryView.library.saveFilters')}></button>
            <button type="button" class="chip-btn" data-action="deleteCollection" ${label('libraryView.library.deleteSavedFilters', 'aria-label')} ${label('libraryView.library.deleteSavedFilters', 'title')} disabled>${icons.trash(14)}</button>
          </div>` : ''}
        </div>
      </div>
      <div class="lib-active" id="libActive" hidden></div>
      <div class="lib-batch" id="libBatch" role="toolbar" ${label('libraryView.library.actionsForSelectedGames', 'aria-label')}></div>
      <div class="lib-queue" id="libQueue" hidden></div>
      <div class="lib-list">
        <div class="lib-head" aria-hidden="true"><span ${label('libraryView.library.result')}></span><span ${label('settings.opponent')}></span><span ${label('summary.opening')}></span><span ${label('summary.time')}></span><span ${label('libraryView.library.played')}></span><span ${label('libraryView.library.acc')}></span><span ${label('nav.analysis')}></span><span></span></div>
        <div class="lib-scroll" id="libScroll" tabindex="-1">
          <div class="lib-spacer" id="libSpacer"><ul class="lib-rows" id="libRows" ${label('insights.gamesHeading', 'aria-label')}></ul></div>
        </div>
        <div class="lib-overlay" id="libOverlay"></div>
      </div>
      <dialog class="export-pgn lib-export-dialog" id="libExportDialog" aria-labelledby="libExportTitle"></dialog>
      <dialog class="lib-pgn-dialog lib-organization-dialog" id="libCollectionDialog" aria-labelledby="libCollectionTitle">
        <form>
          <h2 id="libCollectionTitle" ${label('libraryView.library.saveFilters')}></h2>
          <label for="libCollectionName" ${label('libraryView.library.name')}></label>
          <input id="libCollectionName" type="text" maxlength="80" autocomplete="off" required />
          <p class="muted" ${label('libraryView.library.savingWithAnExistingNameReplaces')}></p>
          <p class="modal-err" role="alert" hidden></p>
          <footer>
            <button type="button" class="chip-btn" data-action="closeSaveCollection" ${label('modal.cancel')}></button>
            <button type="submit" class="btn-primary" ${label('libraryView.library.save')}></button>
          </footer>
        </form>
      </dialog>`;
    const q = <T extends HTMLElement>(id: string) => this.host.querySelector<T>(`#${id}`) as T;
    this.els = {
      root: this.host,
      tools: q('libTools'),
      count: q('libCount'),
      active: q('libActive'),
      batch: q('libBatch'),
      queue: q('libQueue'),
      scroll: q('libScroll'),
      spacer: q('libSpacer'),
      rows: q('libRows'),
      overlay: q('libOverlay'),
      search: q<HTMLInputElement>('libSearch'),
      sync: q<HTMLButtonElement>('libSync'),
      syncStatus: q('libSyncStatus'),
    };
    this.host.setAttribute('aria-labelledby', 'libTitle');
    this.bind();
  }

  private bind(): void {
    const { scroll, search } = this.els;
    scroll.addEventListener('scroll', () => this.paintRows(true), { passive: true });
    this.resizeObserver = new ResizeObserver(() => {
      this.rowScale = Math.max(1, (parseFloat(getComputedStyle(document.documentElement).fontSize) / 16 + 1) / 2);
      const compact = this.host.clientWidth < 700;
      if (compact !== this.compact) {
        this.compact = compact;
        this.host.classList.toggle('is-compact', compact);
        this.sigs.clear();
        for (const n of this.nodes.values()) n.remove();
        this.nodes.clear();
      }
      this.paint();
    });
    this.resizeObserver.observe(this.host);
    // Larger text grows the toolbar, not the page: only the list notices.
    this.resizeObserver.observe(scroll);

    this.els.tools.addEventListener('input', (e) => {
      const input = e.target as HTMLElement;
      if (input !== search && !input.matches('input[data-filter]')) return;
      this.dropTyping();
      // `setFilters` takes over what was typed, in whichever field.
      this.searchTimer = window.setTimeout(() => this.setFilters({}), 220);
    });
    this.host.addEventListener('change', (e) => {
      const t = e.target as HTMLSelectElement;
      if (t.id === 'libCollections') {
        this.applyCollection(t.value);
        return;
      }
      if (t.id === 'libAnalysisFilter') {
        this.setFilters({ analysed: t.value === 'analysed', unanalysed: t.value === 'unanalysed' });
        return;
      }
      const key = t.dataset['filter'];
      if (!key || !t.matches('select')) return;
      // An interval and a date range would contradict each other: the last one chosen counts.
      this.setFilters({ [key]: t.value, ...(key === 'period' ? { dateFrom: '', dateTo: '' } : {}) } as Partial<LibraryFilters>);
    });
    this.host.addEventListener('click', (e) => this.onClick(e));
    const dialog = this.collectionDialog;
    dialog.addEventListener('keydown', (event) => {
      if (dialog.open) trapDialogTab(dialog, event);
    });
    dialog.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.saveCollection();
    });
    dialog.addEventListener('cancel', (event) => {
      if (this.savingCollection) event.preventDefault();
    });
    dialog.addEventListener('close', () => {
      const opener = this.collectionOpener;
      this.collectionOpener = null;
      restoreDialogOpener(opener);
    });
    this.els.tools.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || !this.filtersOpen) return;
      // Closing the filters comes first: the same key press must not also drop the selection.
      e.preventDefault();
      e.stopPropagation();
      this.setFiltersOpen(false);
      this.els.tools.querySelector<HTMLElement>('[data-action="toggleFilters"]')?.focus();
    });
    this.host.addEventListener('keydown', (e) => {
      // Escape drops the selection when focus is in the library's own controls.
      if (e.key === 'Escape' && this.selected.size > 0 && !(e.target instanceof HTMLInputElement && e.target.type === 'search')) this.clearSelection();
    });
    this.els.rows.addEventListener('keydown', (e) => this.onKey(e));
    document.addEventListener('keydown', (e) => {
      if (!this.active || e.defaultPrevented || !isSearchFocusKey(e) || hasOpenDialog(document)) return;
      e.preventDefault();
      this.els.search.focus();
      this.els.search.select();
    });
    this.els.rows.addEventListener('focusin', (e) => {
      const li = (e.target as HTMLElement).closest<HTMLElement>('.lib-row');
      if (li) this.focusIndex = Number(li.dataset['index']);
    });
  }

  /* ----------------------------------------------------------------- public */

  /** The route became (in)active. Loads on first show. */
  setActive(active: boolean, route?: Route): void {
    this.active = active;
    if (!active) {
      this.pgnEditor.close();
      this.tagsEditor.close();
      this.exportDialog.close();
      if (!this.savingCollection) this.collectionDialog.close();
      return;
    }
    if (route?.name === 'library' && route.player !== undefined && route.player !== this.filters.player) {
      this.setFilters({ player: route.player }, this.loaded);
    }
    if (!this.loaded) {
      this.loaded = true;
      void this.refreshTags();
      void this.refreshCollections();
      void this.load(true);
    } else {
      this.paint();
      void this.checkForNewGames();
    }
  }

  /**
   * The browser extension stores games through its own process, which cannot tell this window.
   * Compare the count when the library comes back into view, and reload only when it differs.
   */
  private async checkForNewGames(): Promise<void> {
    if (!this.active || !this.loaded || this.loading || this.total === null || this.selected.size > 0) return;
    const version = this.version;
    const total = await this.deps.source.countLibrary(this.query).catch(() => null);
    if (total === null || version !== this.version || this.selected.size > 0) return;
    // The list and its count are read apart, so a game stored in between is only in the count.
    if (total !== this.total || (this.done && this.items.length < total)) this.reload();
  }

  /** Games were added or changed elsewhere (import, sync): start over, keep the filters. */
  reload(): void {
    if (!this.loaded) return;
    this.details.clear();
    void this.refreshTags();
    void this.load(true);
  }

  focusTitle(): void {
    this.host.querySelector<HTMLElement>('#libTitle')?.focus({ preventScroll: true });
  }

  /* ------------------------------------------------------------------ filters */

  private setFiltersOpen(open: boolean): void {
    this.filtersOpen = open;
    this.els.tools.classList.toggle('is-open', open);
    this.els.tools.querySelector('[data-action="toggleFilters"]')?.setAttribute('aria-expanded', String(open));
  }

  private dropTyping(): void {
    if (this.searchTimer != null) window.clearTimeout(this.searchTimer);
    this.searchTimer = null;
  }

  /** What the text, date and number fields hold, when the typing pause has not passed yet. */
  private typedFilters(): Partial<LibraryFilters> {
    if (this.searchTimer == null) return {};
    const typed: Partial<LibraryFilters> = { player: this.els.search.value };
    for (const input of this.els.tools.querySelectorAll<HTMLInputElement>('input[data-filter]')) {
      Object.assign(typed, { [input.dataset['filter'] as string]: input.value });
    }
    const newDates = typed.dateFrom !== this.filters.dateFrom || typed.dateTo !== this.filters.dateTo;
    return newDates && (typed.dateFrom || typed.dateTo) ? { ...typed, period: 'all' } : typed;
  }

  private setFilters(patch: Partial<LibraryFilters>, load = true): void {
    this.filters = { ...this.filters, ...this.typedFilters(), ...patch };
    this.dropTyping();
    this.currentCollection = '';
    this.syncControls();
    if (load) void this.load(true);
  }

  /** Turning it on also drops the filters and the sort order that would tell the results. */
  private toggleSpoilerFree(): void {
    this.spoilerFree = !this.spoilerFree;
    writeSpoilerFreeLibrary(this.spoilerFree);
    this.host.querySelector('[data-action="toggleSpoilerFree"]')?.setAttribute('aria-pressed', String(this.spoilerFree));
    const safe = withoutSpoilerFilters(this.filters);
    const same = safe.result === this.filters.result && safe.ownerResult === this.filters.ownerResult && safe.sort === this.filters.sort;
    if (this.spoilerFree && !same) this.setFilters(safe);
    else this.refreshVisible();
  }

  private syncControls(): void {
    const f = this.filters;
    this.host.querySelectorAll<HTMLSelectElement>('select[data-filter]').forEach((sel) => {
      sel.value = String(f[sel.dataset['filter'] as keyof LibraryFilters] ?? '');
    });
    // Not while the user is typing, and only on a difference: writing an empty value would also
    // wipe the day and month of a date whose year is still missing.
    if (this.searchTimer == null) {
      if (this.els.search.value !== f.player) this.els.search.value = f.player;
      for (const input of this.els.tools.querySelectorAll<HTMLInputElement>('input[data-filter]')) {
        const value = String(f[input.dataset['filter'] as keyof LibraryFilters]);
        if (input.value !== value) input.value = value;
      }
    }
    this.host.querySelector('[data-action="toggleFav"]')?.setAttribute('aria-pressed', String(f.favourite));
    const analysis = this.host.querySelector<HTMLSelectElement>('#libAnalysisFilter');
    if (analysis) analysis.value = f.analysed ? 'analysed' : f.unanalysed ? 'unanalysed' : '';
    this.host.querySelector('[data-action="togglePractice"]')?.setAttribute('aria-pressed', String(f.practice));
    // Which count shows follows the same container query that folds the primary filters away.
    for (const [selector, primaryVisible] of [['.badge-wide', true], ['.badge-narrow', false]] as const) {
      const badge = this.host.querySelector<HTMLElement>(selector);
      if (!badge) continue;
      const n = hiddenFilterCount(f, primaryVisible);
      badge.textContent = String(n);
      badge.hidden = n === 0;
    }
    this.renderActive();
    this.renderTagFilter();
    this.renderCollectionSelection();
  }

  private renderActive(): void {
    const chips = filterChips(this.filters);
    const el = this.els.active;
    el.hidden = chips.length === 0;
    el.innerHTML = chips.length
      ? `${chips.map((c) => `<button class="fchip" data-action="clearOne" data-clear="${c.clear}" aria-label="${tr('libraryView.library.removeFilter', { value: escapeHtml(c.label) })}"><span>${escapeHtml(c.label)}</span>${icons.close(12)}</button>`).join('')}<button class="link" data-action="clearAll">${tr('libraryView.library.clearAll')}</button>`
      : '';
  }

  private clearOne(keys: string): void {
    const base = DEFAULT_FILTERS as unknown as Record<string, unknown>;
    this.setFilters(Object.fromEntries(keys.split(' ').map((key) => [key, base[key]])) as Partial<LibraryFilters>);
  }

  private clearAll(): void {
    this.setFilters({ ...DEFAULT_FILTERS, sort: this.filters.sort });
  }

  private async refreshTags(): Promise<void> {
    const source = this.deps.source;
    if (!source.listLibraryTags) return;
    const request = ++this.tagRequest;
    try {
      const tags = await source.listLibraryTags();
      if (request !== this.tagRequest) return;
      this.libraryTags = tags;
      this.renderTagFilter();
    } catch (error) {
      if (request === this.tagRequest) this.deps.toast(tr('libraryView.library.couldNotLoadGameTags', { value: localizeError(error) }));
    }
  }

  private renderTagFilter(): void {
    const select = this.host.querySelector<HTMLSelectElement>('select[data-filter="tag"]');
    if (!select) return;
    const tag = this.filters.tag;
    const names = tag && !this.libraryTags.includes(tag) ? [...this.libraryTags, tag] : this.libraryTags;
    select.replaceChildren(new Option(tr('libraryView.library.anyTag'), ''), ...names.map((name) => new Option(name, name)));
    select.value = tag;
  }

  private get collectionDialog(): HTMLDialogElement {
    return this.host.querySelector('#libCollectionDialog')!;
  }

  private async refreshCollections(): Promise<void> {
    try {
      const collections = await this.deps.source.listLibraryCollections?.();
      if (!collections) return;
      this.collections = new Map(Object.entries(collections));
      const select = this.host.querySelector<HTMLSelectElement>('#libCollections');
      select?.replaceChildren(new Option(tr('libraryView.library.savedFilters'), ''), ...[...this.collections.keys()].map((name) => new Option(name, name)));
      this.renderCollectionSelection();
    } catch (error) {
      this.deps.toast(tr('libraryView.library.couldNotLoadSavedFilters', { value: localizeError(error) }));
    }
  }

  private renderCollectionSelection(): void {
    const select = this.host.querySelector<HTMLSelectElement>('#libCollections');
    if (select) select.value = this.currentCollection;
    const remove = this.host.querySelector<HTMLButtonElement>('[data-action="deleteCollection"]');
    if (remove) remove.disabled = this.savingCollection || !this.collections.has(this.currentCollection);
  }

  private applyCollection(name: string): void {
    const saved = this.collections.get(name);
    if (saved) {
      this.setFilters({ ...DEFAULT_FILTERS, ...saved });
    }
    this.currentCollection = name;
    this.renderCollectionSelection();
  }

  private openSaveCollection(): void {
    if (this.savingCollection || this.collectionDialog.open) return;
    this.collectionOpener = captureDialogOpener();
    const dialog = this.collectionDialog;
    dialog.querySelector<HTMLInputElement>('input')!.value = this.currentCollection;
    dialog.querySelector<HTMLElement>('[role="alert"]')!.hidden = true;
    dialog.showModal();
  }

  private async saveCollection(): Promise<void> {
    const source = this.deps.source;
    if (this.savingCollection || !source.saveLibraryCollection) return;
    const dialog = this.collectionDialog;
    const input = dialog.querySelector<HTMLInputElement>('input')!;
    const save = dialog.querySelector<HTMLButtonElement>('[type="submit"]')!;
    const errorEl = dialog.querySelector<HTMLElement>('[role="alert"]')!;
    const name = input.value.trim();
    const filters = { ...this.filters, ...this.typedFilters() };
    this.savingCollection = true;
    input.disabled = save.disabled = true;
    errorEl.hidden = true;
    try {
      await source.saveLibraryCollection(name, filters);
      this.currentCollection = name;
      await this.refreshCollections();
      dialog.close();
      this.deps.toast(tr('libraryView.library.filtersSaved'));
    } catch (error) {
      errorEl.textContent = localizeError(error);
      errorEl.hidden = false;
    } finally {
      this.savingCollection = false;
      input.disabled = save.disabled = false;
      this.renderCollectionSelection();
    }
  }

  private async deleteCollection(): Promise<void> {
    const source = this.deps.source;
    const name = this.currentCollection;
    if (!source.saveLibraryCollection || this.savingCollection || !this.collections.has(name)) return;
    const confirmed = await openConfirmModal({
      title: tr('libraryView.library.deleteTheseSavedFilters'),
      text: tr('libraryView.library.theSavedFiltersAreDeletedThe', { value: name }),
      confirmLabel: tr('libraryView.library.deleteFilters'),
      danger: true,
    });
    if (!confirmed || this.savingCollection || !this.collections.has(name)) return;
    this.savingCollection = true;
    this.renderCollectionSelection();
    try {
      await source.saveLibraryCollection(name, null);
      if (this.currentCollection === name) this.currentCollection = '';
      await this.refreshCollections();
      this.deps.toast(tr('libraryView.library.savedFiltersDeleted'));
    } catch (error) {
      this.deps.toast(tr('libraryView.library.couldNotDeleteTheSavedFilters', { value: localizeError(error) }));
    } finally {
      this.savingCollection = false;
      this.renderCollectionSelection();
    }
  }

  /* ------------------------------------------------------------------ loading */

  private async load(reset: boolean): Promise<void> {
    if (reset) {
      this.version++;
      this.query = queryFromFilters(this.filters, 0);
      this.total = null;
      this.countFailed = false;
      this.items = [];
      this.done = false;
      this.error = null;
      this.nodes.forEach((n) => n.remove());
      this.nodes.clear();
      this.sigs.clear();
      this.els.scroll.scrollTop = 0;
      this.focusIndex = 0;
      this.loading = false;
      // A new view starts with no selection, so nothing is ever selected out of sight.
      this.selected = new Set();
      this.anchor = null;
      this.viewRows = [];
      this.syncControls();
    }
    if (this.loading || this.done) return;
    this.loading = true;
    const v = this.version;
    this.paint();
    let fetched = false;
    try {
      const page = await this.deps.source.listLibrary({ ...this.query, offset: this.items.length });
      if (v !== this.version) return;
      this.items = this.items.concat(page);
      this.done = page.length < PAGE_SIZE;
      this.error = null;
      fetched = true;
    } catch (e) {
      if (v !== this.version) return;
      this.error = localizeError(e);
    } finally {
      if (v === this.version) this.loading = false;
    }
    if (v === this.version) {
      if (reset && fetched && this.done) {
        this.total = this.items.length;
        this.viewRows = this.items.map(({ id, title, analysed, analysis_depth, analysis_search_ms, favourite }) => ({
          id, title, analysed, analysis_depth: analysis_depth ?? null, analysis_search_ms: analysis_search_ms ?? null, favourite,
        }));
        if (activeFilterCount(this.filters) === 0) this.deps.onUnfilteredCount?.(this.items.length);
      }
      this.paint();
      if (reset && fetched && !this.done) {
        // Load the count and the full batch list after the first page so they cannot contend with it.
        void this.loadCount(v).then(() => {
          if (v === this.version) void this.loadView(v);
        });
      }
    }
  }

  private async loadCount(version: number): Promise<void> {
    try {
      const total = await this.deps.source.countLibrary(this.query);
      if (version !== this.version) return;
      this.total = total;
      this.countFailed = false;
      if (activeFilterCount(this.filters) === 0) this.deps.onUnfilteredCount?.(total);
    } catch {
      if (version !== this.version) return;
      this.countFailed = true;
    }
    this.renderCount();
  }

  /** Every game in the view (not just the loaded page): what "select all" and "analyse all" act on. */
  private async loadView(version: number): Promise<void> {
    try {
      const rows = await this.deps.source.listLibrary({ ...this.query, limit: 1_000_000 });
      if (version !== this.version) return;
      this.viewRows = rows.map(({ id, title, analysed, analysis_depth, analysis_search_ms, favourite }) => ({
        id, title, analysed, analysis_depth: analysis_depth ?? null, analysis_search_ms: analysis_search_ms ?? null, favourite,
      }));
    } catch {
      // The page list reports read errors; the batch bar just acts on what is loaded.
      if (version !== this.version) return;
      this.viewRows = this.items.map(({ id, title, analysed, analysis_depth, analysis_search_ms, favourite }) => ({
        id, title, analysed, analysis_depth: analysis_depth ?? null, analysis_search_ms: analysis_search_ms ?? null, favourite,
      }));
    }
    this.renderBatch();
  }

  /* -------------------------------------------------------------------- paint */

  private get rowH(): number {
    return Math.round((this.compact ? ROW_HEIGHT_COMPACT : ROW_HEIGHT) * this.rowScale);
  }

  private paint(): void {
    const { scroll, spacer } = this.els;
    spacer.style.height = `${this.items.length * this.rowH}px`;
    this.renderOverlay();
    this.renderCount();
    this.renderBatch();
    this.renderQueue();
    // Measure after updating the list height, when the scrollbar may have appeared.
    this.host.querySelector<HTMLElement>('.lib-list')?.style.setProperty('--sb', `${scroll.offsetWidth - scroll.clientWidth}px`);
    this.paintRows();
  }

  /** Scrolling changes only the virtual window. Batch counts scan the entire filtered archive. */
  private paintRows(scrolling = false): void {
    const { scroll, rows } = this.els;
    const w = virtualWindow(scroll.scrollTop, scroll.clientHeight, this.rowH, this.items.length);
    if (scrolling && this.lastWindow?.start === w.start && this.lastWindow.end === w.end) return;
    this.lastWindow = w;
    const wanted = new Set<string>();
    const accountNames = this.deps.accounts.names();
    const frag: HTMLElement[] = [];
    for (let i = w.start; i < w.end; i++) {
      const row = this.items[i] as LibraryRow;
      wanted.add(row.id);
      if (scrolling && this.sigs.has(row.id)) continue;
      const merged = this.merge(row);
      const sig = this.signature(merged, i, accountNames);
      let node = this.nodes.get(row.id);
      if (!node) {
        node = document.createElement('li');
        node.className = 'lib-row';
        node.setAttribute('role', 'listitem');
        this.nodes.set(row.id, node);
        frag.push(node);
      }
      if (this.sigs.get(row.id) !== sig) {
        this.sigs.set(row.id, sig);
        this.fill(node, merged, i, accountNames);
      }
      node.style.transform = `translateY(${i * this.rowH}px)`;
      node.style.height = `${this.rowH}px`;
    }
    for (const [id, node] of this.nodes) {
      if (!wanted.has(id)) {
        node.remove();
        this.nodes.delete(id);
        this.sigs.delete(id);
      }
    }
    for (const n of frag) rows.appendChild(n);
    this.syncTabStops(w);
    this.queueDetails(w.start, w.end);
    if (needsMore(w, this.items.length, this.done)) void this.load(false);
  }

  private syncTabStops(w: VirtualWindow): void {
    const stop = this.focusIndex >= w.start && this.focusIndex < w.end ? this.focusIndex : w.start;
    for (const node of this.nodes.values()) {
      const tabIndex = Number(node.dataset['index']) === stop ? 0 : -1;
      node.querySelectorAll<HTMLElement>('.lr-main, .lr-fav, .lr-edit, .lr-tag, .lr-act, .lr-selbox, .lr-origin-link, .lr-player-link, .lr-opening-link').forEach((el) => {
        if (el.tabIndex !== tabIndex) el.tabIndex = tabIndex;
      });
    }
  }

  private merge(row: LibraryRow): LibraryRow {
    const d = this.details.get(row.id);
    const localProgress = readReviewProgress(row.id);
    const reviewStatus: ReviewStatus = localProgress?.status ?? row.review_status ?? 'unreviewed';
    const reviewExamined = localProgress ? localProgress.examinedPlies.length : (row.review_examined_count ?? 0);
    const reviewTotal = localProgress ? localProgress.keyMomentsTotal : (row.review_total_count ?? 0);
    if (!d) {
      return {
        ...row,
        review_status: reviewStatus,
        review_examined_count: reviewExamined,
        review_total_count: reviewTotal,
      };
    }
    return {
      ...row,
      white: row.white ?? d.white,
      black: row.black ?? d.black,
      user_color: row.user_color ?? d.user_color,
      time_control_raw: row.time_control_raw ?? d.time_control_raw,
      opening: row.opening ?? d.opening,
      favourite: row.favourite ?? d.favourite,
      analysis_depth: row.analysis_depth ?? d.analysis_depth,
      ply_count: row.ply_count ?? d.ply_count,
      accuracy: row.accuracy ?? d.accuracy ?? null,
      review_status: reviewStatus,
      review_examined_count: reviewExamined,
      review_total_count: reviewTotal,
    };
  }

  private signature(row: LibraryRow, i: number, names: ReadonlySet<string>): string {
    const live = this.deps.live.map.get(row.id);
    const s = this.deps.getSettings();
    return JSON.stringify([row, live?.status, live?.index, live?.depth, live?.searchMs, live?.pass, names.size, this.compact, i, this.selected.has(row.id), this.maximum(), s.analysis_limit_mode, s.engine_time_limits, this.spoilerFree]);
  }

  private renderCount(): void {
    const total = this.total ?? (this.done ? this.items.length : null);
    const txt = this.error ? '' : total != null ? formatLibraryCount(total) : this.countFailed ? tr('libraryView.library.countUnavailable') : tr('libraryView.library.loading');
    if (this.els.count.textContent !== txt) this.els.count.textContent = txt;
  }

  private renderOverlay(): void {
    const el = this.els.overlay;
    const noFilters = activeFilterCount(this.filters) === 0;
    let html = '';
    if (this.error) {
      html = `<div class="state-card is-warn" role="alert"><div class="sc-ico">${icons.warn(26)}</div><h2>${tr('libraryView.library.theLibraryCouldNotBeRead')}</h2><p class="muted">${escapeHtml(this.error)}</p><button class="chip-btn" data-action="retryLoad" data-primary>${icons.retry(14)}<span>${tr('insights.tryAgain')}</span></button></div>`;
    } else if (this.loading && this.items.length === 0) {
      html = `<div class="lib-skeleton" aria-hidden="true">${Array.from({ length: 9 }, () => '<div class="sk-row"><i></i><i></i><i></i><i></i></div>').join('')}</div><span class="sr-only" role="status">${tr('libraryView.library.loadingGames')}</span>`;
    } else if (this.items.length === 0 && this.done) {
      html = noFilters
        ? `<div class="state-card"><div class="sc-ico">${icons.library(30)}</div><h2>${tr('libraryView.library.yourLibraryIsEmpty')}</h2><p class="muted">${tr('libraryView.library.gamesYouImportOrSyncLand')}</p><div class="sc-actions"><button class="chip-btn" data-action="goImport" data-primary>${icons.importIcon(14)}<span>${tr('insights.importGames')}</span></button></div></div>`
        : `<div class="state-card"><div class="sc-ico">${icons.search(28)}</div><h2>${tr('libraryView.library.noGamesMatch')}</h2><p class="muted">${tr('libraryView.library.nothingInTheArchiveFitsThese')}</p><div class="sc-actions"><button class="chip-btn" data-action="clearAll" data-primary>${tr('insights.clearFilters')}</button></div></div>`;
    }
    if (el.innerHTML !== html) el.innerHTML = html;
    el.classList.toggle('is-on', html !== '');
  }

  /* ------------------------------------------------------------- row markup */

  /** The configured maximum search depth: below it, an analysed game can be deepened. */
  private maximum(): number {
    return targetDepth('maximum', this.deps.getSettings().engine_depths);
  }

  private statusChip(a: RowAnalysis, row: LibraryRow): string {
    const act = (action: string, label: string, icon: string, menu = false) =>
      `<button class="lr-act" data-action="${action}" data-id="${escapeHtml(row.id)}"${menu ? ' aria-haspopup="menu" aria-expanded="false"' : ''} aria-label="${label}" title="${label}">${icon}</button>`;
    const settings = this.deps.getSettings();
    const timeMode = isTimeMode(settings);
    switch (a.state) {
      case 'complete': {
        const options = a.deepen ? deepenChoices(a.depth, a.searchMs, settings) : [];
        const max = formatDeepenTargets(options);
        const title = !a.depth
          ? tr('insights.analysed')
          : timeMode
            ? a.deepen
              ? tr('timedAnalysis.rowRefineTime', { depth: a.depth, max })
              : a.searchMs != null && a.searchMs > 0
                ? tr('timedAnalysis.rowMaxTime', { depth: a.depth, time: formatSeconds(a.searchMs) })
                : tr('libraryView.library.maxDepth', { depth: a.depth })
            : a.deepen
              ? tr('libraryView.library.refine', { depth: a.depth, max })
              : tr('libraryView.library.maxDepth', { depth: a.depth });
        const chipText = !a.depth
          ? tr('insights.analysed')
          : timeMode && a.searchMs != null && a.searchMs > 0
            ? `${tr('libraryView.library.depth', { value: a.depth })} · ${formatSeconds(a.searchMs)}`
            : tr('libraryView.library.depth', { value: a.depth });
        const chip = `<span class="st st-done${a.deepen ? ' is-shallow' : ''}" title="${escapeHtml(title)}"><i></i>${escapeHtml(chipText)}</span>`;
        const deepenTip = timeMode
          ? tr('timedAnalysis.deepenTooltipTime', { value: max })
          : tr('libraryView.library.deepenToDepth', { value: max });
        return a.deepen ? `${chip}${act('deepenRow', deepenTip, icons.deepen(13), options.length > 1)}` : chip;
      }
      case 'partial':
        return `<span class="st st-part" title="${tr('libraryView.library.aPassIsStoredTheNext')}"><i></i>${a.depth ? tr('libraryView.library.depthRefining', { value: a.depth }) : tr('libraryView.library.refining')}</span>`;
      case 'running': {
        const budget = a.searchMs != null && a.searchMs > 0
          ? formatSeconds(a.searchMs)
          : `d${a.depth || '\u2026'}`;
        return `<span class="st st-run" title="${tr('libraryView.library.theEngineIsAnalysingThisGame')}"><i class="an-spin"></i><span>${formatPercentValue(a.percent)} · ${escapeHtml(budget)}</span><b style="--p:${a.percent}%"></b></span>${act('cancelRow', tr('libraryView.library.stopTheAnalysis'), icons.close(12))}`;
      }
      case 'queued':
        return `<span class="st st-queue"><i></i>${tr('settings.queued')}</span>${act('cancelRow', tr('libraryView.library.removeFromTheQueue'), icons.close(12))}`;
      case 'failed':
        return `<span class="st st-fail" title="${tr('libraryView.library.theAnalysisStopped')}"><i></i>${tr('updateSettings.failed')}</span>${act('analyseRow', tr('libraryView.library.tryTheAnalysisAgain'), icons.retry(13))}`;
      default:
        return `<span class="st st-none"><i></i>${tr('libraryView.library.notAnalysed')}</span>${act('analyseRow', tr('libraryView.library.analyseThisGame'), icons.play(11))}`;
    }
  }

  private reviewChip(row: LibraryRow): string {
    const status = row.review_status ?? 'unreviewed';
    if (status === 'in_review') {
      const counts = row.review_total_count && row.review_total_count > 0
        ? ` ${row.review_examined_count ?? 0}/${row.review_total_count}`
        : '';
      return `<span class="rv-st rv-st-in-review" title="${tr('libraryView.library.reviewInProgressOpenToResume', { value: counts.trim() || tr('libraryView.library.started') })}">${tr('libraryView.library.inReview', { value: escapeHtml(counts) })}</span>`;
    }
    if (status === 'reviewed') {
      return `<span class="rv-st rv-st-reviewed" title="${tr('libraryView.library.allCriticalMomentsReviewed')}">${icons.check(11)}${tr('summary.reviewed')}</span>`;
    }
    return '';
  }

  private fill(node: HTMLElement, full: LibraryRow, i: number, names: ReadonlySet<string>): void {
    const hidden = this.spoilerFree;
    const row = hidden ? withoutSpoilers(full) : full;
    const f = rowFacts(row, names);
    const live = this.deps.live.map.get(row.id);
    const a = rowAnalysis(row, live ? new Map([[row.id, live]]) : new Map(), this.maximum(), this.deps.getSettings());
    const opening = row.opening?.name ?? openingFromSubtitle(row.subtitle);
    const eco = row.opening?.eco ?? '';
    const origin = row.origin ?? null;
    const originText = origin ? originLabel(origin) : null;
    const originFull = origin ? (origin.label.trim() || tr('summary.anotherGame')) : '';
    const originShort = origin ? (origin.short_label?.trim() || originFull) : '';
    const tcText = formatTimeControl(row.time_control_raw);
    const speed = speedLabel(row.speed);
    const platform = PLATFORM_LABEL[row.platform] ?? row.platform;
    const date = formatPlayed(row.started_at);
    const acc = row.accuracy != null ? formatDecimal(row.accuracy, 1) : '';
    const badge = resultBadge(row.result, f.ownerSide);
    const out = badge.outcome;
    const opp = f.opponent;
    const meName = f.me ? f.me.name : '';
    const rating = (n: number | null) => (n != null ? `<span class="lr-rating">${n}</span>` : '');
    const colourDot = f.side ? `<i class="pl-colour ${f.side === 'w' ? 'is-white' : 'is-black'}" title="${tr('libraryView.library.youPlayed', { value: f.side === 'w' ? tr('summary.white') : tr('summary.black') })}"></i>` : '';
    const names2 = f.me
      ? `<span class="lr-me">${colourDot}${escapeHtml(meName)}${f.me.rating != null ? ` ${f.me.rating}` : ''}</span>`
      // Without an own side the names are all on the first line, so this one has the ratings, or nothing.
      : row.white?.rating != null && row.black?.rating != null ? `<span class="lr-me">${row.white.rating} – ${row.black.rating}</span>` : '';
    const title = f.me
      ? `${opp.title ? `<span class="pl-title">${escapeHtml(opp.title)}</span>` : ''}${opp.name ? playerLink(row.platform, opp.name) : tr('libraryView.library.unknownOpponent')}${rating(opp.rating)}`
      : row.white?.name && row.black?.name
        ? `${playerLink(row.platform, row.white.name)} <span aria-hidden="true">${tr('libraryView.library.vs')}</span> ${playerLink(row.platform, row.black.name)}`
        : escapeHtml(row.title);
    const picked = this.selected.has(row.id);
    const reviewLabel = row.review_status === 'reviewed'
      ? tr('libraryView.library.stateReviewed')
      : row.review_status === 'in_review'
        ? tr('libraryView.library.inReviewMore')
        : '';
    const label = [
      picked ? tr('libraryView.library.selected') : '',
      hidden ? tr('libraryView.library.resultHidden') : OUTCOME_LABEL[out] || row.result,
      badge.marker,
      f.me ? tr('libraryView.library.against', { value: opp.name }) : row.title,
      originText ?? opening ?? '',
      [tcText, speed].filter(Boolean).join(' '),
      date,
      acc ? tr('libraryView.library.accuracy', { value: acc }) : '',
      a.state === 'complete' ? (a.depth ? tr('libraryView.library.analysedToDepth', { value: a.depth }) : tr('libraryView.library.stateAnalysed')) : a.state === 'none' ? tr('libraryView.library.notAnalysedMore') : tr('libraryView.library.analysis', { value: tr(`libraryView.library.state.${a.state}`) }),
      reviewLabel,
    ]
      .filter(Boolean)
      .join(', ');
    const fav = !!row.favourite;
    node.className = `lib-row is-${out}${picked ? ' is-picked' : ''}${origin ? ' has-origin' : ''}`;
    const selBox = `<label class="lr-sel" title="${picked ? tr('libraryView.library.deselectGame') : tr('libraryView.library.selectGame')}"><input class="lr-selbox" type="checkbox" data-action="selectRow" data-id="${escapeHtml(row.id)}" ${picked ? 'checked' : ''} aria-label="${tr('libraryView.library.select', { value: escapeHtml(row.title) })}" /><i aria-hidden="true">${icons.check(12)}</i></label>`;
    const favBtn = `<button class="lr-fav${fav ? ' is-on' : ''}" data-action="toggleFavRow" data-id="${escapeHtml(row.id)}" aria-pressed="${fav}" aria-label="${fav ? tr('libraryView.library.removeFromFavourites') : tr('libraryView.library.addToFavourites')}" title="${fav ? tr('libraryView.library.favourite') : tr('libraryView.library.addToFavourites')}">${fav ? icons.starFilled(17) : icons.star(17)}</button>`;
    const editBtn = `<button class="lr-edit" data-action="editPgn" data-id="${escapeHtml(row.id)}" aria-label="${tr('libraryView.library.editPGNFor', { value: escapeHtml(row.title) })}" title="${tr('libraryView.library.editPGN')}">${icons.edit(16)}</button>`;
    const tagBtn = this.deps.source.editLibraryTag
      ? `<button class="lr-tag" data-action="editTags" data-id="${escapeHtml(row.id)}" aria-label="${tr('libraryView.library.editTagsFor', { value: escapeHtml(row.title) })}" title="${tr('libraryView.library.editTags')}">${icons.tag(16)}</button>` : '';
    const actions = `<div class="lr-actions${tagBtn ? ' has-tag' : ''}">${favBtn}${editBtn}${tagBtn}</div>`;
    const accHtml = `<span class="lr-acc${acc ? '' : ' is-none'}" title="${hidden ? tr('libraryView.library.accuracyHidden') : acc ? tr('libraryView.library.yourAccuracyInThisGame') : tr('libraryView.library.accuracyAppearsOnceTheGameIs')}"><b>${acc || '–'}</b><span>${tr('libraryView.library.accMore')}</span></span>`;
    const resHtml = `<span class="lr-res res-${out}${badge.marker ? ' has-owner-marker' : ''}" aria-hidden="true"${hidden ? ` title="${tr('libraryView.library.resultHidden')}"` : ''}><span>${hidden ? icons.eyeOff(14) : escapeHtml(badge.text)}</span>${badge.marker ? `<small class="lr-owner-marker">${escapeHtml(badge.marker)}</small>` : ''}</span>`;
    const whoHtml = `<span class="lr-who"><span class="lr-opp">${title}</span>${names2}${gameLink(row.id, label, hidden)}</span>`;
    const statusHtml = `<span class="lr-status">${this.reviewChip(row)}${this.statusChip(a, row)}</span>`;
    const openInner = origin
      ? `${origin.ply > 0 ? `${tr('libraryView.library.plyFrom', { value: origin.ply })} ` : `${tr('libraryView.library.startPositionOf')} `}<button class="lr-origin-link" data-action="openOrigin" data-game="${escapeHtml(origin.game_id)}" data-ply="${origin.ply}" title="${tr('libraryView.library.openTheGameThisPracticeStarted')}"><span class="lr-origin-full">${escapeHtml(originFull)}</span><span class="lr-origin-short">${escapeHtml(originShort)}</span></button>`
      : opening
        ? `<a class="lr-opening-link" href="${formatRoute({ name: 'opening', opening })}" aria-label="${tr('libraryView.library.openingProfileFor', { value: escapeHtml(opening) })}">${escapeHtml(opening)}</a>`
        : tr('libraryView.library.openingUnknown');
    const openTitle = originText ?? opening ?? '';
    // A live update must not steal the keyboard focus from the control the user is on.
    replaceHtml(node, this.compact
      ? `${selBox}${resHtml}${whoHtml}${accHtml}${actions}
      <span class="lr-meta"><span class="lr-open-n">${openInner}</span><i>·</i><span>${escapeHtml([tcText, speed].filter(Boolean).join(' ') || platform)}</span><i>·</i><span>${escapeHtml(date || '–')}</span></span>${statusHtml}`
      : `${selBox}${resHtml}${whoHtml}
      <span class="lr-open" title="${escapeHtml(openTitle)}"><span class="lr-open-n">${openInner}</span>${eco ? `<span class="tag">${escapeHtml(eco)}</span>` : ''}</span>
      <span class="lr-tc"><b>${escapeHtml(tcText || '–')}</b><span>${escapeHtml(speed || platform)}</span></span>
      <span class="lr-date"><span>${escapeHtml(date || '–')}</span><span class="lr-plat">${escapeHtml(platform)}</span></span>
      ${accHtml}${statusHtml}${actions}`);
    node.dataset['id'] = row.id;
    node.dataset['index'] = String(i);
  }

  /* -------------------------------------------------------------------- details */

  private queueDetails(start: number, end: number): void {
    const mid = (start + end) / 2;
    const seen = new Set<string>();
    const want: { id: string; dist: number }[] = [];
    for (let i = start; i < end; i++) {
      const row = this.items[i];
      if (!row) continue;
      if (this.needsDetail(row) && !this.inflight.has(row.id) && !seen.has(row.id)) {
        seen.add(row.id);
        want.push({ id: row.id, dist: Math.abs(i - mid) });
      }
    }
    want.sort((a, b) => a.dist - b.dist);
    this.wanted = want.map((x) => x.id);
    this.pump();
  }

  private needsDetail(row: LibraryRow): boolean {
    if (this.stale.has(row.id)) return true;
    const d = this.details.get(row.id);
    if (d && (!row.analysed || d.analysis_depth !== undefined)) return false;
    if (row.white && row.black && row.time_control_raw !== undefined && row.favourite !== undefined && (!row.analysed || row.analysis_depth !== undefined)) return false;
    return true;
  }

  private pump(): void {
    while (this.inflight.size < CONCURRENCY && this.wanted.length) {
      const id = this.wanted.shift() as string;
      this.inflight.add(id);
      void this.fetchDetail(id).finally(() => {
        this.inflight.delete(id);
        // Another pass was stored while this one was being read.
        if (this.stale.has(id)) this.wanted.push(id);
        this.pump();
      });
    }
  }

  private async fetchDetail(id: string): Promise<void> {
    const row = this.items.find((r) => r.id === id);
    this.stale.delete(id);
    if (!row) return;
    const version = this.version;
    try {
      const [game, analysis] = await Promise.allSettled([
        this.deps.source.getGame(id),
        row.analysed || this.deps.live.map.get(id)?.status === 'complete' ? this.deps.source.getAnalysis(id) : Promise.reject(new Error(tr('libraryView.library.notAnalysedMore'))),
      ]);
      if (version !== this.version) return;
      const g = game.status === 'fulfilled' ? game.value : null;
      const an = analysis.status === 'fulfilled' ? analysis.value : null;
      const side = g?.user_color ?? row.user_color ?? null;
      const method = this.deps.getAccuracyMethod();
      const report = an ? accuracyReportFor(an, method) : null;
      const acc = report ? (side === 'b' ? report.black.overall : report.white.overall) : null;
      // The list's own figure is from before this analysis: replace it in place.
      const i = this.items.findIndex((r) => r.id === id);
      if (an && i >= 0) this.items[i] = { ...(this.items[i] as LibraryRow), accuracy: acc };
      this.details.set(id, {
        white: g?.white,
        black: g?.black,
        user_color: g?.user_color ?? null,
        time_control_raw: g?.time_control.raw ?? null,
        opening: g?.opening ? { eco: g.opening.eco, name: g.opening.name } : null,
        favourite: g?.favourite ?? false,
        analysis_depth: an ? an.depth : row.analysed ? null : undefined,
        ply_count: g?.moves.length,
        accuracy: acc,
      });
    } catch {
      // Row stays as the list gave it; the next scroll tries again.
      this.details.set(id, { analysis_depth: undefined });
    }
    this.sigs.delete(id);
    if (this.active) this.paintRows();
  }

  /** Update one game's stored analysis metadata in place (e.g. after a continuous deepening pass)
   * without reloading the list or resetting scroll position and selection. */
  updateAnalysisInPlace(id: string, depth: number, searchMs?: number | null): void {
    const v = this.viewRows.find((r) => r.id === id);
    if (v) {
      v.analysed = true;
      v.analysis_depth = depth;
      if (searchMs != null) v.analysis_search_ms = searchMs;
    }
    const i = this.items.findIndex((r) => r.id === id);
    if (i < 0) {
      if (this.active) this.renderBatch();
      return;
    }
    const row = this.items[i] as LibraryRow;
    this.items[i] = {
      ...row,
      analysed: true,
      analysis_depth: depth,
      analysis_search_ms: searchMs ?? row.analysis_search_ms ?? null,
    };
    this.details.delete(row.id);
    this.stale.add(row.id);
    this.sigs.delete(row.id);
    if (this.active) {
      this.renderBatch();
      if (this.nodes.has(row.id)) this.paintRows();
    }
  }

  /** Re-render everything on screen (accounts or settings changed what the rows say). */
  private refreshVisible(): void {
    this.sigs.clear();
    if (this.active) this.paint();
  }

  /* ------------------------------------------------------------------- events */

  private onProgress(p: AnalysisProgress): void {
    this.noteProgress(p);
    this.scheduleQueue();
    const i = this.items.findIndex((r) => r.id === p.gameId);
    if (i < 0) {
      if (this.active && isPassDone(p)) this.renderBatch();
      return;
    }
    const row = this.items[i] as LibraryRow;
    if (isPassDone(p)) {
      this.items[i] = {
        ...row,
        analysed: true,
        analysis_depth: p.depth,
        analysis_search_ms: p.searchMs ?? row.analysis_search_ms ?? null,
      };
      this.details.delete(row.id);
      this.stale.add(row.id);
    }
    if (p.status === 'failed' || p.status === 'cancelled') this.deps.live.forget(p.gameId);
    this.sigs.delete(row.id);
    if (this.active && isPassDone(p)) this.renderBatch();
    if (this.active && this.nodes.has(row.id)) this.paintRows();
  }

  /** The games that are not on the loaded page still need their stored depth kept current. */
  private noteProgress(p: AnalysisProgress): void {
    if (!isPassDone(p)) return;
    const v = this.viewRows.find((r) => r.id === p.gameId);
    if (v) {
      v.analysed = true;
      v.analysis_depth = p.depth;
      if (p.searchMs != null) v.analysis_search_ms = p.searchMs;
    }
  }

  private onClick(e: MouseEvent): void {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!el) return;
    const id = el.dataset['id'];
    switch (el.dataset['action']) {
      case 'syncAccounts': void this.syncAccounts(); break;
      case 'goImport': this.deps.go({ name: 'import' }); break;
      case 'toggleFilters': this.setFiltersOpen(!this.filtersOpen); break;
      case 'toggleFav': this.setFilters({ favourite: !this.filters.favourite }); break;
      case 'togglePractice': this.setFilters({ practice: !this.filters.practice }); break;
      case 'toggleSpoilerFree': this.toggleSpoilerFree(); break;
      case 'openSaveCollection': this.openSaveCollection(); break;
      case 'closeSaveCollection': if (!this.savingCollection) this.collectionDialog.close(); break;
      case 'deleteCollection': void this.deleteCollection(); break;
      case 'openOrigin':
        if (el.dataset['game']) {
          this.deps.go({ name: 'review', gameId: el.dataset['game'], ply: Number(el.dataset['ply'] ?? 0), ...(this.spoilerFree ? { spoilerFree: true } : {}) });
        }
        break;
      case 'clearOne': this.clearOne(el.dataset['clear'] as string); break;
      case 'clearAll': this.clearAll(); break;
      case 'retryLoad': void this.load(true); break;
      case 'editPgn': {
        const row = this.items.find((item) => item.id === id);
        if (row) void this.pgnEditor.open(row.id, row.title);
        break;
      }
      case 'editTags': {
        const row = this.items.find((item) => item.id === id);
        if (row) void this.tagsEditor.open([row.id], row.title, this.libraryTags);
        break;
      }
      case 'batchTags': if (!this.busy) void this.tagsEditor.open([...this.selected], null, this.libraryTags); break;
      case 'batchFavourites': void this.favouriteSelected(); break;
      case 'batchExport': void this.exportSelected(); break;
      case 'batchDelete': void this.deleteSelected(); break;
      case 'toggleFavRow': if (id) void this.toggleFavourite(id); break;
      case 'analyseRow': if (id) void this.analyse(id); break;
      case 'deepenRow': if (id) this.chooseRowDepth(el, id); break;
      case 'cancelRow': if (id) void this.cancel(id); break;
      case 'selectRow': if (id) this.selectRow(id, e.shiftKey); break;
      case 'selectAll': this.selectAll(); break;
      case 'clearSelection': this.clearSelection(); break;
      case 'batchAnalyseSelected': void this.runBatch('selected'); break;
      case 'batchAnalyseUnanalysed': void this.runBatch('unanalysed'); break;
      case 'batchDeepen': this.chooseBatchDepth(el); break;
      case 'queuePause': void this.pauseOrResume(); break;
      case 'queueCancel': void this.cancelEverything(); break;
    }
  }

  private renderSyncButton(): void {
    const { accounts } = this.deps;
    const linked = accounts.syncableAccounts;
    const allSyncing = linked.length > 0 && linked.every((a) => accounts.isSyncing(a.platform, a.username));
    const busy = this.syncingAccounts || allSyncing;
    const text = busy ? tr('libraryView.library.syncing') : accounts.state.loaded && linked.length === 0 ? tr('accounts.linkedAccounts') : tr('libraryView.library.syncAccounts');
    this.els.sync.disabled = !accounts.state.loaded || busy;
    this.els.sync.querySelector('span')!.textContent = text;
  }

  private async syncAccounts(): Promise<void> {
    if (this.els.sync.disabled) return;
    if (this.deps.accounts.syncableAccounts.length === 0) {
      this.deps.go({ name: 'settings', section: 'accounts' });
      return;
    }
    this.syncingAccounts = true;
    this.renderSyncButton();
    this.els.syncStatus.textContent = tr('libraryView.library.syncingLinkedAccounts');
    try {
      const { inserted, updated, errors } = await this.deps.accounts.syncLinkedAccounts();
      const parts = [
        inserted ? tr('libraryView.library.new', { value: formatCount(inserted) }) : '',
        updated ? tr('libraryView.library.updated', { value: formatCount(updated) }) : '',
        ...errors,
      ].filter(Boolean);
      this.els.syncStatus.textContent = parts.length ? parts.join(' · ') : tr('libraryView.library.linkedAccountsAreUpToDate');
    } finally {
      this.syncingAccounts = false;
      this.renderSyncButton();
    }
  }

  /* ------------------------------------------------------------------ selection */

  private viewIds(): string[] {
    return (this.viewRows.length ? this.viewRows : this.items).map((r) => r.id);
  }

  private selectRow(id: string, range: boolean): void {
    const ids = this.viewIds();
    if (range && this.anchor && this.anchor !== id) {
      const from = ids.indexOf(this.anchor);
      const to = ids.indexOf(id);
      if (from >= 0 && to >= 0) {
        // The range takes the state of the row that was just clicked.
        const on = !this.selected.has(id);
        const next = new Set(this.selected);
        for (const rid of rangeIds(ids, from, to)) {
          if (on) next.add(rid);
          else next.delete(rid);
        }
        this.setSelection(next);
        this.anchor = id;
        return;
      }
    }
    this.setSelection(toggled(this.selected, id));
    this.anchor = id;
  }

  private selectAll(): void {
    const ids = this.viewIds();
    const all = ids.length > 0 && ids.every((id) => this.selected.has(id));
    this.setSelection(all ? new Set() : new Set(ids));
    this.anchor = null;
  }

  private clearSelection(): void {
    this.setSelection(new Set());
    this.anchor = null;
  }

  private setSelection(next: Set<string>): void {
    const prev = this.selected;
    this.selected = next;
    for (const id of this.nodes.keys()) {
      if (prev.has(id) !== next.has(id)) this.sigs.delete(id);
    }
    this.renderBatch();
    this.paintRows();
  }

  /* ---------------------------------------------------------------- batch actions */

  private facts(): BatchFacts {
    const s = this.deps.getSettings();
    return batchFacts(this.viewRows.length ? this.viewRows : this.items, this.selected, s.analysis_depth, s.engine_depths, s);
  }

  private allSelectedFavourites(): boolean {
    if (this.selected.size === 0) return false;
    const rows = this.viewRows.length ? this.viewRows : this.items;
    let favourites = 0;
    for (const row of rows) {
      if (row.favourite && this.selected.has(row.id)) favourites++;
    }
    return favourites === this.selected.size;
  }

  private async favouriteSelected(): Promise<void> {
    const source = this.deps.source;
    if (!source.setLibraryFavourites || this.selected.size === 0 || this.busy) return;
    const ids = [...this.selected];
    const favourite = !this.allSelectedFavourites();
    this.busy = true;
    this.renderBatch();
    try {
      await source.setLibraryFavourites(ids, favourite);
      this.deps.toast(`${favourite ? tr('libraryView.library.favourited') : tr('libraryView.library.unfavourited')} ${formatLibraryCount(ids.length)}`);
      this.reload();
    } catch (error) {
      this.deps.toast(tr('libraryView.library.couldNotChangeFavourites', { value: localizeError(error) }));
    } finally {
      this.busy = false;
      this.renderBatch();
    }
  }

  private async deleteSelected(): Promise<void> {
    const source = this.deps.source;
    if (!source.deleteLibraryGames || this.selected.size === 0 || this.busy) return;
    const ids = [...this.selected];
    const what = ids.length === 1 ? `“${this.titleOf(ids[0] as string) || tr('libraryView.library.thisGame')}”` : formatLibraryCount(ids.length);
    const confirmed = await openConfirmModal({
      title: ids.length === 1 ? tr('libraryView.library.deleteThisGame') : tr('libraryView.library.deleteTheseGames'),
      text: tr('libraryView.library.deleteFromYourLibraryItsAnalysis', { value: what }),
      confirmLabel: ids.length === 1 ? tr('libraryView.library.deleteGame') : tr('libraryView.library.deleteGames'),
      danger: true,
    });
    if (!confirmed || this.busy) return;
    this.busy = true;
    this.renderBatch();
    try {
      // A save still on its way could reach the archive after the delete and bring notes back.
      await Promise.all([flushReviewBookmarks(), flushDecisionJournal()]);
      const deleted = await source.deleteLibraryGames(ids);
      // The archive deleted their saved positions and journal entries; drop the copies held here.
      await Promise.all([forgetReviewBookmarksOfGames(ids), forgetDecisionEntriesOfGames(ids)]);
      this.deps.toast(tr('libraryView.library.deleted', { value: formatLibraryCount(deleted) }));
      // Closes a deleted game that is open in the review and drops stale insights.
      for (const id of ids) this.deps.onGameEdited(id);
      this.deps.onGamesDeleted?.();
      this.selected = new Set();
      this.anchor = null;
      this.reload();
    } catch (error) {
      this.deps.toast(tr('libraryView.library.couldNotDeleteTheGames', { value: localizeError(error) }));
    } finally {
      this.busy = false;
      this.renderBatch();
    }
  }

  private async exportSelected(): Promise<void> {
    if (this.selected.size === 0 || this.busy) return;
    const ids = [...this.selected];
    if (this.deps.source.exportLibraryPgn) {
      this.exportDialog.open(ids);
      return;
    }
    const games: string[] = [];
    this.busy = true;
    this.renderBatch();
    try {
      for (let offset = 0; offset < ids.length; offset += 8) {
        const batch = await Promise.all(ids.slice(offset, offset + 8).map((id) => this.deps.source.getEditablePgn(id)));
        games.push(...batch.map(({ pgn }) => pgn.trim()));
      }
      downloadPgnFile(`${games.join('\n\n')}\n`, 'openply-selected-games.pgn');
      this.deps.toast(tr('libraryView.library.exported', { value: formatLibraryCount(ids.length) }));
    } catch (error) {
      this.deps.toast(tr('libraryView.library.couldNotExportSelectedGames', { value: localizeError(error) }));
    } finally {
      this.busy = false;
      this.renderBatch();
    }
  }

  private chooseBatchDepth(el: HTMLElement): void {
    if (this.busy) return;
    const view = this.viewRows.length ? this.viewRows : this.items;
    const options = batchDeepenChoices(view, this.selected, this.deps.getSettings());
    const idsOf = (target: AnalysisDepth) => options.find((option) => option.target === target)?.ids ?? [];
    chooseDepth(
      el,
      options,
      (option) => `${formatDeepenChoice(option)} · ${formatLibraryCount(idsOf(option.target).length)}`,
      ({ target }) => void this.runBatch('deepen', { target, ids: idsOf(target) }),
    );
  }

  private async runBatch(kind: 'selected' | 'unanalysed'): Promise<void>;
  private async runBatch(kind: 'deepen', deepen: { target: AnalysisDepth; ids: string[] }): Promise<void>;
  private async runBatch(kind: 'selected' | 'unanalysed' | 'deepen', deepen?: { target: AnalysisDepth; ids: string[] }): Promise<void> {
    if (this.busy) return;
    const facts = this.facts();
    const ids = kind === 'selected' ? facts.analyse : kind === 'unanalysed' ? facts.unanalysed : deepen?.ids ?? [];
    if (ids.length === 0) return;
    const target: AnalysisDepth | undefined = deepen?.target;
    this.busy = true;
    this.renderBatch();
    try {
      const report = await this.deps.source.requestAnalysisBatch(ids, target);
      const skipped = report.already_queued + report.already_running;
      const what = kind === 'deepen' ? tr('libraryView.library.forADeeperAnalysis') : tr('libraryView.library.forAnalysis');
      this.deps.toast(
        report.queued > 0
          ? tr('libraryView.library.queued', {
              games: formatLibraryCount(report.queued), purpose: what,
              skipped: skipped > 0 ? tr('libraryView.library.alreadyInTheQueue', { value: formatCount(skipped) }) : '',
            })
          : skipped > 0
            ? tr('libraryView.library.thoseGamesAreAlreadyInThe')
            : tr('libraryView.library.nothingToQueue'),
      );
      if (kind !== 'unanalysed') {
        this.selected = new Set();
        this.anchor = null;
        this.sigs.clear();
      }
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotQueueTheGames', { value: localizeError(e) }));
    } finally {
      this.busy = false;
      this.paint();
    }
  }

  private chooseRowDepth(el: HTMLElement, id: string): void {
    const settings = this.deps.getSettings();
    const row = this.items.find((item) => item.id === id);
    const stored = row ? rowAnalysis(row, this.deps.live.map, this.maximum(), settings) : null;
    const depth = stored?.state === 'complete' ? stored.depth : null;
    const searchMs = stored?.state === 'complete' ? stored.searchMs : null;
    chooseDepth(
      el,
      deepenChoices(depth, searchMs, settings),
      formatDeepenChoice,
      (option) => void this.deepen(id, option.target),
    );
  }

  private async deepen(id: string, target: AnalysisDepth): Promise<void> {
    try {
      await this.deps.source.requestAnalysis(id, target);
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotQueueTheDeeperAnalysis', { value: localizeError(e) }));
    }
  }

  private async pauseOrResume(): Promise<void> {
    try {
      if (this.deps.queue.paused) await this.deps.queue.resume();
      else await this.deps.queue.pause();
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotChangeTheQueue', { value: localizeError(e) }));
    }
  }

  private async cancelEverything(): Promise<void> {
    try {
      const n = await this.deps.queue.cancelAll();
      this.deps.toast(n > 0 ? tr('libraryView.library.stopped', { games: formatLibraryCount(n) }) : tr('libraryView.library.theQueueWasAlreadyEmpty'));
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotCancelTheQueue', { value: localizeError(e) }));
    }
  }

  /* ------------------------------------------------------------- batch bar + queue */

  private renderBatch(): void {
    const s = this.deps.getSettings();
    const timeMode = isTimeMode(s);
    const rows = this.viewRows.length ? this.viewRows : this.items;
    const chosen = targetDepth(s.analysis_depth, s.engine_depths);
    const max = targetDepth('maximum', s.engine_depths);
    const chosenLabel = formatConfiguredTarget(s.analysis_depth, s);
    const maxTimeLabel = formatSeconds(targetTimeMs('maximum', s.engine_time_limits));
    const selected = this.selected;
    const count = selected.size;
    let analyseCount = 0;
    let deepenCount = 0;
    let unanalysedCount = 0;
    let selectedInView = 0;
    let selectedFavourites = 0;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i]!;
      if (!row.analysed) unanalysedCount++;
      if (count > 0 && selected.has(row.id)) {
        selectedInView++;
        if (row.favourite) selectedFavourites++;
        if (needsAnalysis(row, s.analysis_depth, s.engine_depths, s)) analyseCount++;
        if (row.analysed && deepenChoices(row.analysis_depth, row.analysis_search_ms, s).length > 0) {
          deepenCount++;
        }
      }
    }
    const all = rows.length > 0 && selectedInView === rows.length;
    const btn = (action: string, label: string, n: number, disabled: boolean, title: string, primary = false, menu = false) =>
      `<button class="chip-btn lb-btn" data-action="${action}" ${primary && !disabled ? 'data-primary' : ''} ${disabled ? 'disabled' : ''} ${menu ? 'aria-haspopup="menu" aria-expanded="false"' : ''} title="${escapeHtml(title)}">${label}${n > 0 ? ` <b>${formatCount(n)}</b>` : ''}</button>`;
    const noSel = count === 0;
    const analyseOff = this.busy || analyseCount === 0;
    const allOff = this.busy || unanalysedCount === 0;
    const batchDeepen = deepenCount > 0 ? batchDeepenChoices(rows, selected, s) : [];
    const deepenTargets = formatDeepenTargets(batchDeepen);
    const deepenOff = this.busy || deepenCount === 0;
    const source = this.deps.source;
    const favouritesLabel = count > 0 && selectedFavourites === count ? tr('libraryView.library.unfavourite') : tr('libraryView.library.favourite');
    const organizationActions = noSel ? '' : `<span class="lb-actions lb-organize">
      ${source.editLibraryTag ? btn('batchTags', tr('libraryView.library.tag'), 0, this.busy, tr('libraryView.library.addOrRemoveTagsOnSelected')) : ''}
      ${source.setLibraryFavourites ? btn('batchFavourites', favouritesLabel, 0, this.busy, tr('libraryView.library.selectedGames', { value: favouritesLabel })) : ''}
      ${btn('batchExport', tr('libraryView.library.exportPGN'), 0, this.busy, tr('libraryView.library.downloadSelectedGamesAsPGN'))}
      ${source.deleteLibraryGames ? btn('batchDelete', tr('libraryView.library.delete'), 0, this.busy, tr('libraryView.library.deleteSelectedGamesFromTheLibrary')) : ''}
    </span>`;
    const analyseSelectedTip = noSel
      ? tr('libraryView.library.tickTheGamesYouWantAnalysed')
      : analyseOff
        ? timeMode
          ? tr('timedAnalysis.batchAlreadyAtTarget', { target: chosenLabel })
          : tr('libraryView.library.everythingSelectedIsAlreadyAnalysedTo', { value: chosen })
        : timeMode
          ? tr('timedAnalysis.batchAnalyseSelectedTime', { value: analyseCount, target: chosenLabel })
          : tr('libraryView.library.queueSelectedGamesToDepth', { value: analyseCount, value2: chosen });
    const analyseUnanalysedTip = allOff
      ? tr('libraryView.library.everyGameInThisViewIs')
      : timeMode
        ? tr('timedAnalysis.batchAnalyseUnanalysedTime', { value: unanalysedCount, target: chosenLabel })
        : tr('libraryView.library.queueTheGamesInThisView', { value: unanalysedCount, value2: chosen });
    const deepenTip = noSel
      ? tr('libraryView.library.tickAnalysedGamesToDeepenThem')
      : deepenOff
        ? timeMode
          ? tr('timedAnalysis.batchNoneBelowMaxTime', { max: maxTimeLabel })
          : tr('libraryView.library.noneOfTheSelectedGamesIs', { value: max })
        : timeMode
          ? tr('timedAnalysis.batchDeepenTime', { value: deepenCount, targets: deepenTargets })
          : tr('libraryView.library.takeSelectedGamesDownToDepth', { value: deepenCount, value2: deepenTargets });
    const html = `<label class="lb-all"><input type="checkbox" class="lb-check" data-action="selectAll" ${all ? 'checked' : ''} ${rows.length === 0 ? 'disabled' : ''} aria-label="${tr('libraryView.library.selectEveryGameInThisView')}" /><i aria-hidden="true">${icons.check(12)}</i><span>${count > 0 ? `<b>${formatCount(count)}</b> ${tr('libraryView.library.selected')}` : tr('libraryView.library.selectAll', { value: rows.length > 0 ? ` <em>${formatCount(rows.length)}</em>` : '' })}</span></label>${count > 0 ? `<button class="link lb-clear" data-action="clearSelection">${tr('libraryView.library.clearSelection')}</button>` : `<span class="lb-hint">${tr('libraryView.library.tickGamesToAnalyseDeepenTag')}</span>`}
      ${organizationActions}
      <span class="lb-actions">${btn('batchAnalyseSelected', tr('libraryView.library.analyseSelected'), analyseCount, analyseOff, analyseSelectedTip, !noSel && !analyseOff)}${btn('batchAnalyseUnanalysed', `<span>${tr('libraryView.library.analyseAllUnanalysed')} <span class="lb-long">${tr('libraryView.library.inThisView')}</span></span>`, unanalysedCount, allOff, analyseUnanalysedTip, noSel && !allOff)}${btn('batchDeepen', tr('libraryView.library.deepenSelected'), deepenCount, deepenOff, deepenTip, false, batchDeepen.length > 1)}</span>`;
    // Nothing to select, nothing to offer.
    this.els.batch.hidden = this.done && rows.length === 0 && count === 0;
    if (html === this.batchHtml) {
      const box = this.els.batch.querySelector<HTMLInputElement>('.lb-check');
      if (box) box.indeterminate = count > 0 && !all;
      return;
    }
    this.batchHtml = html;
    // Replacing the markup must not drop the keyboard focus from the control the user is on.
    const focused = this.els.batch.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset['action'] : undefined;
    this.els.batch.innerHTML = html;
    if (focused) this.els.batch.querySelector<HTMLElement>(`[data-action="${focused}"]:not(:disabled)`)?.focus({ preventScroll: true });
    this.els.batch.classList.toggle('has-selection', count > 0);
    const box = this.els.batch.querySelector<HTMLInputElement>('.lb-check');
    if (box) box.indeterminate = count > 0 && !all;
  }

  private scheduleQueue(): void {
    if (this.queueFrame != null) return;
    const run = () => {
      this.queueFrame = null;
      if (this.active) this.renderQueue();
    };
    this.queueFrame = typeof requestAnimationFrame === 'function' ? requestAnimationFrame(run) : (window.setTimeout(run, 16) as unknown as number);
  }

  private titleOf(id: string): string {
    return this.viewRows.find((r) => r.id === id)?.title ?? this.items.find((r) => r.id === id)?.title ?? '';
  }

  /** The queue panel: what is running, how far along the run is, how long it needs, pause and cancel. */
  private renderQueue(): void {
    const v = this.deps.queue.view();
    const el = this.els.queue;
    if (!v) {
      if (!el.hidden) {
        el.hidden = true;
        el.innerHTML = '';
        this.queueHtml = '';
      }
      return;
    }
    const snap = this.deps.queue.snapshot;
    const who = v.current ? this.titleOf(v.current) : v.running === 1 && snap?.active ? this.titleOf(snap.active.id) : '';
    // Paused, but a game was prioritised or still finishes.
    const working = !v.paused || v.searching > 0;
    const headline = v.paused && working
      ? tr('libraryView.library.analysingWhilePaused')
      : v.paused
      ? v.running > 0
        ? tr('libraryView.library.pausedGameOf', { value: v.position, value2: formatCount(v.total) })
        : tr('libraryView.library.waiting', { games: formatLibraryCount(v.total) })
      : v.running > 1
        ? tr('libraryView.library.analysingGamesOfDone', { value: formatCount(v.running), value2: formatCount(this.deps.queue.finished), value3: formatCount(v.total) })
        : snap?.active
          ? tr('libraryView.library.analysingGameOf', { value: v.position, value2: formatCount(v.total) })
          : tr('libraryView.library.startingTheNextOfGames', { value: formatCount(v.total) });
    const pct = Math.round(v.fraction * 100);
    const eta = v.paused ? tr(working ? 'libraryView.library.restIsPaused' : 'libraryView.library.pausedTheEngineIsIdle') : v.etaMs != null ? tr('libraryView.library.left', { value: formatEta(v.etaMs) }) : tr('libraryView.library.estimatingTheTimeLeft');
    const lead = !working ? icons.pause(15) : '<i class="an-spin" aria-hidden="true"></i>';
    const html = `<div class="lq-lead${working ? '' : ' is-paused'}" aria-hidden="true">${lead}</div>
      <div class="lq-body">
        <div class="lq-line"><b class="lq-head">${escapeHtml(headline)}</b>${who ? `<span class="lq-who">${escapeHtml(who)}</span>` : ''}${v.detail && working ? `<span class="lq-detail">${escapeHtml(v.detail)}</span>` : ''}</div>
        <div class="lq-bar" role="progressbar" aria-label="${tr('engine.queue.progress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}"><i style="width:${pct}%"></i></div>
        <div class="lq-foot"><span class="lq-pct">${formatPercentValue(pct)}</span><span class="lq-eta">${escapeHtml(eta)}</span></div>
      </div>
      <div class="lq-actions"><button class="chip-btn" data-action="queuePause" aria-label="${v.paused ? tr('libraryView.library.resumeTheAnalysisQueue') : tr('libraryView.library.pauseTheAnalysisQueue')}" title="${v.paused ? tr('libraryView.library.resumeTheAnalysisQueue') : tr('libraryView.library.pauseTheAnalysisQueue')}">${v.paused ? icons.play(12) : icons.pause(12)}<span>${v.paused ? tr('engine.resume') : tr('engine.pause')}</span></button><button class="chip-btn" data-action="queueCancel" aria-label="${tr('libraryView.library.cancelAllQueuedAnalysis')}" title="${tr('libraryView.library.stopTheRunningGameAndClear')}">${icons.close(12)}<span>${tr('libraryView.library.cancelAll')}</span></button></div>`;
    el.hidden = false;
    el.setAttribute('role', 'region');
    el.setAttribute('aria-label', tr('engine.queue.title'));
    if (html !== this.queueHtml) {
      this.queueHtml = html;
      replaceHtml(el, html);
    }
  }

  private async toggleFavourite(id: string): Promise<void> {
    const i = this.items.findIndex((r) => r.id === id);
    if (i < 0) return;
    const row = this.merge(this.items[i] as LibraryRow);
    const next = !row.favourite;
    this.items[i] = { ...(this.items[i] as LibraryRow), favourite: next };
    this.sigs.delete(id);
    this.paint();
    try {
      await this.deps.source.setFavourite(id, next);
      const selectedRow = this.viewRows.find((candidate) => candidate.id === id);
      if (selectedRow) selectedRow.favourite = next;
      this.renderBatch();
      if (this.filters.favourite) this.reload();
    } catch (e) {
      this.items[i] = { ...(this.items[i] as LibraryRow), favourite: !next };
      this.sigs.delete(id);
      this.paint();
      this.deps.toast(tr('libraryView.library.couldNotChangeTheFavourite', { value: localizeError(e) }));
    }
  }

  private async analyse(id: string): Promise<void> {
    try {
      await this.deps.source.requestAnalysis(id);
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotQueueTheAnalysis', { value: localizeError(e) }));
    }
  }

  private async cancel(id: string): Promise<void> {
    try {
      await this.deps.source.cancelAnalysis(id);
    } catch (e) {
      this.deps.toast(tr('libraryView.library.couldNotCancel', { value: localizeError(e) }));
    }
  }

  private onKey(e: KeyboardEvent): void {
    const target = e.target as HTMLElement;
    const li = target.closest<HTMLElement>('.lib-row');
    if (!li || e.ctrlKey || e.metaKey || e.altKey) return;
    const i = Number(li.dataset['index']);
    const page = Math.max(1, Math.floor(this.els.scroll.clientHeight / this.rowH) - 1);
    let next: number | null = null;
    // Arrow keys move between rows; inside a row's own buttons left/right move between them.
    if (e.key === 'ArrowDown') next = i + 1;
    else if (e.key === 'ArrowUp') next = i - 1;
    else if (e.key === 'PageDown') next = i + page;
    else if (e.key === 'PageUp') next = i - page;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = this.items.length - 1;
    else if ((e.key === 'f' || e.key === 'F') && !(target instanceof HTMLInputElement)) {
      const id = li.dataset['id'];
      if (id) void this.toggleFavourite(id);
      e.preventDefault();
      return;
    }
    if (next == null) return;
    e.preventDefault();
    this.focusRow(Math.max(0, Math.min(this.items.length - 1, next)));
  }

  private focusRow(index: number): void {
    this.focusIndex = index;
    const { scroll } = this.els;
    const top = index * this.rowH;
    if (top < scroll.scrollTop) scroll.scrollTop = top;
    else if (top + this.rowH > scroll.scrollTop + scroll.clientHeight) scroll.scrollTop = top + this.rowH - scroll.clientHeight;
    this.paintRows();
    const node = [...this.nodes.values()].find((n) => Number(n.dataset['index']) === index);
    node?.querySelector<HTMLElement>('.lr-main')?.focus({ preventScroll: true });
  }
}
