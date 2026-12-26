import { t as tr, tn } from '../../../i18n';
import { parsePuzzleInput } from '../../../logic/puzzles';
import { Chess } from 'chess.js';
import { addResult, emptyTotals, loadTrainingTotals, recordTraining, type TrainingTotals } from '../../../data/trainingResults';
import { describeTimeControl, formatClock, formatThink } from '../../../logic/clock';
import {
  budgetPresetsForDrill,
  moveQualityText,
  categoryLabel,
  clockResult,
  loadClockDrills,
  pressureLabel,
  scoreClockDecision,
  type ClockAttemptReport,
  type ClockDrill,
  type ClockDrillCategory,
  type ClockDrillSourceKind,
} from '../../../logic/clockTrainer';
import type { TrainSectionDeps } from '../registry';
import { ClockBoard, type ClockBoardArrow } from './board';

type CategoryFilter = 'all' | ClockDrillCategory;
type SourceFilter = 'all' | ClockDrillSourceKind;

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, (char) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[char] as string);
}

function scoreTone(score: number): 'good' | 'warn' | 'bad' {
  if (score >= 80) return 'good';
  if (score >= 55) return 'warn';
  return 'bad';
}

function categoryBadgeClass(category: ClockDrillCategory): string {
  if (category === 'time_trouble') return 'trainer-badge clock-badge--trouble';
  if (category === 'excessive_think') return 'trainer-badge clock-badge--slow';
  return 'trainer-badge clock-badge--impulsive';
}

function uciToSan(fen: string, uci: string): string {
  const chess = new Chess(fen);
  const clean = uci.trim().toLowerCase();
  try {
    const m = chess.move({
      from: clean.slice(0, 2),
      to: clean.slice(2, 4),
      promotion: clean[4] as 'q' | 'r' | 'b' | 'n' | undefined,
    });
    return m?.san ?? uci;
  } catch {
    return uci;
  }
}

export class ClockTrainerView {
  private drills: ClockDrill[] = [];
  private categoryFilter: CategoryFilter = 'all';
  private sourceFilter: SourceFilter = 'all';
  private activeDrillId: string | null = null;
  private selectedMoveUci: string | null = null;
  private selectedBudgetMs = 10_000;
  private scoreVersion = 0;
  private scoring = false;
  private report: ClockAttemptReport | null = null;
  private paintKey = '';
  private stats: TrainingTotals = emptyTotals();
  /** What went wrong with the saved results, shown next to the totals. */
  private statsProblem = '';
  private board: ClockBoard | null = null;
  private disposed = false;
  /** Aborted on dispose: the host is shared with the other Train sections, so no handler may outlive this view. */
  private readonly listeners = new AbortController();

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: TrainSectionDeps,
  ) {
    const signal = this.listeners.signal;
    host.addEventListener('click', (event) => { if (!this.disposed) void this.onClick(event); }, { signal });
    host.addEventListener('input', (event) => { if (!this.disposed) this.onInput(event); }, { signal });
    host.addEventListener('submit', (event) => {
      event.preventDefault();
      const input = this.host.querySelector<HTMLInputElement>('.puzzle-entry input');
      const drill = this.activeDrill();
      if (!input || !drill || this.report || this.scoring) return;
      const move = parsePuzzleInput(drill.fen, input.value);
      if (!move) {
        this.host.querySelector('[role="alert"].puzzle-notice')!.textContent = tr('training.puzzles.enterALegalMoveInChess');
        input.select();
        return;
      }
      this.selectedMoveUci = move;
      this.render();
      this.host.querySelector<HTMLElement>('[data-action="clear-move"]')?.focus();
    }, { signal });
    host.addEventListener('change', (event) => { if (!this.disposed) this.onChange(event); }, { signal });
  }

  async start(): Promise<void> {
    void this.loadStats();
    this.host.innerHTML = `<section class="trainer"><p class="trainer-empty">${tr('training.clock.loadingClockManagementPositions')}</p></section>`;
    try {
      this.drills = await loadClockDrills(this.deps.source);
      if (this.disposed) return;
      const first = this.drills[0] ?? null;
      this.activeDrillId = first?.id ?? null;
      if (first) this.resetSelectionFor(first);
      this.render();
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      this.deps.toast(msg);
      this.host.innerHTML = `<section class="trainer"><p class="trainer-empty" role="alert">${tr('training.clock.couldNotLoadClockTrainer', { value: esc(msg) })}</p></section>`;
    }
  }

  private async loadStats(): Promise<void> {
    try {
      const stats = await loadTrainingTotals(this.deps.source, 'clock');
      if (this.disposed) return;
      this.stats = stats;
      this.paintStats();
    } catch (error) {
      console.warn('Training results: archive unavailable', error);
      this.paintStats(tr('training.results.couldNotLoad'));
    }
  }

  private paintStats(problem = ''): void {
    if (this.disposed) return;
    this.statsProblem = problem;
    const strip = this.host.querySelector<HTMLElement>('.trainer-stats');
    if (strip) strip.innerHTML = this.statsHtml();
  }

  dispose(): void {
    this.disposed = true;
    this.listeners.abort();
    this.board?.dispose();
    this.board = null;
  }

  private filteredDrills(): ClockDrill[] {
    return this.drills.filter((drill) => {
      if (this.categoryFilter !== 'all' && drill.category !== this.categoryFilter) return false;
      if (this.sourceFilter !== 'all' && drill.source !== this.sourceFilter) return false;
      return true;
    });
  }

  private activeDrill(): ClockDrill | null {
    const list = this.filteredDrills();
    if (list.length === 0) return null;
    return list.find((d) => d.id === this.activeDrillId) ?? list[0] ?? null;
  }

  private resetSelectionFor(drill: ClockDrill): void {
    this.selectedMoveUci = null;
    this.scoreVersion++;
    this.scoring = false;
    this.report = null;
    const presets = budgetPresetsForDrill(drill);
    this.selectedBudgetMs = presets[1]?.ms ?? Math.min(10_000, Math.max(1_000, Math.floor(drill.userClockBeforeMs / 2)));
  }

  private selectDrill(id: string): void {
    this.activeDrillId = id;
    const drill = this.activeDrill();
    if (drill) this.resetSelectionFor(drill);
    this.render();
  }

  private nextDrill(): void {
    const list = this.filteredDrills();
    if (list.length === 0) return;
    const current = this.activeDrill();
    const idx = current ? list.findIndex((d) => d.id === current.id) : -1;
    const next = list[(idx + 1) % list.length];
    if (next) this.selectDrill(next.id);
  }

  private async submitDecision(): Promise<void> {
    const drill = this.activeDrill();
    if (!drill || !this.selectedMoveUci || this.scoring) return;

    const version = ++this.scoreVersion;
    const current = () => !this.disposed && version === this.scoreVersion && drill === this.activeDrill();
    this.scoring = true;
    this.render();

    try {
      const evalFn = this.deps.source.analysePosition
        ? (fen: string, depth: number) =>
            this.deps.source.analysePosition!(fen, depth).catch(() => null)
        : undefined;
      const report = await scoreClockDecision(drill, this.selectedMoveUci, this.selectedBudgetMs, evalFn);
      if (!current()) return;
      this.report = report;
      const result = clockResult(drill, report);
      this.stats = addResult(this.stats, result);
      recordTraining(this.deps.source, result).then(() => this.paintStats(), (error: unknown) => {
        console.warn('Training results: not saved', error);
        this.paintStats(tr('training.results.notSaved'));
      });
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      if (current()) this.deps.toast(msg);
    } finally {
      if (current()) {
        this.scoring = false;
        this.render();
      }
    }
  }

  private statsHtml(): string {
    const { completed, score_sum, details } = this.stats;
    const average = (sum = 0) => (completed > 0 ? `${Math.round(sum / completed)}%` : '—');
    return `<div class="trainer-stat"><strong>${completed}</strong><span>${tr('training.clock.positions')}</span></div>
            <div class="trainer-stat"><strong>${average(score_sum)}</strong><span>${tr('training.clock.combined')}</span></div>
            <div class="trainer-stat"><strong>${average(details['move'])}</strong><span>${tr('training.clock.moves')}</span></div>
            <div class="trainer-stat"><strong>${average(details['time'])}</strong><span>${tr('training.clock.time')}</span></div>
            ${this.stats.undated > 0 ? `<p class="trainer-stats-note">${tn('training.results.undated', this.stats.undated)}</p>` : ''}
            ${this.statsProblem ? `<p class="trainer-stats-note" role="status">${this.statsProblem}</p>` : ''}`;
  }

  /** Ask Coach joins once the attempt is scored and the engine's line is shown. */
  private paintCoach(): void {
    const drill = this.activeDrill();
    if (!drill || !this.report) {
      this.deps.coach?.hide();
      return;
    }
    this.deps.coach?.show({
      key: `clock:${drill.id}`,
      fen: drill.fen,
      solution: [drill.bestUci],
      solved: this.report.chosenMoveUci === drill.bestUci,
      gameId: drill.origin?.gameId ?? null,
      ply: drill.origin?.ply ?? null,
    });
  }

  private render(): void {
    this.paintCoach();
    const filtered = this.filteredDrills();
    const drill = this.activeDrill();
    const catFilters: [CategoryFilter, string][] = [
      ['all', tr('training.clock.allMoments')],
      ['time_trouble', tr('training.clock.timeTrouble')],
      ['excessive_think', tr('training.clock.spentTooLong')],
      ['impulsive', tr('training.clock.impulsive')],
    ];
    const sourceFilters: [SourceFilter, string][] = [
      ['all', tr('training.clock.allSources')],
      ['game', tr('training.clock.myGames')],
      ['curated', tr('training.clock.curated')],
    ];

    this.board?.dispose();
    this.board = null;

    // Choosing a move or a budget repaints the section, so keep the reader's place in the card.
    const paintKey = `${drill?.id ?? ''}|${this.report ? 'scored' : 'input'}`;
    const panelTop = paintKey === this.paintKey ? (this.host.querySelector('.trainer-panel')?.scrollTop ?? 0) : 0;
    this.paintKey = paintKey;

    this.host.innerHTML = `
      <section class="trainer">
        <header class="practice-home-head">
          <div>
            <p class="practice-kicker">${tr('training.clock.practicalDECISIONMAKING')}</p>
            <h2>${tr('training.clock.clockManagementTrainer')}</h2>
            <p>${tr('training.clock.positionsRecreatedWithTheirOriginalClock')}</p>
          </div>
          <div class="trainer-stats" aria-label="${tr('training.clock.clockTrainerSessionStats')}">
            ${this.statsHtml()}
          </div>
        </header>

        <div class="trainer-toolbar">
          <div class="trainer-filters">
            <div class="trainer-segment" role="group" aria-label="${tr('training.clock.filterByClockHabit')}">
              ${catFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="trainer-chip" data-action="category" data-value="${id}" aria-pressed="${this.categoryFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
            <div class="trainer-segment" role="group" aria-label="${tr('training.clock.filterBySource')}">
              ${sourceFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="trainer-chip" data-action="source" data-value="${id}" aria-pressed="${this.sourceFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
          </div>
          <div class="trainer-picker">
            <select aria-label="${tr('training.clock.chooseAClockManagementPosition')}" data-action="pick-drill" ${filtered.length === 0 ? 'disabled' : ''}>
              ${filtered
                .map(
                  (item, idx) =>
                    `<option value="${esc(item.id)}" ${drill?.id === item.id ? 'selected' : ''}>${idx + 1}. ${esc(item.title)} · ${esc(categoryLabel(item.category))}</option>`,
                )
                .join('')}
            </select>
            <button type="button" class="btn chip-btn" data-action="next-drill" ${filtered.length <= 1 ? 'disabled' : ''}>${tr('training.clock.nextPosition')}</button>
          </div>
        </div>

        ${drill ? this.workspaceHtml(drill) : `<div class="trainer-empty">${tr('training.clock.noClockManagementPositionsMatchThe')}</div>`}
      </section>
    `;
    const panel = this.host.querySelector('.trainer-panel');
    if (panel) panel.scrollTop = panelTop;

    if (drill) {
      const boardHost = this.host.querySelector<HTMLElement>('.clock-board');
      if (boardHost) {
        this.board = new ClockBoard(boardHost, (uci) => {
          if (this.report || this.scoring) return;
          this.selectedMoveUci = uci;
          this.render();
        });
        const arrows: ClockBoardArrow[] = [];
        if (this.report) {
          arrows.push({
            orig: drill.bestUci.slice(0, 2),
            dest: drill.bestUci.slice(2, 4),
            brush: 'green',
          });
          if (this.report.chosenMoveUci !== drill.bestUci) {
            arrows.push({
              orig: this.report.chosenMoveUci.slice(0, 2),
              dest: this.report.chosenMoveUci.slice(2, 4),
              brush: this.report.moveQualityScore >= 75 ? 'blue' : 'red',
            });
          }
        } else if (this.selectedMoveUci) {
          arrows.push({
            orig: this.selectedMoveUci.slice(0, 2),
            dest: this.selectedMoveUci.slice(2, 4),
            brush: 'blue',
          });
        }
        this.board.update({
          fen: drill.fen,
          orientation: drill.sideToMove,
          interactive: !this.report && !this.scoring,
          lastMove: drill.lastMoveUci,
          arrows,
        });
      }
    }
  }

  private workspaceHtml(drill: ClockDrill): string {
    const tcLabel =
      describeTimeControl({
        initial_ms: drill.timeControl.initialMs,
        increment_ms: drill.timeControl.incrementMs,
        delay_ms: 0,
        delay_kind: 'none',
        daily_seconds_per_move: null,
      }) || drill.timeControl.raw;

    const maxSliderMs = Math.max(2_000, drill.userClockBeforeMs);
    const stepMs = maxSliderMs <= 30_000 ? 500 : 1_000;
    const clampedBudget = Math.min(maxSliderMs, Math.max(500, this.selectedBudgetMs));
    const projectedAfterMs =
      clampedBudget >= drill.userClockBeforeMs
        ? 0
        : Math.max(0, drill.userClockBeforeMs - clampedBudget + drill.timeControl.incrementMs);
    const clockSharePct = Math.min(100, Math.round((clampedBudget / Math.max(1_000, drill.userClockBeforeMs)) * 100));
    const presets = budgetPresetsForDrill(drill);
    const selectedSan = this.selectedMoveUci ? uciToSan(drill.fen, this.selectedMoveUci) : null;

    const decisionBody = this.report
      ? this.reportHtml(drill, this.report)
      : `
        <div class="clock-step">
          <div class="clock-step-label">
            <span>${tr('training.clock.1ChooseYourMoveOnThe')}</span>
            <span>${drill.sideToMove === 'w' ? tr('training.clock.whiteToMove') : tr('training.clock.blackToMove')}</span>
          </div>
          <div class="clock-move-box">
            ${selectedSan
                ? `<span class="clock-move-san">${esc(selectedSan)}</span>
                   <button type="button" class="btn chip-btn" data-action="clear-move">${tr('training.clock.change')}</button>`
                : `<span class="clock-move-placeholder">${tr('training.clock.dragOrClickAPieceOn')}</span>`}
          </div>
          ${selectedSan ? '' : `<form class="puzzle-entry">
            <input autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="${tr('training.puzzles.enterAMoveInSANOr')}" placeholder="${tr('training.puzzles.typeAMoveEGNf3')}">
            <button>${tr('training.puzzles.play')}</button>
          </form><div class="puzzle-notice is-error" role="alert"></div>`}
        </div>

        <div class="clock-step">
          <div class="clock-step-label">
            <span>${tr('training.clock.2ChooseYourTimeBudget')}</span>
            <span>${tr('training.clock.evenPace', { value: esc(formatThink(drill.evenPaceBudgetMs)) })}</span>
          </div>
          <div class="clock-presets" role="group" aria-label="${tr('training.clock.timeBudgetPresets')}">
            ${presets
              .map(
                (p) =>
                  `<button type="button" class="clock-preset" data-action="preset" data-ms="${p.ms}" aria-pressed="${clampedBudget === p.ms}">
                    <strong>${esc(p.label)}</strong>
                    <span>${esc(formatThink(p.ms))}</span>
                  </button>`,
              )
              .join('')}
          </div>
          <div class="clock-slider-row">
            <input
              type="range"
              aria-label="${tr('training.clock.timeBudgetInMilliseconds')}"
              data-role="budget-slider"
              min="500"
              max="${maxSliderMs}"
              step="${stepMs}"
              value="${clampedBudget}"
            />
            <span class="clock-budget-value" data-role="budget-readout">${esc(formatThink(clampedBudget))}</span>
          </div>
          <div class="clock-projection" data-role="budget-projection">
            <span>${tr('training.clock.clockAfterMove', { value: drill.timeControl.incrementMs > 0 ? ` ${tr('training.clock.sInc', { value: Math.round(drill.timeControl.incrementMs / 1000) })}` : '' })} <strong>${clampedBudget >= drill.userClockBeforeMs ? tr('training.clock.0000Flag') : esc(formatClock(projectedAfterMs))}</strong></span>
            <span>${tr('training.clock.ofClock', { value: clockSharePct })}</span>
          </div>
        </div>

        <div class="clock-actions">
          <button type="button" class="btn btn-primary" data-action="submit" ${!this.selectedMoveUci || this.scoring ? 'disabled' : ''}>${this.scoring ? tr('training.clock.scoringDecision') : tr('training.clock.scoreMoveTimeBudget')}</button>
        </div>
      `;

    const displayUserClock = this.report ? this.report.resultingClockMs : drill.userClockBeforeMs;

    return `
      <div class="trainer-layout">
        <div class="trainer-board-col">
          <div class="clock-bar clock-bar--top">
            <div class="clock-player">
              <strong>${esc(drill.origin?.opponent ?? tr('settings.opponent'))}</strong>
              <span>${drill.sideToMove === 'w' ? tr('summary.black') : tr('summary.white')} · ${esc(tcLabel)}</span>
            </div>
            <div class="clock-readout">${esc(formatClock(drill.opponentClockBeforeMs))}</div>
          </div>

          <div class="clock-board"></div>

          <div class="clock-bar clock-bar--bottom clock-bar--active">
            <div class="clock-player">
              <strong>${tr('training.clock.you', { value: drill.sideToMove === 'w' ? tr('summary.white') : tr('summary.black') })}</strong>
              <span>${esc(pressureLabel(drill.pressure))} · ${esc(tcLabel)}</span>
            </div>
            <div class="clock-readout" data-pressure="${esc(drill.pressure)}">${esc(formatClock(displayUserClock))}</div>
          </div>
        </div>

        <aside class="trainer-panel">
          <div class="trainer-meta">
            <div class="trainer-badges">
              <span class="${categoryBadgeClass(drill.category)}">${esc(categoryLabel(drill.category))}</span>
              <span class="trainer-badge">${drill.source === 'game' ? tr('training.clock.yourGame') : tr('training.clock.curated')}</span>
              <span class="trainer-badge">${esc(tcLabel)}</span>
            </div>
            <h3>${esc(drill.title)}</h3>
            <p>${esc(drill.contextNote)}</p>
          </div>

          ${decisionBody}

          <div class="clock-actions">
            ${this.report
                ? `<button type="button" class="btn chip-btn" data-action="retry">${tr('insights.tryAgain')}</button>
                   <button type="button" class="btn btn-primary" data-action="next-drill">${tr('training.clock.nextPosition')}</button>`
                : ''}
            <button type="button" class="btn chip-btn" data-action="open-analysis">${tr('training.clock.openInAnalysis')}</button>
            ${drill.origin
                ? `<button type="button" class="btn chip-btn" data-action="open-review">${tr('training.clock.reviewGame')}</button>`
                : ''}
          </div>
        </aside>
      </div>
    `;
  }

  private reportHtml(drill: ClockDrill, report: ClockAttemptReport): string {
    const verdictLabel =
      report.timeVerdict === 'well_paced'
        ? tr('training.clock.wellPaced')
        : report.timeVerdict === 'too_fast'
          ? tr('training.clock.tooFast')
          : report.timeVerdict === 'too_slow'
            ? tr('training.clock.tooSlow')
            : tr('training.clock.flagged');

    return `
      <div class="trainer-scoreboard" aria-label="${tr('training.clock.clockDecisionScoreBreakdown')}">
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.combinedScore)}">${report.combinedScore}</strong>
          <span>${tr('training.clock.combinedMore')}</span>
        </div>
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.moveQualityScore)}">${report.moveQualityScore}</strong>
          <span>${tr('training.clock.move', { value: esc(moveQualityText(report.moveLabel)) })}</span>
        </div>
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.timeAllocationScore)}">${report.timeAllocationScore}</strong>
          <span>${tr('training.clock.timeMore', { value: esc(verdictLabel) })}</span>
        </div>
      </div>

      <div class="clock-feedback-card">
        <p><strong>${tr('training.clock.moveQuality')}</strong> ${esc(report.moveFeedback)}</p>
        <p><strong>${tr('training.clock.timeAllocation')}</strong> ${esc(report.timeFeedback)}</p>
        <p class="clock-compare">${esc(report.comparisonNote)}</p>
        <p class="clock-hint"><strong>${tr('training.clock.coachingNote')}</strong> ${esc(drill.coachingHint)}</p>
      </div>
    `;
  }

  private async onClick(event: Event): Promise<void> {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!button) return;
    const action = button.dataset['action'];
    const drill = this.activeDrill();

    switch (action) {
      case 'category':
        this.categoryFilter = (button.dataset['value'] as CategoryFilter) ?? 'all';
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        if (this.activeDrill()) this.resetSelectionFor(this.activeDrill()!);
        this.render();
        return;
      case 'source':
        this.sourceFilter = (button.dataset['value'] as SourceFilter) ?? 'all';
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        if (this.activeDrill()) this.resetSelectionFor(this.activeDrill()!);
        this.render();
        return;
      case 'next-drill':
        this.nextDrill();
        return;
      case 'clear-move':
        this.selectedMoveUci = null;
        this.render();
        this.host.querySelector<HTMLInputElement>('.puzzle-entry input')?.focus();
        return;
      case 'preset': {
        const ms = Number(button.dataset['ms'] ?? 0);
        if (Number.isFinite(ms) && ms > 0) {
          this.selectedBudgetMs = ms;
          this.render();
          this.host.querySelector<HTMLElement>('.clock-preset[aria-pressed="true"]')?.focus();
        }
        return;
      }
      case 'submit':
        await this.submitDecision();
        return;
      case 'retry':
        if (drill) {
          this.resetSelectionFor(drill);
          this.render();
        }
        return;
      case 'open-analysis':
        if (drill) this.deps.go({
          name: 'analysis',
          fen: drill.fen,
          ...(drill.origin ? { sourceGameId: drill.origin.gameId, sourcePly: drill.origin.ply } : {}),
        });
        return;
      case 'open-review':
        if (drill?.origin) {
          this.deps.go({ name: 'review', gameId: drill.origin.gameId, ply: drill.origin.ply });
        }
        return;
    }
  }

  private onInput(event: Event): void {
    const target = event.target as HTMLElement;
    if (target.dataset['role'] !== 'budget-slider') return;
    const drill = this.activeDrill();
    if (!drill) return;
    const ms = Number((target as HTMLInputElement).value);
    if (!Number.isFinite(ms)) return;
    this.selectedBudgetMs = ms;

    // Live-update slider readout & projection without rebuilding the board
    const readout = this.host.querySelector<HTMLElement>('[data-role="budget-readout"]');
    if (readout) readout.textContent = formatThink(ms);
    const projection = this.host.querySelector<HTMLElement>('[data-role="budget-projection"]');
    if (projection) {
      const projected =
        ms >= drill.userClockBeforeMs
          ? 0
          : Math.max(0, drill.userClockBeforeMs - ms + drill.timeControl.incrementMs);
      const pct = Math.min(100, Math.round((ms / Math.max(1_000, drill.userClockBeforeMs)) * 100));
      projection.innerHTML = `<span>${tr('training.clock.clockAfterMove', { value: drill.timeControl.incrementMs > 0 ? ` ${tr('training.clock.sInc', { value: Math.round(drill.timeControl.incrementMs / 1000) })}` : '' })} <strong>${ms >= drill.userClockBeforeMs ? tr('training.clock.0000Flag') : esc(formatClock(projected))}</strong></span><span>${tr('training.clock.ofClock', { value: pct })}</span>`;
    }
    for (const btn of this.host.querySelectorAll<HTMLElement>('[data-action="preset"]')) {
      btn.setAttribute('aria-pressed', String(Number(btn.dataset['ms']) === ms));
    }
  }

  private onChange(event: Event): void {
    const target = event.target as HTMLElement;
    if (target.dataset['action'] === 'pick-drill') {
      const id = (target as HTMLSelectElement).value;
      if (id) this.selectDrill(id);
    }
  }
}

export function mountClockTrainer(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new ClockTrainerView(host, deps);
  void view.start();
  return () => view.dispose();
}
