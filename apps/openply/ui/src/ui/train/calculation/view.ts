import { formatScore } from '../../../logic/evalmath';
import {
  loadCalculationDrills,
  loadCalculationStats,
  parseVariationTokens,
  recordCalculationResult,
  scoreCalculationVariation,
  type CalculationCategory,
  type CalculationDrill,
  type CalculationScoreReport,
  type CalculationSourceKind,
  type CalculationStats,
} from '../../../logic/calculationDrills';
import type { TrainSectionDeps } from '../registry';
import { CalculationBoard, type CalculationBoardArrow } from './board';

type SourceFilter = 'all' | CalculationSourceKind;
type CategoryFilter = 'all' | CalculationCategory;
type ReplayMode = 'engine_replay' | 'user_line' | 'engine_pv';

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

function sourceLabel(source: CalculationSourceKind): string {
  if (source === 'game') return 'Your game';
  if (source === 'puzzle') return 'Puzzle';
  return 'Curated';
}

function formatPlyPrefix(startFen: string, plyIndex: number): string {
  const parts = startFen.split(' ');
  const startTurn = parts[1] === 'b' ? 'b' : 'w';
  const startFull = Math.max(1, Number(parts[5] ?? 1) || 1);
  const absPly = (startFull - 1) * 2 + (startTurn === 'b' ? 1 : 0) + plyIndex;
  const moveNum = Math.floor(absPly / 2) + 1;
  return absPly % 2 === 0 ? `${moveNum}.` : `${moveNum}...`;
}

export class CalculationView {
  private drills: CalculationDrill[] = [];
  private sourceFilter: SourceFilter = 'all';
  private categoryFilter: CategoryFilter = 'all';
  private activeDrillId: string | null = null;
  private rawInput = '';
  private scoring = false;
  private report: CalculationScoreReport | null = null;
  private replayMode: ReplayMode = 'engine_replay';
  /** 0 = starting position; k = after the k-th step in the active replay track. */
  private replayIndex = 0;
  private autoplayTimer: number | null = null;
  private stats: CalculationStats = loadCalculationStats();
  private board: CalculationBoard | null = null;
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
    host.addEventListener('change', (event) => { if (!this.disposed) this.onChange(event); }, { signal });
    host.addEventListener('keydown', (event) => { if (!this.disposed) this.onKeyDown(event as KeyboardEvent); }, { signal });
  }

  async start(): Promise<void> {
    this.host.innerHTML = '<section class="calc-root"><p class="calc-empty">Loading calculation drills…</p></section>';
    try {
      this.drills = await loadCalculationDrills(this.deps.source);
      if (this.disposed) return;
      this.activeDrillId = this.drills[0]?.id ?? null;
      this.render();
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      this.deps.toast(msg);
      this.host.innerHTML = `<section class="calc-root"><p class="calc-empty" role="alert">Could not load calculation drills: ${esc(msg)}</p></section>`;
    }
  }

  dispose(): void {
    this.disposed = true;
    this.listeners.abort();
    this.stopAutoplay();
    this.board?.dispose();
    this.board = null;
  }

  private filteredDrills(): CalculationDrill[] {
    return this.drills.filter((drill) => {
      if (this.sourceFilter !== 'all' && drill.source !== this.sourceFilter) return false;
      if (this.categoryFilter !== 'all' && drill.category !== this.categoryFilter) return false;
      return true;
    });
  }

  private activeDrill(): CalculationDrill | null {
    const list = this.filteredDrills();
    if (list.length === 0) return null;
    return list.find((d) => d.id === this.activeDrillId) ?? list[0] ?? null;
  }

  private selectDrill(id: string): void {
    this.stopAutoplay();
    this.activeDrillId = id;
    this.rawInput = '';
    this.report = null;
    this.replayMode = 'engine_replay';
    this.replayIndex = 0;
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

  private stopAutoplay(): void {
    if (this.autoplayTimer !== null) {
      window.clearInterval(this.autoplayTimer);
      this.autoplayTimer = null;
    }
  }

  private toggleAutoplay(): void {
    if (this.autoplayTimer !== null) {
      this.stopAutoplay();
      this.render();
      return;
    }
    const maxIndex = this.activeTrackLength();
    if (maxIndex === 0) return;
    if (this.replayIndex >= maxIndex) this.replayIndex = 0;
    this.autoplayTimer = window.setInterval(() => {
      const limit = this.activeTrackLength();
      if (this.replayIndex >= limit) {
        this.stopAutoplay();
        this.render();
        return;
      }
      this.replayIndex += 1;
      this.render();
    }, 950);
    this.render();
  }

  private activeTrackLength(): number {
    if (!this.report) return 0;
    if (this.replayMode === 'engine_replay') return this.report.engineReplay.length;
    if (this.replayMode === 'engine_pv') return this.report.enginePvSteps.length;
    return this.report.legalPlies;
  }

  private async submitVariation(): Promise<void> {
    const drill = this.activeDrill();
    if (!drill || this.scoring) return;
    const tokens = parseVariationTokens(this.rawInput);
    if (tokens.length === 0) {
      this.deps.toast('Enter at least one move in your calculated variation.');
      return;
    }

    this.scoring = true;
    this.stopAutoplay();
    this.render();

    try {
      const evalFn = this.deps.source.analysePosition
        ? (fen: string, depth: number) =>
            this.deps.source.analysePosition!(fen, depth).catch(() => null)
        : undefined;
      const report = await scoreCalculationVariation(drill, this.rawInput, evalFn);
      if (this.disposed) return;
      this.report = report;
      this.replayMode = report.engineReplay.length > 0 ? 'engine_replay' : 'user_line';
      this.replayIndex = 0;
      this.stats = recordCalculationResult(report);
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      this.deps.toast(msg);
    } finally {
      this.scoring = false;
      if (!this.disposed) this.render();
    }
  }

  private currentBoardView(drill: CalculationDrill): {
    fen: string;
    lastMove: string | null;
    arrows: CalculationBoardArrow[];
    caption: string;
  } {
    if (!this.report || this.replayIndex === 0) {
      return {
        fen: drill.fen,
        lastMove: null,
        arrows: [],
        caption: this.report
          ? 'Start position. Step forward or press Play to replay your calculation against the engine.'
          : 'Board is locked — calculate the full line in your head without moving pieces.',
      };
    }

    if (this.replayMode === 'engine_replay') {
      const step = this.report.engineReplay[this.replayIndex - 1];
      if (!step) return { fen: drill.fen, lastMove: null, arrows: [], caption: '' };
      const arrows: CalculationBoardArrow[] = [
        {
          orig: step.uci.slice(0, 2),
          dest: step.uci.slice(2, 4),
          brush: step.actor === 'engine' ? (step.engineDeviated ? 'yellow' : 'green') : 'blue',
        },
      ];
      return {
        fen: step.fenAfter,
        lastMove: step.uci,
        arrows,
        caption: step.note,
      };
    }

    if (this.replayMode === 'engine_pv') {
      const step = this.report.enginePvSteps[this.replayIndex - 1];
      if (!step) return { fen: drill.fen, lastMove: null, arrows: [], caption: '' };
      return {
        fen: step.fenAfter,
        lastMove: step.uci,
        arrows: [{ orig: step.uci.slice(0, 2), dest: step.uci.slice(2, 4), brush: 'green' }],
        caption: `Engine PV ply ${step.plyIndex + 1}: ${formatPlyPrefix(drill.fen, step.plyIndex)} ${step.san}`,
      };
    }

    // user_line
    const legalPlies = this.report.plies.filter((p) => p.legal);
    const ply = legalPlies[this.replayIndex - 1];
    if (!ply || !ply.fenAfter || !ply.uci) {
      return { fen: drill.fen, lastMove: null, arrows: [], caption: '' };
    }
    const arrows: CalculationBoardArrow[] = [];
    if (ply.bestUci && ply.bestUci !== ply.uci) {
      arrows.push({ orig: ply.bestUci.slice(0, 2), dest: ply.bestUci.slice(2, 4), brush: 'green' });
    }
    const evalText = ply.evalAfter ? ` · Eval ${formatScore(ply.evalAfter)}` : '';
    const lossText =
      ply.isUserMove && ply.cpLoss != null
        ? ply.cpLoss === 0
          ? ' · Best'
          : ` · −${(ply.cpLoss / 100).toFixed(2)} pawns`
        : '';
    return {
      fen: ply.fenAfter,
      lastMove: ply.uci,
      arrows,
      caption: `Your line ply ${ply.plyIndex + 1}: ${formatPlyPrefix(drill.fen, ply.plyIndex)} ${ply.san ?? ply.rawToken}${evalText}${lossText}`,
    };
  }

  private render(): void {
    const filtered = this.filteredDrills();
    const drill = this.activeDrill();
    const avgScore = this.stats.completed > 0 ? Math.round(this.stats.totalScore / this.stats.completed) : null;
    const avgDepth =
      this.stats.completed > 0 ? (this.stats.totalDepth / this.stats.completed).toFixed(1) : null;

    const sourceFilters: [SourceFilter, string][] = [
      ['all', 'All sources'],
      ['game', 'My games'],
      ['puzzle', 'Puzzles'],
      ['curated', 'Curated'],
    ];
    const catFilters: [CategoryFilter, string][] = [
      ['all', 'All types'],
      ['tactical', 'Tactical'],
      ['strategic', 'Strategic'],
    ];

    const workspaceHtml = drill ? this.workspaceHtml(drill) : `<div class="calc-empty">No calculation drills match the current filters. Try switching to All sources.</div>`;

    this.board?.dispose();
    this.board = null;

    this.host.innerHTML = `
      <section class="calc-root">
        <header class="calc-head">
          <div>
            <p class="calc-kicker">DEEP VISUALIZATION</p>
            <h2>Calculation Drills</h2>
            <p>Pieces are locked. Calculate an entire variation in your head, score it for legality, evaluation loss, and depth reached, then replay it against the engine.</p>
          </div>
          <div class="calc-stats-strip" aria-label="Calculation session stats">
            <div class="calc-stat-pill"><strong>${this.stats.completed}</strong><span>drills scored</span></div>
            <div class="calc-stat-pill"><strong>${avgScore != null ? `${avgScore}%` : '—'}</strong><span>avg score</span></div>
            <div class="calc-stat-pill"><strong>${avgDepth != null ? `${avgDepth}` : '—'}</strong><span>avg plies</span></div>
          </div>
        </header>

        <div class="calc-toolbar">
          <div class="calc-filters">
            <div class="calc-filter-group" role="group" aria-label="Filter by source">
              ${sourceFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="calc-chip" data-action="source" data-value="${id}" aria-pressed="${this.sourceFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
            <div class="calc-filter-group" role="group" aria-label="Filter by category">
              ${catFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="calc-chip" data-action="category" data-value="${id}" aria-pressed="${this.categoryFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
          </div>
          <div class="calc-drill-picker">
            <select aria-label="Choose a calculation drill" data-action="pick-drill" ${filtered.length === 0 ? 'disabled' : ''}>
              ${filtered
                .map(
                  (item, idx) =>
                    `<option value="${esc(item.id)}" ${drill?.id === item.id ? 'selected' : ''}>${idx + 1}. ${esc(item.title)} (${item.category})</option>`,
                )
                .join('')}
            </select>
            <button type="button" class="btn btn-secondary" data-action="next-drill" ${filtered.length <= 1 ? 'disabled' : ''}>Next drill</button>
          </div>
        </div>

        ${workspaceHtml}
      </section>
    `;

    if (drill) {
      const boardHost = this.host.querySelector<HTMLElement>('.calc-board');
      if (boardHost) {
        this.board = new CalculationBoard(boardHost);
        const view = this.currentBoardView(drill);
        this.board.update({
          fen: view.fen,
          orientation: drill.sideToMove,
          locked: !this.report,
          lastMove: view.lastMove,
          arrows: view.arrows,
        });
      }
    }
  }

  private workspaceHtml(drill: CalculationDrill): string {
    const view = this.currentBoardView(drill);
    const locked = !this.report;
    const tokens = parseVariationTokens(this.rawInput);
    const maxReplay = this.activeTrackLength();

    const replayBarHtml = this.report
      ? `<div class="calc-replay-bar" role="group" aria-label="Replay controls">
          <button type="button" class="btn btn-secondary" data-action="replay-start" ${this.replayIndex <= 0 ? 'disabled' : ''} aria-label="Start position">|&lt;</button>
          <button type="button" class="btn btn-secondary" data-action="replay-prev" ${this.replayIndex <= 0 ? 'disabled' : ''} aria-label="Previous ply">&lt;</button>
          <button type="button" class="btn btn-primary" data-action="replay-toggle" ${maxReplay === 0 ? 'disabled' : ''}>${this.autoplayTimer !== null ? 'Pause' : 'Play'}</button>
          <button type="button" class="btn btn-secondary" data-action="replay-next" ${this.replayIndex >= maxReplay ? 'disabled' : ''} aria-label="Next ply">&gt;</button>
          <button type="button" class="btn btn-secondary" data-action="replay-end" ${this.replayIndex >= maxReplay ? 'disabled' : ''} aria-label="End of line">&gt;|</button>
        </div>`
      : '';

    const rightPanelHtml = this.report
      ? this.reportHtml(drill, this.report)
      : `<div class="calc-input-block">
          <label for="calcVariationInput">
            <span>Enter your full variation (SAN or UCI)</span>
            <span>${tokens.length} ${tokens.length === 1 ? 'ply' : 'plies'} · target ${drill.targetDepth}+</span>
          </label>
          <textarea
            id="calcVariationInput"
            class="calc-textarea"
            data-role="variation-input"
            placeholder="e.g. 1. Rxd8 Rxd8 2. Qe8+ Rxe8 3. Rxe8#"
            ${this.scoring ? 'disabled' : ''}
          >${esc(this.rawInput)}</textarea>
          <div class="calc-token-preview" aria-label="Parsed move tokens">
            ${
              tokens.length > 0
                ? tokens
                    .map(
                      (tok, idx) =>
                        `<span class="calc-token-pill">${esc(formatPlyPrefix(drill.fen, idx))} ${esc(tok)}</span>`,
                    )
                    .join('')
                : '<span class="calc-engine-note">Include both your moves and the opponent’s best replies. Press Ctrl+Enter to submit.</span>'
            }
          </div>
          <div class="calc-input-actions">
            <button type="button" class="btn btn-primary" data-action="submit" ${this.scoring || tokens.length === 0 ? 'disabled' : ''}>${this.scoring ? 'Scoring with engine…' : 'Score variation'}</button>
            <button type="button" class="btn btn-secondary" data-action="clear" ${this.scoring || !this.rawInput ? 'disabled' : ''}>Clear</button>
          </div>
        </div>`;

    return `
      <div class="calc-layout">
        <div class="calc-board-col">
          <div class="calc-board-banner">
            <span class="calc-lock-badge" data-locked="${locked}">
              ${locked ? 'Locked — moving pieces is disabled' : 'Replay unlocked — stepping through variation'}
            </span>
            <span class="calc-turn-pill">${drill.sideToMove === 'w' ? 'White to move' : 'Black to move'}</span>
          </div>
          <div class="calc-board" data-locked="${locked}"></div>
          ${replayBarHtml}
          <div class="calc-replay-caption">${esc(view.caption)}</div>
        </div>

        <aside class="calc-panel">
          <div class="calc-drill-meta">
            <div class="calc-badges">
              <span class="calc-badge calc-badge--primary">${esc(drill.category)}</span>
              <span class="calc-badge">${esc(sourceLabel(drill.source))}</span>
              <span class="calc-badge">${esc(drill.difficulty)}</span>
              <span class="calc-badge">Target ${drill.targetDepth} plies</span>
            </div>
            <h3>${esc(drill.title)}</h3>
            <p>${esc(drill.prompt)}</p>
          </div>

          ${rightPanelHtml}

          <div class="calc-footer-actions">
            ${
              this.report
                ? `<button type="button" class="btn btn-secondary" data-action="retry">Try again</button>
                   <button type="button" class="btn btn-primary" data-action="next-drill">Next drill</button>`
                : ''
            }
            <button type="button" class="btn btn-secondary" data-action="open-analysis">Open in Analysis</button>
            ${
              drill.origin
                ? `<button type="button" class="btn btn-secondary" data-action="open-review">Review game</button>`
                : ''
            }
          </div>
        </aside>
      </div>
    `;
  }

  private reportHtml(drill: CalculationDrill, report: CalculationScoreReport): string {
    const modeTabs: [ReplayMode, string][] = [
      ['engine_replay', `Replay vs Engine (${report.engineReplay.length})`],
      ['user_line', `Your Line (${report.plies.length})`],
      ['engine_pv', `Engine Best (${report.enginePvSteps.length})`],
    ];

    let rowsHtml = '';
    if (this.replayMode === 'engine_replay') {
      rowsHtml =
        report.engineReplay.length > 0
          ? report.engineReplay
              .map((step, idx) => {
                const state = step.engineDeviated ? 'deviated' : 'ok';
                const tag =
                  step.actor === 'user'
                    ? 'You'
                    : step.engineDeviated
                      ? `Engine (you had ${step.userPlannedSan})`
                      : 'Engine';
                return `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${idx + 1}" data-state="${state}" aria-current="${this.replayIndex === idx + 1 ? 'step' : 'false'}">
                  <span class="calc-ply-san">${esc(formatPlyPrefix(drill.fen, step.plyIndex))} ${esc(step.san)}</span>
                  <span class="calc-ply-detail">${esc(tag)}</span>
                </button>`;
              })
              .join('')
          : '<p class="calc-engine-note">No legal moves to replay against the engine.</p>';
    } else if (this.replayMode === 'engine_pv') {
      rowsHtml =
        report.enginePvSteps.length > 0
          ? report.enginePvSteps
              .map(
                (step, idx) => `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${idx + 1}" aria-current="${this.replayIndex === idx + 1 ? 'step' : 'false'}">
                  <span class="calc-ply-san">${esc(formatPlyPrefix(drill.fen, step.plyIndex))} ${esc(step.san)}</span>
                  <span class="calc-ply-detail">Engine PV</span>
                </button>`,
              )
              .join('')
          : '<p class="calc-engine-note">No reference engine line available.</p>';
    } else {
      let legalCounter = 0;
      rowsHtml = report.plies
        .map((ply) => {
          if (ply.legal) legalCounter += 1;
          const jumpIdx = ply.legal ? legalCounter : this.replayIndex;
          const state = !ply.legal ? 'illegal' : ply.cpLoss && ply.cpLoss > 75 ? 'deviated' : 'ok';
          const detail = !ply.legal
            ? ply.skippedAfterIllegal
              ? 'Not reached'
              : 'Illegal move'
            : ply.isUserMove
              ? ply.cpLoss === 0
                ? 'Best'
                : `−${((ply.cpLoss ?? 0) / 100).toFixed(2)} pawns${ply.bestSan ? ` (best ${ply.bestSan})` : ''}`
              : 'Opponent reply';
          return `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${jumpIdx}" data-state="${state}" ${!ply.legal ? 'disabled' : ''} aria-current="${ply.legal && this.replayIndex === jumpIdx ? 'step' : 'false'}">
            <span class="calc-ply-san">${esc(formatPlyPrefix(drill.fen, ply.plyIndex))} ${esc(ply.san ?? ply.rawToken)}</span>
            <span class="calc-ply-detail">${esc(detail)}</span>
          </button>`;
        })
        .join('');
    }

    return `
      <div class="calc-scoreboard" aria-label="Calculation score breakdown">
        <div class="calc-metric">
          <strong data-tone="${scoreTone(report.overallScore)}">${report.overallScore}</strong>
          <span>Overall</span>
        </div>
        <div class="calc-metric">
          <strong data-tone="${scoreTone(report.legalityScore)}">${report.legalPlies}/${report.totalEnteredPlies}</strong>
          <span>Legality (${report.legalityScore}%)</span>
        </div>
        <div class="calc-metric">
          <strong data-tone="${scoreTone(report.evalScore)}">${(report.avgUserCpLoss / 100).toFixed(2)}</strong>
          <span>Avg loss (${report.evalScore}%)</span>
        </div>
        <div class="calc-metric">
          <strong data-tone="${scoreTone(report.depthScore)}">${report.accuratePlies}/${report.targetDepth}</strong>
          <span>Depth (${report.depthScore}%)</span>
        </div>
      </div>

      <p class="calc-summary">${esc(report.summary)}</p>
      <p class="calc-engine-note">${
        report.usedExactEngine
          ? 'Evaluated with the local engine.'
          : 'Scored against the reference engine line and offline evaluation (connect local Stockfish for full off-line analysis).'
      }</p>

      <div class="calc-mode-tabs" role="tablist" aria-label="Replay track">
        ${modeTabs
          .map(
            ([id, label]) =>
              `<button type="button" class="calc-mode-tab" role="tab" data-action="replay-mode" data-mode="${id}" aria-selected="${this.replayMode === id}">${esc(label)}</button>`,
          )
          .join('')}
      </div>

      <div class="calc-ply-list" role="list">
        ${rowsHtml}
      </div>
    `;
  }

  private async onClick(event: Event): Promise<void> {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!button) return;
    const action = button.dataset['action'];
    const drill = this.activeDrill();

    switch (action) {
      case 'source':
        this.sourceFilter = (button.dataset['value'] as SourceFilter) ?? 'all';
        this.report = null;
        this.rawInput = '';
        this.stopAutoplay();
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        this.render();
        return;
      case 'category':
        this.categoryFilter = (button.dataset['value'] as CategoryFilter) ?? 'all';
        this.report = null;
        this.rawInput = '';
        this.stopAutoplay();
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        this.render();
        return;
      case 'next-drill':
        this.nextDrill();
        return;
      case 'submit':
        await this.submitVariation();
        return;
      case 'clear':
        this.rawInput = '';
        this.render();
        return;
      case 'retry':
        this.stopAutoplay();
        this.report = null;
        this.replayIndex = 0;
        this.render();
        return;
      case 'replay-mode':
        this.stopAutoplay();
        this.replayMode = (button.dataset['mode'] as ReplayMode) ?? 'engine_replay';
        this.replayIndex = 0;
        this.render();
        return;
      case 'replay-start':
        this.stopAutoplay();
        this.replayIndex = 0;
        this.render();
        return;
      case 'replay-prev':
        this.stopAutoplay();
        this.replayIndex = Math.max(0, this.replayIndex - 1);
        this.render();
        return;
      case 'replay-next':
        this.stopAutoplay();
        this.replayIndex = Math.min(this.activeTrackLength(), this.replayIndex + 1);
        this.render();
        return;
      case 'replay-end':
        this.stopAutoplay();
        this.replayIndex = this.activeTrackLength();
        this.render();
        return;
      case 'replay-toggle':
        this.toggleAutoplay();
        return;
      case 'replay-jump': {
        this.stopAutoplay();
        const idx = Number(button.dataset['index'] ?? 0);
        if (Number.isFinite(idx) && idx >= 0 && idx <= this.activeTrackLength()) {
          this.replayIndex = idx;
          this.render();
        }
        return;
      }
      case 'open-analysis':
        if (drill) this.deps.go({ name: 'analysis', fen: drill.fen });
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
    if (target.dataset['role'] !== 'variation-input') return;
    this.rawInput = (target as HTMLTextAreaElement).value;

    // Update live token preview and submit button without losing textarea focus
    const drill = this.activeDrill();
    if (!drill) return;
    const tokens = parseVariationTokens(this.rawInput);
    const preview = this.host.querySelector<HTMLElement>('.calc-token-preview');
    if (preview) {
      preview.innerHTML =
        tokens.length > 0
          ? tokens
              .map(
                (tok, idx) =>
                  `<span class="calc-token-pill">${esc(formatPlyPrefix(drill.fen, idx))} ${esc(tok)}</span>`,
              )
              .join('')
          : '<span class="calc-engine-note">Include both your moves and the opponent’s best replies. Press Ctrl+Enter to submit.</span>';
    }
    const labelCount = this.host.querySelector<HTMLElement>('.calc-input-block label span:last-child');
    if (labelCount) {
      labelCount.textContent = `${tokens.length} ${tokens.length === 1 ? 'ply' : 'plies'} · target ${drill.targetDepth}+`;
    }
    const submitBtn = this.host.querySelector<HTMLButtonElement>('[data-action="submit"]');
    if (submitBtn) submitBtn.disabled = this.scoring || tokens.length === 0;
    const clearBtn = this.host.querySelector<HTMLButtonElement>('[data-action="clear"]');
    if (clearBtn) clearBtn.disabled = this.scoring || !this.rawInput;
  }

  private onChange(event: Event): void {
    const target = event.target as HTMLElement;
    if (target.dataset['action'] === 'pick-drill') {
      const value = (target as HTMLSelectElement).value;
      if (value) this.selectDrill(value);
    }
  }

  private onKeyDown(event: KeyboardEvent): void {
    const target = event.target as HTMLElement;
    if (target.dataset['role'] === 'variation-input' && (event.ctrlKey || event.metaKey) && event.key === 'Enter') {
      event.preventDefault();
      void this.submitVariation();
    }
  }
}

export function mountCalculation(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new CalculationView(host, deps);
  void view.start();
  return () => view.dispose();
}
