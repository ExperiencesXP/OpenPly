import { localizeError } from '../i18n/errors';
import { formatNumber, t as tr, tn } from '../i18n';
import type { AppSource, PositionLookupResult, PositionMatch } from '../data/appTypes';
import { formatPlayed } from '../logic/library';
import { escapeHtml, icons } from './icons';

export const POSITION_SEARCH_STEP = [100, 250, 500] as const;

export interface PositionMatchesView {
  loading: boolean;
  error: string | null;
  result: PositionLookupResult | null;
}

export interface PositionMatchesMarkupOptions {
  /** Data attribute name on the match button (`data-action` in Review, `data-pm` in Analysis). */
  attr: 'action' | 'pm';
  openAction: string;
  moreAction: string;
}

/** Shared body markup for both Game Review and the Analysis board. */
export function renderPositionMatchesBody(
  view: PositionMatchesView,
  opts: PositionMatchesMarkupOptions,
): string {
  const key = `data-${opts.attr}`;
  if (view.loading && !view.result) {
    return `<p class="rv-muted" role="status">${escapeHtml(tr('boardView.reviewPanels.searchingArchivedGames'))}</p>`;
  }
  if (view.error) {
    return `<p class="is-wrong" role="alert">${escapeHtml(view.error)}</p>`;
  }
  const res = view.result;
  if (!res) return '';

  const indexing = res.index_complete === false && res.total_games != null && res.indexed_games != null
    ? `<p class="pm-status rv-muted" role="status">${escapeHtml(tr('positionSearch.indexing', {
        indexed: formatNumber(res.indexed_games),
        total: formatNumber(res.total_games),
      }))}</p>`
    : '';

  if (res.matches.length === 0) {
    return `${indexing}<p class="rv-muted">${escapeHtml(tr('boardView.reviewPanels.noArchivedGamesReachThisPosition'))}</p>`;
  }

  const now = Date.now();
  const items = res.matches
    .map((m: PositionMatch) => `<li class="pm-item">
      <button class="pm-link" type="button" ${key}="${opts.openAction}" data-id="${escapeHtml(m.game_id)}" data-ply="${m.ply}">
        <span class="pm-players">${tr('boardView.openingExplorer.vs', { value: escapeHtml(m.white), value2: escapeHtml(m.black) })}</span>
        <span class="pm-meta">${tr('boardView.reviewPanels.ply', {
          value: m.ply,
          value2: m.played_san ? ` ${tr('boardView.reviewPanels.next', { value: escapeHtml(m.played_san) })}` : '',
          value3: escapeHtml(m.result),
          value4: m.started_at ? ` · ${escapeHtml(formatPlayed(m.started_at, now))}` : '',
          value5: m.is_current_game ? ` ${tr('boardView.reviewPanels.currentGame')}` : '',
        })}</span>
      </button>
    </li>`)
    .join('');

  const summary = res.total_matches > res.matches.length
    ? tr('positionSearch.showing', {
        shown: formatNumber(res.matches.length),
        total: formatNumber(res.total_matches),
      })
    : tn('boardView.reviewPanels.matches', res.total_matches);

  const canLoadMore = res.total_matches > res.matches.length && res.matches.length < 500;
  const moreBtn = canLoadMore
    ? `<div class="pm-foot"><button class="chip-btn" type="button" ${key}="${opts.moreAction}"${view.loading ? ' disabled' : ''}>${escapeHtml(tr('positionSearch.showMore'))}</button></div>`
    : '';

  return `${indexing}<p class="rv-muted">${escapeHtml(summary)}</p><ul class="pm-list">${items}</ul>${moreBtn}`;
}

export function nextPositionSearchLimit(current: number): number {
  for (const step of POSITION_SEARCH_STEP) {
    if (step > current) return step;
  }
  return 500;
}

export interface AnalysisPositionSearchDeps {
  source: Pick<AppSource, 'reviewFindPosition'>;
  openGame(gameId: string, ply: number): void;
  onToggle?(open: boolean): void;
  onCloseWithFocus?(): void;
}

/** Position search card inside the Analysis board sidebar. */
export class PositionMatchesPanel {
  private open = false;
  private loading = false;
  private fen = '';
  private currentGameId: string | null = null;
  private limit: number = POSITION_SEARCH_STEP[0];
  private result: PositionLookupResult | null = null;
  private error: string | null = null;
  private token = 0;
  private lastHtml = '';
  private pollTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: AnalysisPositionSearchDeps,
  ) {
    host.addEventListener('click', (event) => {
      const target = (event.target as HTMLElement).closest<HTMLElement>('[data-pm]');
      if (!target) return;
      const action = target.dataset['pm'];
      if (action === 'close') {
        this.setOpen(false, true);
      } else if (action === 'more') {
        this.limit = nextPositionSearchLimit(this.limit);
        void this.query(false);
      } else if (action === 'open' && target.dataset['id']) {
        const ply = Number(target.dataset['ply'] ?? '0');
        this.deps.openGame(target.dataset['id'], Number.isFinite(ply) ? ply : 0);
      }
    });
    host.addEventListener('keydown', (event: KeyboardEvent) => {
      if (event.key === 'Escape' && this.open) {
        event.preventDefault();
        event.stopPropagation();
        this.setOpen(false, true);
      }
    });
  }

  get isOpen(): boolean {
    return this.open;
  }

  toggle(fen: string, currentGameId: string | null): void {
    this.fen = fen;
    this.currentGameId = currentGameId;
    this.setOpen(!this.open);
  }

  setOpen(open: boolean, returnFocus = false): void {
    if (this.open === open) return;
    const hadFocus = returnFocus || this.containsActiveElement();
    this.open = open;
    this.clearPoll();
    this.deps.onToggle?.(open);
    if (!open) {
      this.token++;
      this.render();
      if (hadFocus) this.deps.onCloseWithFocus?.();
      return;
    }
    this.limit = POSITION_SEARCH_STEP[0];
    this.result = null;
    this.error = null;
    void this.query(true);
  }

  /** Update the target board position; queries automatically when the panel is open. */
  setPosition(fen: string, currentGameId: string | null): void {
    const changed = fen !== this.fen || currentGameId !== this.currentGameId;
    this.fen = fen;
    this.currentGameId = currentGameId;
    if (!this.open || !changed) return;
    this.limit = POSITION_SEARCH_STEP[0];
    this.result = null;
    this.error = null;
    void this.query(true);
  }

  /** Resume polling if returning to Analysis while indexing was still incomplete. */
  activate(): void {
    if (this.open && this.fen && (this.result == null || this.result.index_complete === false)) {
      void this.query(false);
    }
  }

  /** Cancel in-flight lookups and background polling when leaving the Analysis screen. */
  deactivate(): void {
    this.token++;
    this.clearPoll();
  }

  /** Refresh labels after a locale change. */
  rerender(): void {
    if (this.open) this.render();
  }

  private containsActiveElement(): boolean {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    return Boolean(active && typeof this.host.contains === 'function' && this.host.contains(active));
  }

  private clearPoll(): void {
    if (this.pollTimer != null) {
      clearTimeout(this.pollTimer);
      this.pollTimer = null;
    }
  }

  private async query(resetResult: boolean): Promise<void> {
    this.clearPoll();
    const lookup = this.deps.source.reviewFindPosition;
    if (!lookup) {
      this.loading = false;
      this.result = null;
      this.error = tr('reviewAction.positionLookupUnavailable');
      this.render();
      return;
    }
    const token = ++this.token;
    this.loading = true;
    this.error = null;
    if (resetResult) this.result = null;
    this.render();
    try {
      const result = await lookup.call(this.deps.source, this.fen, this.currentGameId, this.limit);
      if (token !== this.token || !this.open) return;
      this.loading = false;
      this.result = result;
      this.error = null;
      this.render();
      if (result.index_complete === false) {
        this.pollTimer = setTimeout(() => {
          if (this.open && token === this.token) void this.query(false);
        }, 1500);
      }
    } catch (error) {
      if (token !== this.token || !this.open) return;
      this.loading = false;
      this.error = localizeError(error);
      this.render();
    }
  }

  private render(): void {
    this.host.hidden = !this.open;
    if (!this.open) {
      if (this.lastHtml !== '') {
        this.host.innerHTML = '';
        this.lastHtml = '';
      }
      return;
    }
    this.host.setAttribute('aria-label', tr('boardView.reviewPanels.findThisPositionInMyGames'));
    const body = renderPositionMatchesBody(
      { loading: this.loading, error: this.error, result: this.result },
      { attr: 'pm', openAction: 'open', moreAction: 'more' },
    );
    const html = `
      <header class="an-card-head">
        <h2>${tr('boardView.reviewPanels.thisPositionInMyGames', { value: icons.search(15) })}</h2>
        <button class="chip-btn" type="button" data-pm="close">${icons.close(14)}<span>${escapeHtml(tr('settings.close'))}</span></button>
      </header>
      ${body}`;
    if (html === this.lastHtml) return;

    const active = typeof document !== 'undefined' ? document.activeElement : null;
    const hadFocus = Boolean(active && typeof this.host.contains === 'function' && this.host.contains(active));
    const focusedBtn = hadFocus && active instanceof HTMLElement ? active.closest<HTMLElement>('[data-pm]') : null;
    const focusKey = focusedBtn
      ? { pm: focusedBtn.dataset['pm'], id: focusedBtn.dataset['id'], ply: focusedBtn.dataset['ply'] }
      : null;

    this.host.innerHTML = html;
    this.lastHtml = html;

    if (hadFocus && focusKey && typeof this.host.querySelector === 'function') {
      const selector = focusKey.pm === 'open' && focusKey.id != null
        ? `[data-pm="open"][data-id="${CSS.escape(focusKey.id)}"][data-ply="${CSS.escape(focusKey.ply ?? '')}"]`
        : focusKey.pm
          ? `[data-pm="${CSS.escape(focusKey.pm)}"]`
          : null;
      const next = (selector ? this.host.querySelector<HTMLElement>(selector) : null)
        ?? this.host.querySelector<HTMLElement>('[data-pm]');
      next?.focus({ preventScroll: true });
    }
  }
}
