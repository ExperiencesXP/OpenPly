import { localizeError } from '../i18n/errors';
import { t as tr } from '../i18n';
import type { AppSource, EngineCompareSide, EngineComparison, EngineStatus } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { ReviewSettings } from '../data/types';
import { baseName } from '../logic/engine';
import {
  bestUci,
  compareEngines as summarizeEngines,
  whiteScore,
  type ComparisonSummary,
} from '../logic/engineCompare';
import { formatScore } from '../logic/evalmath';
import { escapeHtml, icons } from './icons';

export interface EngineCompareDeps {
  source: AppSource;
  getSettings(): ReviewSettings;
  toast(message: string): void;
  currentFen(): string;
  openSettings(): void;
  onLoadFen(fen: string): void;
}

interface CachedComparison {
  comparison: EngineComparison;
  summary: ComparisonSummary;
}

interface HistoryEntry {
  key: string;
  fen: string;
  depth: number;
  summary: ComparisonSummary;
  aName: string;
  bName: string;
}

/** Convert up to `max` UCI plies to SAN, stopping at the first illegal move. */
export function sanLine(fen: string, pv: readonly string[], max = 8): string[] {
  const out: string[] = [];
  let at = fen;
  for (const uci of pv.slice(0, max)) {
    const played = playUci(at, uci);
    if (!played) break;
    out.push(played.move.san);
    at = played.chess.fen();
  }
  return out;
}

export function comparisonCacheKey(fen: string, depth: number, secondaryPath: string | null): string {
  return `${fen}|${depth}|${secondaryPath ?? ''}`;
}

/** Render one result card. Kept pure so score POV and SAN conversion are unit-testable. */
export function engineSideHtml(fen: string, side: EngineCompareSide): string {
  const line = side.eval.lines[0];
  const white = whiteScore(side.eval);
  const score = white ? formatScore(white) : '—';
  const best = bestUci(side.eval);
  const bestSan = best ? playUci(fen, best)?.move.san ?? best : '—';
  const pv = line ? sanLine(fen, line.pv, 8) : [];
  const lineHtml = !line
    ? `<p class="ec-pv ec-empty">${tr('boardView.engineCompare.noLegalMoves')}</p>`
    : `<p class="ec-pv">${pv.length ? escapeHtml(pv.join(' ')) : tr('boardView.engineCompare.noPVAvailable')}</p>`;
  return `<article class="ec-side">
    <header><h3>${escapeHtml(side.name || baseName(side.path) || tr('engine.fallbackName'))}</h3><small title="${escapeHtml(side.path)}">${escapeHtml(side.path)}</small></header>
    <strong class="ec-score">${score}</strong>
    <dl><div><dt>${tr('class.best')}</dt><dd>${escapeHtml(bestSan)}</dd></div></dl>
    ${lineHtml}
  </article>`;
}

/** Desktop-backed, session-scoped engine comparison controls, results and history. */
export class EngineComparePanel {
  private fen: string;
  private depth: number;
  private visible = false;
  private running = false;
  private destroyed = false;
  private materialOnly = false;
  private primary: EngineStatus | null = null;
  private result: EngineComparison | null = null;
  private summary: ComparisonSummary | null = null;
  private error = '';
  private readonly cache = new Map<string, CachedComparison>();
  private history: HistoryEntry[] = [];
  private runToken = 0;

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: EngineCompareDeps,
  ) {
    this.fen = deps.currentFen();
    this.depth = this.clampDepth(deps.getSettings().engine_depths?.deep ?? 18);
    this.host.hidden = true;
    this.host.addEventListener('click', this.onClick);
    this.host.addEventListener('change', this.onChange);
    this.render();
  }

  setFen(fen: string): void {
    if (this.destroyed || fen === this.fen) return;
    this.fen = fen;
    this.error = '';
    this.showCachedResult();
    if (this.visible) this.render();
  }

  show(): void {
    if (this.destroyed) return;
    this.visible = true;
    this.host.hidden = false;
    this.setFen(this.deps.currentFen());
    this.showCachedResult();
    this.render();
    void this.loadPrimary();
  }

  hide(): void {
    this.visible = false;
    this.host.hidden = true;
  }

  toggle(): void {
    if (this.visible) this.hide();
    else this.show();
  }

  destroy(): void {
    this.destroyed = true;
    this.visible = false;
    this.runToken += 1;
    this.host.removeEventListener('click', this.onClick);
    this.host.removeEventListener('change', this.onChange);
    this.host.hidden = true;
    this.host.innerHTML = '';
  }

  private readonly onClick = (event: Event): void => {
    const action = (event.target as HTMLElement).closest<HTMLElement>('[data-ec]');
    if (!action) return;
    switch (action.dataset['ec']) {
      case 'close':
        this.hide();
        break;
      case 'compare':
        void this.compare();
        break;
      case 'settings':
        this.deps.openSettings();
        break;
      case 'history': {
        const entry = this.history.find((item) => item.key === action.dataset['key']);
        if (entry) this.deps.onLoadFen(entry.fen);
        break;
      }
    }
  };

  private readonly onChange = (event: Event): void => {
    const input = event.target as HTMLInputElement;
    if (input.matches('[data-ec-depth]')) {
      this.depth = this.clampDepth(input.valueAsNumber);
      this.error = '';
      this.showCachedResult();
      this.render();
    } else if (input.matches('[data-ec-material]')) {
      this.materialOnly = input.checked;
      this.render();
    }
  };

  private clampDepth(value: number): number {
    return Number.isFinite(value) ? Math.max(1, Math.min(40, Math.round(value))) : 18;
  }

  private secondaryPath(): string {
    return this.deps.getSettings().engine_compare_path?.trim() ?? '';
  }

  private currentKey(): string {
    return comparisonCacheKey(this.fen, this.depth, this.secondaryPath());
  }

  private showCachedResult(): void {
    const cached = this.cache.get(this.currentKey());
    this.result = cached?.comparison ?? null;
    this.summary = cached?.summary ?? null;
  }

  private async loadPrimary(): Promise<void> {
    if (typeof this.deps.source.engineStatus !== 'function') return;
    try {
      const status = await this.deps.source.engineStatus();
      if (this.destroyed) return;
      this.primary = status;
      if (this.visible) this.render();
    } catch {
      // The compare command reports a missing primary precisely; the row keeps its generic label.
    }
  }

  private readDepth(): number {
    const input = this.host.querySelector<HTMLInputElement>('[data-ec-depth]');
    return this.clampDepth(input?.valueAsNumber ?? this.depth);
  }

  private async compare(): Promise<void> {
    if (this.running || this.destroyed) return;
    const compare = this.deps.source.compareEngines;
    if (!compare) {
      this.error = tr('boardView.engineCompare.engineComparisonIsAvailableInThe');
      this.render();
      return;
    }
    const secondaryPath = this.secondaryPath();
    if (!secondaryPath) {
      this.error = tr('boardView.engineCompare.noComparisonEngineIsConfiguredAdd');
      this.render();
      return;
    }
    this.depth = this.readDepth();
    const fen = this.fen;
    const depth = this.depth;
    const key = comparisonCacheKey(fen, depth, secondaryPath);
    const cached = this.cache.get(key);
    if (cached) {
      this.result = cached.comparison;
      this.summary = cached.summary;
      this.error = '';
      this.render();
      return;
    }

    const token = ++this.runToken;
    this.running = true;
    this.error = '';
    this.result = null;
    this.summary = null;
    this.render();
    try {
      const comparison = await compare.call(this.deps.source, fen, depth, secondaryPath);
      if (this.destroyed || token !== this.runToken) return;
      const summary = summarizeEngines(comparison.a.eval, comparison.b.eval);
      const cachedResult = { comparison, summary };
      this.cache.set(key, cachedResult);
      this.history = [
        {
          key,
          fen,
          depth,
          summary,
          aName: comparison.a.name,
          bName: comparison.b.name,
        },
        ...this.history.filter((entry) => entry.key !== key),
      ];
      if (this.currentKey() === key) {
        this.result = comparison;
        this.summary = summary;
      }
    } catch (error) {
      if (this.destroyed || token !== this.runToken) return;
      const message = localizeError(error);
      if (this.currentKey() === key) {
        this.error = message;
        this.result = null;
        this.summary = null;
      }
      this.deps.toast(tr('boardView.engineCompare.engineComparisonFailed', { value: message }));
    } finally {
      if (token === this.runToken && !this.destroyed) {
        this.running = false;
        if (this.visible) this.render();
      }
    }
  }

  private historyHtml(): string {
    const entries = this.history.filter((entry) => !this.materialOnly || entry.summary.material);
    const list = entries.length
      ? `<div class="ec-history-list">${entries.map((entry) => {
          const current = entry.fen === this.fen;
          return `<button type="button" class="ec-history-entry${current ? ' is-current' : ''}${entry.summary.material ? ' is-material' : ''}" data-ec="history" data-key="${escapeHtml(entry.key)}"${current ? ' aria-current="true"' : ''}>
            <span>${escapeHtml(entry.summary.headline)}</span>
            <small>${tr('boardView.engineCompare.vsDepth', { value: escapeHtml(entry.aName), value2: escapeHtml(entry.bName), value3: entry.depth })}</small>
            ${entry.summary.material ? `<b>${tr('boardView.engineCompare.material')}</b>` : ''}
          </button>`;
        }).join('')}</div>`
      : `<p class="ec-empty">${this.materialOnly && this.history.length ? tr('boardView.engineCompare.noMaterialComparisonsYet') : tr('boardView.engineCompare.noComparisonsYet')}</p>`;
    return `<section class="ec-history">
      <header><h3>${tr('boardView.engineCompare.history')}</h3><label><input type="checkbox" data-ec-material ${this.materialOnly ? 'checked' : ''}> ${tr('boardView.engineCompare.materialOnly')}</label></header>
      ${list}
    </section>`;
  }

  private render(): void {
    if (this.destroyed) return;
    this.host.hidden = !this.visible;
    const secondary = this.secondaryPath();
    const primaryPath = this.primary?.path ?? '';
    const primaryName = this.primary?.name || (primaryPath ? baseName(primaryPath) : tr('boardView.engineCompare.configuredEngine'));
    const supported = typeof this.deps.source.compareEngines === 'function';
    const disabled = this.running || !secondary || !supported;
    const primaryRow = `<div class="ec-engine-row"><span>${tr('boardView.engineCompare.primary')}</span><b>${escapeHtml(primaryName)}</b>${primaryPath ? `<small>${escapeHtml(primaryPath)}</small>` : ''}</div>`;
    const secondaryRow = secondary
      ? `<div class="ec-engine-row"><span>${tr('boardView.engineCompare.comparison')}</span><b>${escapeHtml(baseName(secondary))}</b><small>${escapeHtml(secondary)}</small></div>`
      : `<div class="ec-engine-row ec-missing"><span>${tr('boardView.engineCompare.comparison')}</span><b>${tr('boardView.engineCompare.noComparisonEngineConfigured')}</b><button class="chip-btn" type="button" data-ec="settings">${tr('boardView.engineCompare.openSettings')}</button></div>`;
    const unsupported = supported ? '' : `<p class="ec-hint">${tr('boardView.engineCompare.engineComparisonIsAvailableInThe')}</p>`;
    const status = this.running ? `<p class="ec-status" role="status">${tr('boardView.engineCompare.analysingWithBothEngines')}</p>` : '';
    const error = this.error ? `<p class="ec-error" role="alert">${escapeHtml(this.error)}</p>` : '';
    const results = this.result && this.summary
      ? `<div class="ec-results">${engineSideHtml(this.result.fen, this.result.a)}${engineSideHtml(this.result.fen, this.result.b)}</div>
         <div class="ec-verdict is-${this.summary.agreement}" role="status"><b>${escapeHtml(this.summary.headline)}</b><p>${escapeHtml(this.summary.detail)}</p></div>`
      : '';
    this.host.innerHTML = `<header class="an-card-head ec-head"><h2>${tr('boardView.engineCompare.engineComparison')}</h2><button class="icon-btn" type="button" data-ec="close" aria-label="${tr('boardView.engineCompare.closeEngineComparison')}">${icons.close(18)}</button></header>
      <div class="ec-engines">${primaryRow}${secondaryRow}</div>
      <div class="ec-controls"><label>${tr('settings.depth')} <input type="number" data-ec-depth min="1" max="40" step="1" value="${this.depth}" ${this.running ? 'disabled' : ''}></label><button class="chip-btn" type="button" data-primary data-ec="compare" ${disabled ? 'disabled' : ''}>${tr('boardView.engineCompare.compare')}</button></div>
      ${unsupported}${status}${error}${results}${this.historyHtml()}`;
  }
}
