import { localizeError } from '../../../i18n/errors';
import { t as tr, tn } from '../../../i18n';
import type { MoveClass } from '../../../data/types';
import { addResult, emptyTotals, loadTrainingTotals, recordTraining, type TrainingTotals } from '../../../data/trainingResults';
import { formatScore } from '../../../logic/evalmath';
import {
  calculationResult,
  loadCalculationDrills,
  parseVariationTokens,
  scoreCalculationVariation,
  validateVariation,
  type CalculationCategory,
  type CalculationDrill,
  type CalculationScoreReport,
  type CalculationSourceKind,
} from '../../../logic/calculationDrills';
import { gradeTrainMove, toggleTrainGrades, trainGradesOn, type MoveBadge } from '../../../logic/trainGrades';
import type { TrainSectionDeps } from '../registry';
import { classLabel } from '../../format';
import { classBadge } from '../../icons';
import { hasOpenDialog, isTypingTarget } from '../../shortcuts';
import { SOLUTION_START_MS, SOLUTION_STEP_MS } from '../puzzles/solutionPlayback';
import { esc, scoreTone } from '../shared';
import { CalculationBoard, type CalculationBoardArrow } from './board';
import type { SequenceMove } from './sequence';

type SourceFilter = 'all' | CalculationSourceKind;
type CategoryFilter = 'all' | CalculationCategory;
type ReplayMode = 'engine_replay' | 'user_line' | 'engine_pv';

interface TrackStep {
  fenBefore: string;
  fenAfter: string;
  uci: string;
}

function sourceLabel(source: CalculationSourceKind): string {
  if (source === 'game') return tr('training.clock.yourGame');
  if (source === 'puzzle') return tr('training.calculation.puzzle');
  return tr('training.clock.curated');
}

function formatPlyPrefix(startFen: string, plyIndex: number): string {
  const parts = startFen.split(' ');
  const startTurn = parts[1] === 'b' ? 'b' : 'w';
  const startFull = Math.max(1, Number(parts[5] ?? 1) || 1);
  const absPly = (startFull - 1) * 2 + (startTurn === 'b' ? 1 : 0) + plyIndex;
  const moveNum = Math.floor(absPly / 2) + 1;
  return absPly % 2 === 0 ? `${moveNum}.` : `${moveNum}...`;
}

export const MOVE_SEQUENCE_KEY = 'openply.calculation.moveSequence';
export const LEGACY_PREMOVE_KEY = 'openply.calculation.premove';

/** Off by default; carries over an explicit choice saved under the old premove key. */
export function readMoveSequencePreference(): boolean {
  try {
    const saved = localStorage.getItem(MOVE_SEQUENCE_KEY);
    if (saved === 'on' || saved === 'off') return saved === 'on';
    const legacy = localStorage.getItem(LEGACY_PREMOVE_KEY);
    if (legacy === 'on' || legacy === 'off') {
      try {
        localStorage.setItem(MOVE_SEQUENCE_KEY, legacy);
        localStorage.removeItem(LEGACY_PREMOVE_KEY);
      } catch { /* Storage write may be disabled; keep reading the carried-over choice. */ }
      return legacy === 'on';
    }
    return false;
  } catch {
    return false;
  }
}

export function writeMoveSequencePreference(enabled: boolean): void {
  try {
    localStorage.setItem(MOVE_SEQUENCE_KEY, enabled ? 'on' : 'off');
    localStorage.removeItem(LEGACY_PREMOVE_KEY);
  } catch {
    /* It holds for this session. */
  }
}

function gradeKey(fenBefore: string, uci: string): string {
  return `${fenBefore}|${uci}`;
}

/** Moves as numbered text: `12... Bg4 13. h3`. */
function numbered(startFen: string, moves: string[]): string {
  return moves
    .map((move, index) => {
      const prefix = formatPlyPrefix(startFen, index);
      return index === 0 || !prefix.endsWith('...') ? `${prefix} ${move}` : move;
    })
    .join(' ');
}

export class CalculationView {
  private drills: CalculationDrill[] = [];
  private sourceFilter: SourceFilter = 'all';
  private categoryFilter: CategoryFilter = 'all';
  private activeDrillId: string | null = null;
  private rawInput = '';
  private scoreVersion = 0;
  private scoring = false;
  private report: CalculationScoreReport | null = null;
  private replayMode: ReplayMode = 'user_line';
  /** 0 = starting position; k = after the k-th step in the active replay track. */
  private replayIndex = 0;
  private paintKey = '';
  private autoplayTimer: number | null = null;
  /** Per-report move grades keyed by `${fenBefore}|${uci}`. Never populated before scoring. */
  private moveGrades = new Map<string, MoveClass | null>();
  private gradePending = new Set<string>();
  private stats: TrainingTotals = emptyTotals();
  /** What went wrong with the saved results, shown next to the totals. */
  private statsProblem = '';
  private board: CalculationBoard | null = null;
  /** Optional aid: enter a move sequence for both sides on the locked board while keeping track of the line. */
  private moveSequence = readMoveSequencePreference();
  /** True while holding the peek button or key to inspect the original locked position. */
  private peeking = false;
  private announceTimer: number | null = null;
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
    host.addEventListener('keyup', (event) => { if (!this.disposed) this.onKeyUp(event as KeyboardEvent); }, { signal });
    host.addEventListener('pointerdown', (event) => { if (!this.disposed) this.onPointerDown(event as PointerEvent); }, { signal });
    host.addEventListener('lostpointercapture', (event) => { if (!this.disposed) this.onPointerEnd(event); }, { signal });
    host.addEventListener('focusout', (event) => { if (!this.disposed) this.onFocusOut(event); }, { signal });
    window.addEventListener('pointerup', () => { if (!this.disposed && this.peeking) this.setPeeking(false); }, { signal });
    window.addEventListener('pointercancel', () => { if (!this.disposed && this.peeking) this.setPeeking(false); }, { signal });
    window.addEventListener('keydown', (event) => { if (!this.disposed) this.onWindowKeyDown(event as KeyboardEvent); }, { signal });
    window.addEventListener('keyup', (event) => { if (!this.disposed) this.onWindowKeyUp(event as KeyboardEvent); }, { signal });
    window.addEventListener('blur', () => { if (!this.disposed) this.setPeeking(false); }, { signal });
  }

  async start(): Promise<void> {
    void this.loadStats();
    this.host.innerHTML = `<section class="trainer"><p class="trainer-empty">${tr('training.calculation.loadingCalculationDrills')}</p></section>`;
    try {
      this.drills = await loadCalculationDrills(this.deps.source);
      if (this.disposed) return;
      this.activeDrillId = this.drills[0]?.id ?? null;
      this.render();
    } catch (error) {
      const msg = localizeError(error);
      this.deps.toast(msg);
      this.host.innerHTML = `<section class="trainer"><p class="trainer-empty" role="alert">${tr('training.calculation.couldNotLoadCalculationDrills', { value: esc(msg) })}</p></section>`;
    }
  }

  private async loadStats(): Promise<void> {
    try {
      const stats = await loadTrainingTotals(this.deps.source, 'calculation');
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
    if (this.announceTimer !== null) {
      window.clearTimeout(this.announceTimer);
      this.announceTimer = null;
    }
    this.stopAutoplay();
    this.dropBoards();
  }

  private dropBoards(): void {
    this.board?.dispose();
    this.board = null;
  }

  private clearReportState(): void {
    this.scoreVersion++;
    this.scoring = false;
    this.report = null;
    this.moveGrades?.clear();
    this.gradePending?.clear();
    this.replayMode = 'user_line';
    this.replayIndex = 0;
  }

  private gradesEnabled(): boolean {
    const showInSettings = this.deps.getSettings?.().show_class_on_board ?? true;
    return showInSettings && trainGradesOn();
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
    this.peeking = false;
    this.clearReportState();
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
      window.clearTimeout(this.autoplayTimer);
      this.autoplayTimer = null;
    }
  }

  private startAutoplay(fromStart = false): void {
    this.stopAutoplay();
    if (this.disposed || !this.report) return;
    const maxIndex = this.activeTrackLength();
    if (maxIndex === 0) return;
    if (fromStart || this.replayIndex >= maxIndex) {
      if (this.replayIndex !== 0) {
        this.replayIndex = 0;
        this.paintReplayStep();
      }
    }
    if (this.gradesEnabled()) {
      void this.prefetchTrackGrades(this.replayMode, this.scoreVersion);
    }
    const tick = () => {
      this.autoplayTimer = null;
      if (this.disposed || !this.report) return;
      const limit = this.activeTrackLength();
      if (this.replayIndex >= limit) {
        this.paintReplayControls();
        return;
      }
      this.replayIndex += 1;
      this.paintReplayStep();
      if (this.replayIndex >= limit) {
        this.paintReplayControls();
        return;
      }
      this.autoplayTimer = window.setTimeout(tick, SOLUTION_STEP_MS);
    };
    const firstDelay = this.replayIndex === 0 ? SOLUTION_START_MS : SOLUTION_STEP_MS;
    this.autoplayTimer = window.setTimeout(tick, firstDelay);
    this.paintReplayControls();
  }

  private toggleAutoplay(): void {
    if (this.autoplayTimer !== null) {
      this.stopAutoplay();
      this.paintReplayControls();
      return;
    }
    this.startAutoplay(false);
  }

  private trackSteps(mode: ReplayMode): TrackStep[] {
    if (!this.report) return [];
    if (mode === 'engine_replay') {
      return this.report.engineReplay.map((s) => ({ fenBefore: s.fenBefore, fenAfter: s.fenAfter, uci: s.uci }));
    }
    if (mode === 'engine_pv') {
      return this.report.enginePvSteps.map((s) => ({ fenBefore: s.fenBefore, fenAfter: s.fenAfter, uci: s.uci }));
    }
    return this.report.plies
      .filter((p) => p.legal && p.fenAfter && p.uci)
      .map((p) => ({ fenBefore: p.fenBefore, fenAfter: p.fenAfter!, uci: p.uci! }));
  }

  private currentTrackStep(mode: ReplayMode, index: number): TrackStep | null {
    if (!this.report || index <= 0) return null;
    return this.trackSteps(mode)[index - 1] ?? null;
  }

  private activeTrackLength(): number {
    if (!this.report) return 0;
    if (this.replayMode === 'engine_replay') return this.report.engineReplay.length;
    if (this.replayMode === 'engine_pv') return this.report.enginePvSteps.length;
    return this.report.legalPlies;
  }

  private seedReportGrades(report: CalculationScoreReport): void {
    for (const ply of report.plies) {
      if (ply.legal && ply.uci && ply.moveClass) {
        this.moveGrades.set(gradeKey(ply.fenBefore, ply.uci), ply.moveClass);
      }
    }
    for (const step of report.engineReplay) {
      if (step.moveClass) this.moveGrades.set(gradeKey(step.fenBefore, step.uci), step.moveClass);
    }
    for (const step of report.enginePvSteps) {
      if (step.moveClass) this.moveGrades.set(gradeKey(step.fenBefore, step.uci), step.moveClass);
    }
  }

  private async ensureStepGrade(fenBefore: string, uci: string, version: number): Promise<void> {
    if (this.disposed || version !== this.scoreVersion || !this.report) return;
    const key = gradeKey(fenBefore, uci);
    if (this.moveGrades.has(key) || this.gradePending.has(key)) return;
    if (!this.deps.source.practiceCoachMove) return;

    this.gradePending.add(key);
    try {
      const beforeEval = this.report.evals?.[fenBefore] ?? null;
      const cls = await gradeTrainMove(this.deps.source, fenBefore, uci, beforeEval);
      if (this.disposed || version !== this.scoreVersion || !this.report) return;
      this.moveGrades.set(key, cls);
      this.paintRowGrades();
      const shown = this.currentTrackStep(this.replayMode, this.replayIndex);
      if (shown && shown.fenBefore === fenBefore && shown.uci === uci) {
        this.paintReplayStep();
      }
    } finally {
      this.gradePending.delete(key);
    }
  }

  private async prefetchTrackGrades(mode: ReplayMode, version: number): Promise<void> {
    if (!this.deps.source.practiceCoachMove) return;
    const steps = this.trackSteps(mode);
    for (const step of steps) {
      if (this.disposed || version !== this.scoreVersion || !this.report || !this.gradesEnabled()) return;
      const key = gradeKey(step.fenBefore, step.uci);
      if (this.moveGrades.has(key)) continue;
      await this.ensureStepGrade(step.fenBefore, step.uci, version);
    }
  }

  private async submitVariation(): Promise<void> {
    const drill = this.activeDrill();
    if (!drill || this.scoring) return;
    const tokens = parseVariationTokens(this.rawInput);
    if (tokens.length === 0) {
      this.deps.toast(tr('training.calculation.enterAtLeastOneMoveIn'));
      return;
    }

    const version = ++this.scoreVersion;
    const current = () => !this.disposed && version === this.scoreVersion && drill === this.activeDrill();
    this.peeking = false;
    this.scoring = true;
    this.stopAutoplay();
    this.render();

    try {
      const evalFn = this.deps.source.analysePosition
        ? (fen: string, depth: number) =>
            this.deps.source.analysePosition!(fen, depth).catch(() => null)
        : undefined;
      const report = await scoreCalculationVariation(drill, this.rawInput, evalFn);
      if (!current()) return;
      this.report = report;
      if (!this.moveGrades) this.moveGrades = new Map();
      if (!this.gradePending) this.gradePending = new Set();
      this.moveGrades.clear();
      this.gradePending.clear();
      this.seedReportGrades(report);
      this.replayMode = report.legalPlies > 0
        ? 'user_line'
        : report.engineReplay.length > 0
          ? 'engine_replay'
          : 'user_line';
      this.replayIndex = 0;
      const result = calculationResult(drill, report);
      this.stats = addResult(this.stats, result);
      recordTraining(this.deps.source, result).then(() => this.paintStats(), (error: unknown) => {
        console.warn('Training results: not saved', error);
        this.paintStats(tr('training.results.notSaved'));
      });
      this.scoring = false;
      this.render();
      this.announce(report.summary);
      if (this.activeTrackLength() > 0) {
        this.startAutoplay(true);
      }
    } catch (error) {
      const msg = localizeError(error);
      if (current()) {
        this.scoring = false;
        this.deps.toast(msg);
        this.render();
      }
    }
  }

  private badgeForStep(fenBefore: string, uci: string): MoveBadge | null {
    if (!this.report || !this.gradesEnabled()) return null;
    const cls = this.moveGrades.get(gradeKey(fenBefore, uci));
    return cls ? { uci, cls } : null;
  }

  private currentBoardView(drill: CalculationDrill): {
    fen: string;
    lastMove: string | null;
    arrows: CalculationBoardArrow[];
    badge: MoveBadge | null;
    caption: string;
  } {
    if (!this.report || this.replayIndex === 0) {
      return {
        fen: drill.fen,
        lastMove: null,
        arrows: [],
        badge: null,
        caption: this.report
          ? tr('training.calculation.startPositionStepForwardOrPress')
          : tr(this.moveSequence ? 'training.calculation.moveSequenceCaption' : 'training.calculation.boardIsLockedCalculateTheFull'),
      };
    }

    if (this.replayMode === 'engine_replay') {
      const step = this.report.engineReplay[this.replayIndex - 1];
      if (!step) return { fen: drill.fen, lastMove: null, arrows: [], badge: null, caption: '' };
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
        badge: this.badgeForStep(step.fenBefore, step.uci),
        caption: step.note,
      };
    }

    if (this.replayMode === 'engine_pv') {
      const step = this.report.enginePvSteps[this.replayIndex - 1];
      if (!step) return { fen: drill.fen, lastMove: null, arrows: [], badge: null, caption: '' };
      return {
        fen: step.fenAfter,
        lastMove: step.uci,
        arrows: [{ orig: step.uci.slice(0, 2), dest: step.uci.slice(2, 4), brush: 'green' }],
        badge: this.badgeForStep(step.fenBefore, step.uci),
        caption: tr('training.calculation.enginePVPly', { value: step.plyIndex + 1, value2: formatPlyPrefix(drill.fen, step.plyIndex), value3: step.san }),
      };
    }

    // user_line
    const legalPlies = this.report.plies.filter((p) => p.legal);
    const ply = legalPlies[this.replayIndex - 1];
    if (!ply || !ply.fenAfter || !ply.uci) {
      return { fen: drill.fen, lastMove: null, arrows: [], badge: null, caption: '' };
    }
    const arrows: CalculationBoardArrow[] = [];
    if (ply.bestUci && ply.bestUci !== ply.uci) {
      arrows.push({ orig: ply.bestUci.slice(0, 2), dest: ply.bestUci.slice(2, 4), brush: 'green' });
    }
    const evalText = ply.evalAfter ? ` ${tr('training.calculation.eval', { value: formatScore(ply.evalAfter) })}` : '';
    const lossText =
      ply.isUserMove && ply.cpLoss != null
        ? ply.cpLoss === 0
          ? ` ${tr('training.calculation.best')}`
          : ` ${tr('training.calculation.pawns', { value: (ply.cpLoss / 100).toFixed(2) })}`
        : '';
    return {
      fen: ply.fenAfter,
      lastMove: ply.uci,
      arrows,
      badge: this.badgeForStep(ply.fenBefore, ply.uci),
      caption: tr('training.calculation.yourLinePly', { value: ply.plyIndex + 1, value2: formatPlyPrefix(drill.fen, ply.plyIndex), value3: ply.san ?? ply.rawToken, value4: evalText, value5: lossText }),
    };
  }

  private statsHtml(): string {
    const { completed, score_sum, details } = this.stats;
    const avgScore = completed > 0 ? `${Math.round(score_sum / completed)}%` : '—';
    const avgDepth = completed > 0 ? ((details['accurate_plies'] ?? 0) / completed).toFixed(1) : '—';
    return `<div class="trainer-stat"><strong>${completed}</strong><span>${tr('training.calculation.drillsScored')}</span></div>
            <div class="trainer-stat"><strong>${avgScore}</strong><span>${tr('training.calculation.avgScore')}</span></div>
            <div class="trainer-stat"><strong>${avgDepth}</strong><span>${tr('training.calculation.avgPlies')}</span></div>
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
      key: `calculation:${drill.id}`,
      fen: drill.fen,
      solution: drill.referencePvUci,
      solved: this.report.overallScore >= 75,
      gameId: drill.origin?.gameId ?? null,
      ply: drill.origin?.ply ?? null,
    });
  }

  /** Update board, caption, row selection, and replay controls in place without recreating Chessground. */
  private paintReplayStep(): void {
    const drill = this.activeDrill();
    if (!drill || !this.report || !this.board) return;
    const step = this.currentTrackStep(this.replayMode, this.replayIndex);
    if (step && this.gradesEnabled() && !this.moveGrades.has(gradeKey(step.fenBefore, step.uci))) {
      void this.ensureStepGrade(step.fenBefore, step.uci, this.scoreVersion);
    }
    const view = this.currentBoardView(drill);
    this.board.update({
      fen: view.fen,
      orientation: drill.sideToMove,
      locked: false,
      lastMove: view.lastMove,
      arrows: view.arrows,
      badge: view.badge,
      badgeKey: `${this.replayMode}|${this.replayIndex}|${view.fen}`,
    });
    const caption = this.host.querySelector<HTMLElement>('.calc-replay-caption');
    if (caption) caption.textContent = view.caption;
    this.host.querySelectorAll<HTMLButtonElement>('.calc-ply-row').forEach((row) => {
      const idx = Number(row.dataset['index'] ?? -1);
      const current = !row.disabled && idx === this.replayIndex;
      row.setAttribute('aria-current', current ? 'step' : 'false');
    });
    this.paintRowGrades();
    this.paintReplayControls();
  }

  private paintReplayControls(): void {
    const maxReplay = this.activeTrackLength();
    const startBtn = this.host.querySelector<HTMLButtonElement>('[data-action="replay-start"]');
    if (startBtn) startBtn.disabled = this.replayIndex <= 0;
    const prevBtn = this.host.querySelector<HTMLButtonElement>('[data-action="replay-prev"]');
    if (prevBtn) prevBtn.disabled = this.replayIndex <= 0;
    const toggleBtn = this.host.querySelector<HTMLButtonElement>('[data-action="replay-toggle"]');
    if (toggleBtn) {
      toggleBtn.disabled = maxReplay === 0;
      toggleBtn.textContent = this.autoplayTimer !== null ? tr('engine.pause') : tr('training.puzzles.play');
    }
    const nextBtn = this.host.querySelector<HTMLButtonElement>('[data-action="replay-next"]');
    if (nextBtn) nextBtn.disabled = this.replayIndex >= maxReplay;
    const endBtn = this.host.querySelector<HTMLButtonElement>('[data-action="replay-end"]');
    if (endBtn) endBtn.disabled = this.replayIndex >= maxReplay;
    const gradesBtn = this.host.querySelector<HTMLButtonElement>('[data-action="grades"]');
    if (gradesBtn) gradesBtn.setAttribute('aria-pressed', String(trainGradesOn()));
  }

  private rowBadgeHtml(fenBefore: string, uci: string | undefined): string {
    if (!uci || !this.report || !this.gradesEnabled()) return '';
    const cls = this.moveGrades.get(gradeKey(fenBefore, uci));
    if (!cls) return '';
    const settings = this.deps.getSettings?.() ?? { class_labels: {} };
    return classBadge(cls, 16, classLabel(settings, cls));
  }

  private paintRowGrades(): void {
    if (!this.report) return;
    this.host.querySelectorAll<HTMLElement>('.calc-ply-row [data-grade-slot]').forEach((slot) => {
      const fenBefore = slot.dataset['fen'] ?? '';
      const uci = slot.dataset['uci'] ?? '';
      const html = this.rowBadgeHtml(fenBefore, uci);
      if (slot.innerHTML !== html) slot.innerHTML = html;
    });
  }

  private render(): void {
    this.paintCoach();
    const filtered = this.filteredDrills();
    const drill = this.activeDrill();
    const sourceFilters: [SourceFilter, string][] = [
      ['all', tr('training.clock.allSources')],
      ['game', tr('training.clock.myGames')],
      ['puzzle', tr('training.puzzles.puzzles')],
      ['curated', tr('training.clock.curated')],
    ];
    const catFilters: [CategoryFilter, string][] = [
      ['all', tr('training.calculation.allTypes')],
      ['tactical', tr('training.calculation.tactical')],
      ['strategic', tr('training.calculation.strategic')],
    ];

    const workspaceHtml = drill ? this.workspaceHtml(drill) : `<div class="trainer-empty">${tr('training.calculation.noCalculationDrillsMatchTheCurrent')}</div>`;

    this.dropBoards();

    const paintKey = `${drill?.id ?? ''}|${this.report ? 'scored' : 'input'}|${this.replayMode}`;
    const scrollers = ['.trainer-panel', '.calc-ply-list'];
    const offsets = paintKey === this.paintKey ? scrollers.map((selector) => this.host.querySelector(selector)?.scrollTop ?? 0) : [];
    this.paintKey = paintKey;

    this.host.innerHTML = `
      <section class="trainer">
        <header class="practice-home-head">
          <div>
            <p class="practice-kicker">${tr('training.calculation.deepVISUALIZATION')}</p>
            <h2>${tr('training.calculation.calculationDrills')}</h2>
            <p>${tr(this.moveSequence ? 'training.calculation.moveSequenceIntro' : 'training.calculation.piecesAreLockedCalculateAnEntire')}</p>
          </div>
          <div class="trainer-stats" aria-label="${tr('training.calculation.calculationSessionStats')}">
            ${this.statsHtml()}
          </div>
        </header>

        <div class="trainer-toolbar">
          <div class="trainer-filters">
            <div class="trainer-segment" role="group" aria-label="${tr('training.clock.filterBySource')}">
              ${sourceFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="trainer-chip" data-action="source" data-value="${id}" aria-pressed="${this.sourceFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
            <div class="trainer-segment" role="group" aria-label="${tr('training.calculation.filterByCategory')}">
              ${catFilters
                .map(
                  ([id, label]) =>
                    `<button type="button" class="trainer-chip" data-action="category" data-value="${id}" aria-pressed="${this.categoryFilter === id}">${label}</button>`,
                )
                .join('')}
            </div>
          </div>
          <div class="trainer-picker">
            <select aria-label="${tr('training.calculation.chooseACalculationDrill')}" data-action="pick-drill" ${filtered.length === 0 ? 'disabled' : ''}>
              ${filtered
                .map(
                  (item, idx) =>
                    `<option value="${esc(item.id)}" ${drill?.id === item.id ? 'selected' : ''}>${idx + 1}. ${esc(item.title)} (${item.category})</option>`,
                )
                .join('')}
            </select>
            <button type="button" class="btn chip-btn" data-action="next-drill" ${filtered.length <= 1 ? 'disabled' : ''}>${tr('training.calculation.nextDrill')}</button>
          </div>
        </div>

        ${workspaceHtml}
        <p class="sr-only" data-role="sequence-status" role="status" aria-live="polite" aria-atomic="true"></p>
      </section>
    `;
    offsets.forEach((top, index) => {
      const scroller = this.host.querySelector(scrollers[index]!);
      if (scroller) scroller.scrollTop = top;
    });

    if (drill) {
      const boardHost = this.host.querySelector<HTMLElement>('.calc-board');
      if (boardHost && this.moveSequence && !this.report) {
        this.board = new CalculationBoard(boardHost, {
          sequence: true,
          onSequenceMove: (uci) => this.onSequenceMove(uci),
        });
        this.paintSequence(drill);
      } else if (boardHost) {
        this.board = new CalculationBoard(boardHost, {
          onBoardInput: () => {
            if (this.autoplayTimer !== null) {
              this.stopAutoplay();
              this.paintReplayControls();
            }
          },
        });
        const view = this.currentBoardView(drill);
        this.board.update({
          fen: view.fen,
          orientation: drill.sideToMove,
          locked: !this.report,
          lastMove: view.lastMove,
          arrows: view.arrows,
          badge: view.badge,
          badgeKey: `${this.replayMode}|${this.replayIndex}|${view.fen}`,
        });
      }
    }
  }

  /** The legal prefix of the written line: entered sequence moves and where they lead. */
  private playedLine(drill: CalculationDrill): { moves: SequenceMove[]; sans: string[]; fen: string } {
    const legal = validateVariation(drill.fen, this.rawInput).plies.filter((ply) => ply.legal);
    const moves: SequenceMove[] = legal.map((ply, idx) => ({
      step: idx + 1,
      from: ply.uci!.slice(0, 2),
      to: ply.uci!.slice(2, 4),
      uci: ply.uci!,
      san: ply.san!,
    }));
    const last = legal.at(-1);
    return { moves, sans: legal.map((ply) => ply.san!), fen: last?.fenAfter ?? drill.fen };
  }

  private paintSequence(drill: CalculationDrill): void {
    if (!this.moveSequence || this.report || !this.board) return;
    const { moves, fen } = this.playedLine(drill);
    if (moves.length === 0) this.peeking = false;
    this.board.updateSequence({
      startFen: drill.fen,
      plannedFen: fen,
      orientation: drill.sideToMove,
      active: !this.scoring,
      moves,
      peeking: this.peeking && moves.length > 0,
    });
    const peekBtn = this.host.querySelector<HTMLButtonElement>('[data-action="peek"]');
    if (peekBtn) {
      peekBtn.disabled = this.scoring || moves.length === 0;
      peekBtn.setAttribute('aria-pressed', String(this.peeking && moves.length > 0));
    }
  }

  private announce(message: string): void {
    const status = this.host.querySelector<HTMLElement>('[data-role="sequence-status"]');
    if (!status) return;
    if (this.announceTimer !== null) {
      window.clearTimeout(this.announceTimer);
      this.announceTimer = null;
    }
    // Defer the re-write onto a fresh frame/tick when repeating the exact same phrase so
    // browsers do not coalesce the clear-and-set before committing to the accessibility tree.
    if (status.textContent === message) {
      status.textContent = '';
      this.announceTimer = window.setTimeout(() => {
        this.announceTimer = null;
        if (!this.disposed) status.textContent = message;
      }, 30);
      return;
    }
    status.textContent = message;
  }

  private setPeeking(next: boolean): void {
    if (!this.moveSequence || this.report || this.scoring) next = false;
    const drill = this.activeDrill();
    if (!drill) return;
    if (next && this.playedLine(drill).moves.length === 0) next = false;
    if (this.peeking === next) return;
    this.peeking = next;
    this.paintSequence(drill);
  }

  private onSequenceMove(uci: string): void {
    const drill = this.activeDrill();
    if (!drill || this.scoring || this.disposed) return;
    this.peeking = false;
    // Anything after an illegal typed token goes: the line continues from the board.
    const { sans } = this.playedLine(drill);
    const next = validateVariation(drill.fen, [...sans, uci].join(' ')).plies.at(-1);
    if (!next?.san) {
      this.paintSequence(drill);
      return;
    }
    const moves = [...sans, next.san];
    this.writeLine(drill, moves);
    this.announce(tr('training.calculation.sequenceAdded', { step: moves.length, move: next.san }));
  }

  private takeBackMove(): void {
    const drill = this.activeDrill();
    if (!drill || this.scoring || this.report || this.disposed) return;
    const tokens = parseVariationTokens(this.rawInput);
    if (tokens.length === 0) return;
    const { moves } = this.playedLine(drill);
    const removed = tokens[tokens.length - 1]!;
    const wasInSequence = tokens.length <= moves.length;
    this.peeking = false;
    this.writeLine(drill, tokens.slice(0, -1));
    if (wasInSequence) {
      this.announce(tr('training.calculation.sequenceTakenBack', { move: removed }));
    }
  }

  private clearSequence(allowTextOnly = false): void {
    const drill = this.activeDrill();
    if (!drill || this.scoring || this.report || this.disposed) return;
    const { moves } = this.playedLine(drill);
    if (moves.length === 0 && (!allowTextOnly || !this.rawInput)) return;
    this.peeking = false;
    this.writeLine(drill, []);
    if (moves.length > 0) {
      this.announce(tr('training.calculation.sequenceCleared'));
    }
  }

  private writeLine(drill: CalculationDrill, moves: string[]): void {
    this.rawInput = numbered(drill.fen, moves);
    const input = this.host.querySelector<HTMLTextAreaElement>('#calcVariationInput');
    if (input) input.value = this.rawInput;
    this.paintInput(drill);
  }

  private workspaceHtml(drill: CalculationDrill): string {
    const view = this.currentBoardView(drill);
    const locked = !this.report;
    const tokens = parseVariationTokens(this.rawInput);
    const sequenceCount = this.moveSequence && locked ? this.playedLine(drill).moves.length : 0;
    const maxReplay = this.activeTrackLength();

    const replayBarHtml = this.report
      ? `<div class="calc-replay-bar" role="group" aria-label="${tr('training.calculation.replayControls')}">
          <div class="calc-replay-nav">
            <button type="button" class="btn chip-btn" data-action="replay-start" ${this.replayIndex <= 0 ? 'disabled' : ''} aria-label="${tr('summary.startPosition')}">|&lt;</button>
            <button type="button" class="btn chip-btn" data-action="replay-prev" ${this.replayIndex <= 0 ? 'disabled' : ''} aria-label="${tr('training.calculation.previousPly')}">&lt;</button>
            <button type="button" class="btn btn-primary" data-action="replay-toggle" ${maxReplay === 0 ? 'disabled' : ''}>${this.autoplayTimer !== null ? tr('engine.pause') : tr('training.puzzles.play')}</button>
            <button type="button" class="btn chip-btn" data-action="replay-next" ${this.replayIndex >= maxReplay ? 'disabled' : ''} aria-label="${tr('training.calculation.nextPly')}">&gt;</button>
            <button type="button" class="btn chip-btn" data-action="replay-end" ${this.replayIndex >= maxReplay ? 'disabled' : ''} aria-label="${tr('training.puzzles.endOfLine')}">&gt;|</button>
          </div>
          <button type="button" class="chip-btn calc-grades-toggle" data-action="grades" aria-pressed="${trainGradesOn()}">${tr('training.grades.toggle')}</button>
        </div>`
      : '';

    const rightPanelHtml = this.report
      ? this.reportHtml(drill, this.report)
      : `<div class="calc-input-block">
          <label for="calcVariationInput">
            <span>${tr('training.calculation.enterYourFullVariationSANOr')}</span>
            <span>${tn('training.calculation.plies', tokens.length, { depth: drill.targetDepth })}</span>
          </label>
          <textarea
            id="calcVariationInput"
            class="calc-textarea"
            data-role="variation-input"
            placeholder="${esc(tr('training.calculation.placeholderLine'))}"
            ${this.scoring ? 'disabled' : ''}
          >${esc(this.rawInput)}</textarea>
          <div class="calc-token-preview" aria-label="${tr('training.calculation.parsedMoveTokens')}">
            ${tokens.length > 0
                ? tokens
                    .map(
                      (tok, idx) =>
                        `<span class="calc-token-pill">${esc(formatPlyPrefix(drill.fen, idx))} ${esc(tok)}</span>`,
                    )
                    .join('')
                : `<span class="calc-engine-note">${tr('training.calculation.includeBothYourMovesAndThe')}</span>`}
          </div>
          <div class="calc-input-actions" data-sequence="${this.moveSequence}">
            <button type="button" class="btn btn-primary" data-action="submit" ${this.scoring || tokens.length === 0 ? 'disabled' : ''}>${this.scoring ? tr('training.calculation.scoringWithEngine') : tr('training.calculation.scoreVariation')}</button>
            ${this.moveSequence ? `<button type="button" class="btn chip-btn" data-action="take-back" ${this.scoring || tokens.length === 0 ? 'disabled' : ''}>${tr('training.calculation.takeBack')}</button>` : ''}
            ${this.moveSequence ? `<button type="button" class="btn chip-btn calc-peek" data-action="peek" aria-pressed="${this.peeking}" title="${esc(tr('training.calculation.peekOriginalHelp'))}" ${this.scoring || sequenceCount === 0 ? 'disabled' : ''}>${tr('training.calculation.peekOriginal')}</button>` : ''}
            <button type="button" class="btn chip-btn" data-action="clear" ${this.scoring || !this.rawInput ? 'disabled' : ''}>${tr('settings.clear')}</button>
          </div>
        </div>`;

    return `
      <div class="trainer-layout">
        <div class="trainer-board-col">
          <div class="calc-board-banner">
            <span class="calc-lock-badge" data-locked="${locked}">
              ${locked ? tr(this.moveSequence ? 'training.calculation.moveSequenceBadge' : 'training.calculation.lockedMovingPiecesIsDisabled') : tr('training.calculation.replayUnlockedSteppingThroughVariation')}
            </span>
            ${locked ? `<button type="button" class="chip-btn calc-sequence" data-action="move-sequence" aria-pressed="${this.moveSequence}" title="${esc(tr('training.calculation.moveSequenceHelp'))}" ${this.scoring ? 'disabled' : ''}>${tr('training.calculation.moveSequence')}</button>` : ''}
            <span class="calc-turn-pill">${drill.sideToMove === 'w' ? tr('training.clock.whiteToMove') : tr('training.clock.blackToMove')}</span>
          </div>
          <div class="calc-board" data-locked="${locked}" data-sequence="${locked && this.moveSequence}"></div>
        </div>

        <aside class="trainer-panel">
          ${replayBarHtml}
          <div class="calc-replay-caption">${esc(view.caption)}</div>
          <div class="trainer-meta">
            <div class="trainer-badges">
              <span class="trainer-badge trainer-badge--primary">${esc(drill.category)}</span>
              <span class="trainer-badge">${esc(sourceLabel(drill.source))}</span>
              <span class="trainer-badge">${esc(drill.difficulty)}</span>
              <span class="trainer-badge">${tr('training.calculation.targetPlies', { value: drill.targetDepth })}</span>
            </div>
            <h3>${esc(drill.title)}</h3>
            <p>${esc(drill.prompt)}</p>
          </div>

          ${rightPanelHtml}

          <div class="calc-footer-actions">
            ${this.report
                ? `<button type="button" class="btn chip-btn" data-action="retry">${tr('insights.tryAgain')}</button>
                   <button type="button" class="btn btn-primary" data-action="next-drill">${tr('training.calculation.nextDrill')}</button>`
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

  private reportHtml(drill: CalculationDrill, report: CalculationScoreReport): string {
    const modeTabs: [ReplayMode, string][] = [
      ['user_line', tr('training.calculation.yourLine', { value: report.plies.length })],
      ['engine_replay', tr('training.calculation.replayVsEngine', { value: report.engineReplay.length })],
      ['engine_pv', tr('training.calculation.engineBest', { value: report.enginePvSteps.length })],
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
                    ? tr('settings.you')
                    : step.engineDeviated
                      ? tr('training.calculation.engineYouHad', { value: step.userPlannedSan ?? '—' })
                      : tr('engine.fallbackName');
                return `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${idx + 1}" data-state="${state}" aria-current="${this.replayIndex === idx + 1 ? 'step' : 'false'}">
                  <span class="calc-ply-san"><span class="calc-ply-grade" data-grade-slot data-fen="${esc(step.fenBefore)}" data-uci="${esc(step.uci)}">${this.rowBadgeHtml(step.fenBefore, step.uci)}</span>${esc(formatPlyPrefix(drill.fen, step.plyIndex))} ${esc(step.san)}</span>
                  <span class="calc-ply-detail">${esc(tag)}</span>
                </button>`;
              })
              .join('')
          : `<p class="calc-engine-note">${tr('training.calculation.noLegalMovesToReplayAgainst')}</p>`;
    } else if (this.replayMode === 'engine_pv') {
      rowsHtml =
        report.enginePvSteps.length > 0
          ? report.enginePvSteps
              .map(
                (step, idx) => `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${idx + 1}" aria-current="${this.replayIndex === idx + 1 ? 'step' : 'false'}">
                  <span class="calc-ply-san"><span class="calc-ply-grade" data-grade-slot data-fen="${esc(step.fenBefore)}" data-uci="${esc(step.uci)}">${this.rowBadgeHtml(step.fenBefore, step.uci)}</span>${esc(formatPlyPrefix(drill.fen, step.plyIndex))} ${esc(step.san)}</span>
                  <span class="calc-ply-detail">${tr('training.calculation.enginePV')}</span>
                </button>`,
              )
              .join('')
          : `<p class="calc-engine-note">${tr('training.calculation.noReferenceEngineLineAvailable')}</p>`;
    } else {
      let legalCounter = 0;
      rowsHtml = report.plies
        .map((ply) => {
          if (ply.legal) legalCounter += 1;
          const jumpIdx = ply.legal ? legalCounter : -1;
          const state = !ply.legal ? 'illegal' : ply.accurate === false ? 'deviated' : 'ok';
          const detail = !ply.legal
            ? ply.skippedAfterIllegal
              ? tr('training.calculation.notReached')
              : tr('training.calculation.illegalMove')
            : ply.isUserMove
              ? ply.cpLoss === 0
                ? tr('class.best')
                : tr('training.calculation.pawnsMore', { value: ((ply.cpLoss ?? 0) / 100).toFixed(2), value2: ply.bestSan ? ` ${tr('training.calculation.bestMore', { value: ply.bestSan })}` : '' })
              : tr('training.calculation.opponentReply');
          const slot = ply.legal && ply.uci
            ? `<span class="calc-ply-grade" data-grade-slot data-fen="${esc(ply.fenBefore)}" data-uci="${esc(ply.uci)}">${this.rowBadgeHtml(ply.fenBefore, ply.uci)}</span>`
            : '';
          return `<button type="button" class="calc-ply-row" data-action="replay-jump" data-index="${jumpIdx}" data-state="${state}" ${!ply.legal ? 'disabled' : ''} aria-current="${ply.legal && this.replayIndex === jumpIdx ? 'step' : 'false'}">
            <span class="calc-ply-san">${slot}${esc(formatPlyPrefix(drill.fen, ply.plyIndex))} ${esc(ply.san ?? ply.rawToken)}</span>
            <span class="calc-ply-detail">${esc(detail)}</span>
          </button>`;
        })
        .join('');
    }

    return `
      <div class="trainer-scoreboard" aria-label="${tr('training.calculation.calculationScoreBreakdown')}">
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.overallScore)}">${report.overallScore}</strong>
          <span>${tr('training.calculation.overall')}</span>
        </div>
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.legalityScore)}">${report.legalPlies}/${report.totalEnteredPlies}</strong>
          <span>${tr('training.calculation.legality', { value: report.legalityScore })}</span>
        </div>
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.evalScore)}">${(report.avgUserCpLoss / 100).toFixed(2)}</strong>
          <span>${tr('training.calculation.avgLoss', { value: report.evalScore })}</span>
        </div>
        <div class="trainer-metric">
          <strong data-tone="${scoreTone(report.depthScore)}">${report.accuratePlies}/${report.targetDepth}</strong>
          <span>${tr('training.calculation.depth', { value: report.depthScore })}</span>
        </div>
      </div>

      <p class="calc-summary">${esc(report.summary)}</p>
      <p class="calc-engine-note">${report.usedExactEngine
          ? tr('training.calculation.evaluatedWithTheLocalEngine')
          : tr('training.calculation.scoredAgainstTheReferenceEngineLine')}</p>

      <div class="calc-mode-tabs" role="tablist" aria-label="${tr('training.calculation.replayTrack')}">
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
        this.peeking = false;
        this.rawInput = '';
        this.stopAutoplay();
        this.clearReportState();
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        this.render();
        return;
      case 'category':
        this.categoryFilter = (button.dataset['value'] as CategoryFilter) ?? 'all';
        this.peeking = false;
        this.rawInput = '';
        this.stopAutoplay();
        this.clearReportState();
        this.activeDrillId = this.filteredDrills()[0]?.id ?? null;
        this.render();
        return;
      case 'next-drill':
        this.nextDrill();
        return;
      case 'submit':
        await this.submitVariation();
        return;
      case 'move-sequence':
        this.peeking = false;
        this.moveSequence = !this.moveSequence;
        writeMoveSequencePreference(this.moveSequence);
        this.render();
        this.host.querySelector<HTMLElement>('[data-action="move-sequence"]')?.focus({ preventScroll: true });
        return;
      case 'grades':
        toggleTrainGrades();
        this.paintReplayStep();
        if (this.autoplayTimer !== null && this.gradesEnabled()) {
          void this.prefetchTrackGrades(this.replayMode, this.scoreVersion);
        }
        return;
      case 'take-back':
        this.takeBackMove();
        return;
      case 'clear':
        if (this.moveSequence) this.clearSequence(true);
        else if (drill && !this.scoring) this.writeLine(drill, []);
        return;
      case 'retry':
        this.stopAutoplay();
        this.peeking = false;
        this.clearReportState();
        this.render();
        return;
      case 'replay-mode':
        this.stopAutoplay();
        this.replayMode = (button.dataset['mode'] as ReplayMode) ?? 'user_line';
        this.replayIndex = 0;
        this.render();
        return;
      case 'replay-start':
        this.stopAutoplay();
        this.replayIndex = 0;
        this.paintReplayStep();
        return;
      case 'replay-prev':
        this.stopAutoplay();
        this.replayIndex = Math.max(0, this.replayIndex - 1);
        this.paintReplayStep();
        return;
      case 'replay-next':
        this.stopAutoplay();
        this.replayIndex = Math.min(this.activeTrackLength(), this.replayIndex + 1);
        this.paintReplayStep();
        return;
      case 'replay-end':
        this.stopAutoplay();
        this.replayIndex = this.activeTrackLength();
        this.paintReplayStep();
        return;
      case 'replay-toggle':
        this.toggleAutoplay();
        return;
      case 'replay-jump': {
        this.stopAutoplay();
        const idx = Number(button.dataset['index'] ?? 0);
        if (Number.isFinite(idx) && idx >= 0 && idx <= this.activeTrackLength()) {
          this.replayIndex = idx;
          this.paintReplayStep();
        }
        return;
      }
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
    if (target.dataset['role'] !== 'variation-input') return;
    this.rawInput = (target as HTMLTextAreaElement).value;

    const drill = this.activeDrill();
    if (drill) this.paintInput(drill);
  }

  /** Update the token preview, the buttons and the board without losing the text field's focus. */
  private paintInput(drill: CalculationDrill): void {
    this.paintSequence(drill);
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
          : `<span class="calc-engine-note">${tr('training.calculation.includeBothYourMovesAndThe')}</span>`;
    }
    const labelCount = this.host.querySelector<HTMLElement>('.calc-input-block label span:last-child');
    if (labelCount) {
      labelCount.textContent = tn('training.calculation.plies', tokens.length, { depth: drill.targetDepth });
    }
    const submitBtn = this.host.querySelector<HTMLButtonElement>('[data-action="submit"]');
    if (submitBtn) submitBtn.disabled = this.scoring || tokens.length === 0;
    const clearBtn = this.host.querySelector<HTMLButtonElement>('[data-action="clear"]');
    if (clearBtn) clearBtn.disabled = this.scoring || !this.rawInput;
    const takeBack = this.host.querySelector<HTMLButtonElement>('[data-action="take-back"]');
    if (takeBack) takeBack.disabled = this.scoring || tokens.length === 0;
  }

  private onChange(event: Event): void {
    const target = event.target as HTMLElement;
    if (target.dataset['action'] === 'pick-drill') {
      const value = (target as HTMLSelectElement).value;
      if (value) this.selectDrill(value);
    }
  }

  private onKeyDown(event: KeyboardEvent): void {
    const target = event.target as HTMLElement | null;
    if (target?.dataset?.['role'] === 'variation-input' && (event.ctrlKey || event.metaKey) && event.key === 'Enter') {
      event.preventDefault();
      void this.submitVariation();
      return;
    }
    if (target?.closest?.('[data-action="peek"]') && (event.key === ' ' || event.key === 'Enter')) {
      event.preventDefault();
      if (!event.repeat) this.setPeeking(true);
    }
  }

  private onKeyUp(event: KeyboardEvent): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest?.('[data-action="peek"]') && (event.key === ' ' || event.key === 'Enter')) {
      this.setPeeking(false);
    }
  }

  private onPointerDown(event: PointerEvent): void {
    if (event.button !== 0) return;
    const button = (event.target as HTMLElement | null)?.closest?.<HTMLButtonElement>('[data-action="peek"]');
    if (!button || button.disabled) return;
    try { button.setPointerCapture(event.pointerId); } catch { /* Synthetic events have no active pointer. */ }
    this.setPeeking(true);
  }

  private onPointerEnd(event: Event): void {
    if (!this.peeking) return;
    const button = (event.target as HTMLElement | null)?.closest?.('[data-action="peek"]');
    if (button) this.setPeeking(false);
  }

  private onFocusOut(event: Event): void {
    if (!this.peeking) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest?.('[data-action="peek"]')) this.setPeeking(false);
  }

  private onWindowKeyDown(event: KeyboardEvent): void {
    if (event.defaultPrevented || !this.moveSequence || this.report || this.scoring) return;
    if (isTypingTarget(event.target)) return;
    if (this.board?.hasPendingPromotion()) return;
    if (typeof document !== 'undefined' && (
      hasOpenDialog(document)
      || document.querySelector(':popover-open, details[open] > .tm-menu, details[open] [role="menu"]')
    )) return;

    const key = event.key;
    if ((key === 'Backspace' && !event.ctrlKey && !event.metaKey && !event.altKey)
      || ((key === 'z' || key === 'Z') && !event.altKey && !event.shiftKey)) {
      if (parseVariationTokens(this.rawInput).length === 0) return;
      event.preventDefault();
      this.takeBackMove();
      return;
    }
    if (key === 'Escape' && !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey) {
      if (this.peeking) {
        event.preventDefault();
        this.setPeeking(false);
        return;
      }
      const drill = this.activeDrill();
      if (!drill || this.playedLine(drill).moves.length === 0) return;
      event.preventDefault();
      this.clearSequence();
      return;
    }
    if ((key === 'v' || key === 'V') && !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey) {
      if (!event.repeat) this.setPeeking(true);
    }
  }

  private onWindowKeyUp(event: KeyboardEvent): void {
    if (event.key === 'v' || event.key === 'V') this.setPeeking(false);
  }
}

export function mountCalculation(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new CalculationView(host, deps);
  void view.start();
  return () => view.dispose();
}
