import { themeLabel } from '../puzzles/solvePanel';
import { playSolution, solutionLineMarkup, solutionPosition, updateSolutionLine, type SolutionPlayback } from '../puzzles/solutionPlayback';
import { t as tr } from '../../../i18n';
import { Chess } from 'chess.js';
import { legalDests, playUci } from '../../../data/chessutil';
import { MAX_WOODPECKER_NAME_LEN, type WoodpeckerOptions, type WoodpeckerProgress, type WoodpeckerSet } from '../../../data/puzzleTypes';
import { gradeTrainMove, isNearMiss, NEAR_MISS_MS, nearMissMessage, toggleTrainGrades, trainGradesOn, type MoveBadge } from '../../../logic/trainGrades';
import { nearMiss, pieceHint, playPuzzleMove, showPuzzleSolution, startPuzzle, type PuzzleSolveState } from '../../../logic/puzzles';
import { takeWoodpeckerRequest } from '../../../logic/trainingToday';
import { escapeHtml, icons } from '../../icons';
import { openRenameModal, openWarningModal } from '../../modal';
import { PracticeBoard } from '../practice/board';
import type { TrainSectionDeps } from '../registry';
import { accuracy, chart, clock, target } from './stats';

const themes = ['fork', 'pin', 'skewer', 'hangingPiece', 'mateIn1', 'mateIn2', 'backRankMate',
  'discoveredAttack', 'deflection', 'trappedPiece', 'sacrifice', 'endgame', 'opening'];

function defaultSetLabel(set: WoodpeckerSet): string {
  const { source, min_rating, max_rating, themes } = set.options;
  return source === 'game' ? tr('training.woodpecker.myMistakes') : `Lichess · ${min_rating ?? 0}–${max_rating ?? '∞'}${themes.length ? ' · ' + themes.map(themeLabel).join(', ') : ''}`;
}

function setTitle(set: WoodpeckerSet): string {
  return set.options.name?.trim() || defaultSetLabel(set);
}

function setMenuHtml(set: WoodpeckerSet, canRename: boolean, canDelete: boolean): string {
  if (!canRename && !canDelete) return '';
  const moreLabel = escapeHtml(tr('training.manage.moreActions', { value: setTitle(set) }));
  return `<details class="tools-more train-item-more">
    <summary class="icon-btn" aria-label="${moreLabel}" title="${escapeHtml(tr('coach.more'))}">${icons.more(16)}</summary>
    <div class="tm-menu" role="menu">
      ${canRename ? `<button type="button" class="tm-item" role="menuitem" data-action="rename-set" data-id="${set.id}">${icons.edit(15)}<span>${tr('training.manage.rename')}</span></button>` : ''}
      ${canDelete ? `<button type="button" class="tm-item is-danger" role="menuitem" data-action="delete-set" data-id="${set.id}">${icons.trash(15)}<span>${tr('training.manage.delete')}</span></button>` : ''}
    </div>
  </details>`;
}

function card(set: WoodpeckerSet, canRename: boolean, canDelete: boolean): string {
  const active = set.cycles.at(-1)!;
  const { size } = set.options;
  const title = setTitle(set);
  const description = defaultSetLabel(set);
  const subtitle = set.options.name?.trim() ? `<p class="practice-muted">${escapeHtml(description)}</p>` : '';
  return `<article class="practice-panel"><p class="practice-kicker">${tr('training.woodpecker.set', { value: set.id })}</p><h3>${escapeHtml(title)}</h3>${subtitle}
    <p>${tr('training.woodpecker.cycle', { value: active.cycle, value2: active.completed, value3: size, value4: clock(active.elapsed_ms), value5: target(set) })}</p>
    ${chart(set)}
    <div class="drill-actions"><button class="btn-primary" data-action="resume" data-id="${set.id}">
      ${tr('training.woodpecker.cycleMore', { value: active.completed || active.elapsed_ms ? tr('engine.resume') : tr('training.woodpecker.start'), value2: active.cycle })}</button>${setMenuHtml(set, canRename, canDelete)}</div></article>`;
}

export function mountWoodpecker(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new WoodpeckerView(host, deps);
  void view.load();
  return () => view.dispose();
}

class WoodpeckerView {
  private sets: WoodpeckerSet[] = [];
  private set?: WoodpeckerSet;
  private puzzle?: PuzzleSolveState;
  private board?: PracticeBoard;
  private timer?: ReturnType<typeof setInterval>;
  private started = 0;
  private pausedAt?: number;
  private busy = false;
  /** A move on the board that is being graded, or is about to be taken back. The clock waits for it. */
  private trial: { fen: string; uci: string; cls: MoveBadge['cls'] | null; since: number } | null = null;
  private disposed = false;
  private unsaved?: WoodpeckerProgress;
  private lastSave?: Promise<unknown>;
  private playback: SolutionPlayback | null = null;
  private solutionPly: number | null = null;
  private readonly listeners = new AbortController();

  constructor(private readonly host: HTMLElement, private readonly deps: TrainSectionDeps) {
    const signal = this.listeners.signal;
    host.addEventListener('click', this.onClick, { signal });
    host.addEventListener('change', this.onChange, { signal });
    host.addEventListener('submit', this.onSubmit, { signal });
    if (typeof document !== 'undefined') {
      document.addEventListener('click', (event) => {
        const target = event.target as HTMLElement | null;
        this.host.querySelectorAll?.<HTMLDetailsElement>('details.train-item-more[open]').forEach((menu) => {
          if (!target || !menu.contains(target)) menu.open = false;
        });
      }, { signal });
      document.addEventListener('keydown', (event) => {
        if (event.key === 'Escape') {
          const openMenu = this.host.querySelector?.<HTMLDetailsElement>('details.train-item-more[open]');
          if (!openMenu) return;
          openMenu.open = false;
          openMenu.querySelector<HTMLElement>('summary')?.focus();
          return;
        }
        if (this.disposed || !this.set || this.puzzle?.status !== 'revealed') return;
        const target = event.target as HTMLElement | null;
        if (target?.matches?.('input, textarea, select') || target?.isContentEditable || target?.closest?.('[role="dialog"], dialog[open]') || event.ctrlKey || event.metaKey || event.altKey) return;
        if (event.defaultPrevented || event.repeat || event.isComposing) return;
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
        const current = this.solutionPly ?? this.puzzle.played.length;
        this.stepTo(current + (event.key === 'ArrowLeft' ? -1 : 1));
        event.preventDefault();
      }, { signal });
    }
  }

  dispose(): void {
    this.disposed = true;
    this.stopPlayback();
    this.listeners.abort();
    if (this.timer !== undefined && this.set) void this.save(this.stop(null));
    this.board?.dispose();
  }

  private stopPlayback(): void {
    this.playback?.stop();
    this.playback = null;
  }

  private paintSolutionStep(ply: number): void {
    const state = this.puzzle;
    if (this.disposed || !state || state.status !== 'revealed') return;
    const clamped = Math.max(0, Math.min(state.played.length, ply));
    this.solutionPly = clamped;
    const pos = solutionPosition(state, clamped);
    this.board?.update({
      fen: pos.fen,
      orientation: state.orientation === 'white' ? 'w' : 'b',
      interactive: false,
      dests: new Map(),
      hintArrow: null,
      lastMove: pos.lastMove,
    });
    updateSolutionLine(this.host.querySelector('.training-solution'), clamped, state.played.length);
  }

  private stepTo(ply: number): void {
    if (this.disposed || !this.puzzle || this.puzzle.status !== 'revealed' || !Number.isInteger(ply)) return;
    this.stopPlayback();
    this.paintSolutionStep(ply);
  }

  async load(): Promise<void> {
    this.stopPlayback();
    this.solutionPly = null;
    this.puzzle = undefined;
    const requested = takeWoodpeckerRequest();
    const source = this.deps.source;
    if (!source.woodpeckerSets || !source.createWoodpecker || !source.saveWoodpecker) {
      this.host.innerHTML = `<p class="practice-loading">${tr('training.woodpecker.openTheDesktopAppToCreate')}</p>`;
      return;
    }
    this.host.innerHTML = `<p class="practice-loading">${tr('training.woodpecker.loadingYourSets')}</p>`;
    try {
      const sets = await source.woodpeckerSets();
      if (this.disposed) return;
      this.sets = sets;
      const resume = sets.find((set) => set.id === requested);
      if (resume) this.start(resume);
      else this.home();
    } catch (error) {
      if (!this.disposed) this.host.innerHTML = `<div class="practice-error" role="alert">${escapeHtml(String(error))}
        <button class="chip-btn" data-action="reload">${tr('insights.tryAgain')}</button></div>`;
    }
  }

  private home(): void {
    this.stopPlayback();
    this.solutionPly = null;
    this.puzzle = undefined;
    this.deps.coach?.hide();
    this.board?.dispose();
    this.board = undefined;
    this.set = undefined;
    this.pausedAt = undefined;
    clearInterval(this.timer);
    this.timer = undefined;
    const canRename = !!this.deps.source.renameWoodpecker;
    const canDelete = !!this.deps.source.deleteWoodpecker;
    this.host.innerHTML = `<section class="practice-home drill-home">
      <header class="practice-home-head"><div><p class="practice-kicker">${tr('training.woodpecker.timedREPETITION')}</p><h2>${tr('training.woodpecker.woodpeckerMethod')}</h2>
      <p>${tr('training.woodpecker.repeatTheSamePuzzlesInThe')}</p></div></header>
      ${this.sets.map((set) => card(set, canRename, canDelete)).join('')}
      <form class="practice-panel"><h3>${tr('training.woodpecker.newSet')}</h3>
        <div class="practice-form-row">
          <label>${tr('training.woodpecker.source')}<select name="source"><option value="lichess">${tr('training.woodpecker.localLichessPuzzles')}</option><option value="game">${tr('training.woodpecker.myAnalysedMistakes')}</option></select></label>
          <label>${tr('training.puzzles.puzzles')}<select name="size">${[25, 50, 100, 200].map((n) => `<option>${n}</option>`).join('')}</select></label>
        </div>
        <div data-filters><div class="practice-form-row">
          <label>${tr('training.woodpecker.minimumRating')}<input name="min" type="number" min="0" max="9999" placeholder="${tr('training.woodpecker.any')}"></label>
          <label>${tr('training.woodpecker.maximumRating')}<input name="max" type="number" min="0" max="9999" placeholder="${tr('training.woodpecker.any')}"></label>
        </div><p class="practice-muted">${tr('training.woodpecker.matchAnySelectedThemeLeaveAll')}</p>
        <div class="drill-themes">${themes.map((t) => `<label><input type="checkbox" name="theme" value="${t}">${themeLabel(t)}</label>`).join('')}</div></div>
        <p role="status"></p><button class="btn-primary" type="submit">${tr('training.woodpecker.createAmpStart')}</button>
      </form></section>`;
  }

  private onChange = (event: Event): void => {
    const input = event.target as HTMLSelectElement;
    if (input.name !== 'source') return;
    const filters = this.host.querySelector<HTMLElement>('[data-filters]')!;
    filters.hidden = input.value === 'game';
    filters.querySelectorAll('input').forEach((field) => { field.disabled = input.value === 'game'; });
  };

  private onSubmit = (event: Event): void => {
    event.preventDefault();
    if (this.busy) return;
    const form = new FormData(event.target as HTMLFormElement);
    const game = form.get('source') === 'game';
    void this.create({
      source: game ? 'game' : 'lichess',
      size: Number(form.get('size')),
      min_rating: !game && form.get('min') ? Number(form.get('min')) : null,
      max_rating: !game && form.get('max') ? Number(form.get('max')) : null,
      themes: game ? [] : form.getAll('theme').map(String),
    });
  };

  private async create(options: WoodpeckerOptions): Promise<void> {
    this.busy = true;
    const status = this.host.querySelector<HTMLElement>('[role="status"]')!;
    status.textContent = tr('training.woodpecker.buildingYourSet');
    try {
      const set = await this.deps.source.createWoodpecker!(options);
      if (this.disposed) return;
      this.busy = false;
      this.sets = [set, ...this.sets];
      this.start(set);
    } catch (error) {
      if (!this.disposed) status.textContent = String(error);
    } finally {
      this.busy = false;
    }
  }

  private onClick = (event: Event): void => {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!button) return;
    if (button.dataset['action'] === 'step') {
      this.stepTo(Number(button.dataset['ply']));
      return;
    }
    if (this.busy) return;
    switch (button.dataset['action']) {
      case 'reload': void this.load(); break;
      case 'resume': this.start(this.sets.find((s) => s.id === Number(button.dataset['id']))!); break;
      case 'rename-set':
        button.closest?.('details')?.removeAttribute('open');
        void this.renameSet(Number(button.dataset['id']));
        break;
      case 'delete-set':
        button.closest?.('details')?.removeAttribute('open');
        void this.deleteSet(Number(button.dataset['id']));
        break;
      case 'reveal': if (this.puzzle?.status === 'active') this.finish(false); break;
      case 'hint':
        if (!this.puzzle || this.busy || this.trial) break;
        this.puzzle = pieceHint(this.puzzle);
        this.paintBoard();
        break;
      case 'grades':
        toggleTrainGrades();
        this.host.querySelector('[data-action="grades"]')?.setAttribute('aria-pressed', String(trainGradesOn()));
        this.paintBoard();
        break;
      case 'next': if (this.set) this.start(this.set); break;
      case 'pause': if (this.set) void this.save(this.stop(null)); break;
      case 'back': this.home(); break;
      case 'retry': if (this.unsaved) void this.save(this.unsaved); break;
      case 'refresh': this.board?.dispose(); this.board = undefined; void this.load(); break;
    }
  };

  private pauseClock(): boolean {
    if (this.timer === undefined) return false;
    clearInterval(this.timer);
    this.timer = undefined;
    this.pausedAt = performance.now();
    return true;
  }

  private resumeClock(wasRunning: boolean, setId: number): void {
    if (!wasRunning || this.disposed || this.set?.id !== setId || this.timer !== undefined) return;
    if (this.pausedAt !== undefined) {
      this.started += performance.now() - this.pausedAt;
      this.pausedAt = undefined;
    }
    this.timer = setInterval(() => this.tick(), 100);
  }

  private async renameSet(id: number): Promise<void> {
    if (!this.deps.source.renameWoodpecker) return;
    const targetSet = this.sets.find((s) => s.id === id) ?? (this.set?.id === id ? this.set : undefined);
    if (!targetSet) return;
    const wasRunning = this.set?.id === id && this.pauseClock();
    try {
      await openRenameModal({
        title: tr('training.woodpecker.renameSet'),
        label: tr('training.practice.name'),
        value: setTitle(targetSet),
        maxLength: MAX_WOODPECKER_NAME_LEN,
        confirmLabel: tr('training.manage.save'),
        emptyError: tr('training.woodpecker.nameEmpty'),
        tooLongError: tr('training.woodpecker.nameTooLong', { value: MAX_WOODPECKER_NAME_LEN }),
        onSave: async (nextName) => {
          const key = nextName.toLowerCase();
          if (this.sets.some((item) => item.id !== id && item.options.name?.trim().toLowerCase() === key)) {
            throw new Error(tr('training.woodpecker.nameInUse'));
          }
          const updated = await this.deps.source.renameWoodpecker!(id, nextName);
          if (this.disposed) return;
          this.sets = this.sets.map((item) => item.id === updated.id
            ? { ...item, options: updated.options }
            : item);
          if (this.set?.id === updated.id) {
            this.set = { ...this.set, options: updated.options };
            if (wasRunning) {
              this.paintHeader();
            } else {
              const heading = this.host.querySelector?.<HTMLElement>('.drill-banner h2');
              const active = this.set.cycles.at(-1)!;
              if (heading) {
                heading.textContent = active.completed === 0 && this.set.cycles.length > 1
                  ? `${updated.options.name?.trim() || defaultSetLabel(this.set)} · ${tr('training.woodpecker.cycleComplete', { value: active.cycle - 1 })}`
                  : `${updated.options.name?.trim() || defaultSetLabel(this.set)} · ${tr('training.woodpecker.cycleMoreMore', { value: active.cycle })}`;
              }
              const summary = this.host.querySelector?.<HTMLElement>('.drill-banner .train-item-more > summary');
              if (summary) summary.setAttribute('aria-label', tr('training.manage.moreActions', { value: setTitle(this.set) }));
            }
          } else if (!this.set) {
            this.home();
          }
        },
      });
    } finally {
      this.resumeClock(wasRunning, id);
    }
  }

  private async deleteSet(id: number): Promise<void> {
    if (!this.deps.source.deleteWoodpecker) return;
    const targetSet = this.sets.find((s) => s.id === id) ?? (this.set?.id === id ? this.set : undefined);
    if (!targetSet) return;
    const wasRunning = this.set?.id === id && this.pauseClock();
    let deleted = false;
    try {
      deleted = await openWarningModal({
        title: tr('training.woodpecker.deleteSet'),
        text: tr('training.woodpecker.deleteSetWarning', { value: setTitle(targetSet) }),
        confirmLabel: tr('training.manage.delete'),
        danger: true,
        onConfirm: async () => {
          await this.deps.source.deleteWoodpecker!(id);
          if (this.disposed) return;
          this.sets = this.sets.filter((item) => item.id !== id);
          if (this.set?.id === id) {
            this.unsaved = undefined;
            this.busy = false;
            this.home();
          } else if (!this.set) {
            this.home();
          }
        },
      });
    } finally {
      if (!deleted) this.resumeClock(wasRunning, id);
    }
  }

  private start(set: WoodpeckerSet): void {
    this.stopPlayback();
    this.solutionPly = null;
    this.deps.coach?.hide();
    this.board?.dispose();
    this.set = set;
    this.puzzle = startPuzzle(set.puzzle);
    // Only the main line can have an unfinished prefix. Accepted alternatives end a puzzle.
    for (let i = 0; i < set.step; i++) this.puzzle = playPuzzleMove(this.puzzle, this.puzzle.solverMoves[i]!);
    this.host.innerHTML = `<section class="practice-play">
      <header class="practice-goal-banner drill-banner"></header>
      <div class="practice-board-layout"><div class="practice-board" aria-label="${tr('training.woodpecker.woodpeckerPuzzle')}"></div>
        <aside class="practice-coach"><p class="practice-kicker">${tr('training.woodpecker.setMore', { value: set.id, value2: target(set) })}</p>
          <p role="status" class="drill-line"></p><div class="training-solution"></div><div class="drill-actions">
          <button class="chip-btn" data-action="hint">${tr('coach.hint')}</button>
          <button class="chip-btn" data-action="grades" aria-pressed="${trainGradesOn()}">${tr('training.grades.toggle')}</button>
          <button class="chip-btn" data-action="reveal">${tr('coach.showSolution')}</button>
          <button class="chip-btn" data-action="pause">${tr('training.woodpecker.saveAmpPause')}</button></div>
          <div data-history>${chart(set)}</div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board')!, (uci) => void this.move(uci));
    this.paintHeader();
    this.paintBoard();
    this.started = performance.now();
    this.timer = setInterval(() => this.tick(), 100);
  }

  private paintHeader(): void {
    const set = this.set;
    if (!set) return;
    const active = set.cycles.at(-1)!;
    const canRename = !!this.deps.source.renameWoodpecker;
    const canDelete = !!this.deps.source.deleteWoodpecker;
    const heading = set.options.name?.trim()
      ? `${escapeHtml(set.options.name.trim())} · ${tr('training.woodpecker.cycleMoreMore', { value: active.cycle })}`
      : tr('training.woodpecker.cycleMoreMore', { value: active.cycle });
    this.host.querySelector<HTMLElement>('.drill-banner')!.innerHTML = `<h2>${heading}</h2>
      <strong>${active.completed}/${set.options.size}</strong>
      <progress aria-label="${tr('training.woodpecker.puzzlesCompleted')}" value="${active.completed}" max="${set.options.size}"></progress>
      <span>${tr('training.woodpecker.accuracy', { value: accuracy(active) })}</span><span role="timer" class="drill-clock">${clock(active.elapsed_ms)}</span>${setMenuHtml(set, canRename, canDelete)}`;
  }

  private tick(): number {
    if (!this.set) return 0;
    const elapsed = Math.round((this.trial?.since ?? performance.now()) - this.started);
    if (!this.disposed) this.host.querySelector<HTMLElement>('[role="timer"]')!.textContent = clock(this.set.cycles.at(-1)!.elapsed_ms + elapsed);
    return elapsed;
  }

  private stop(solved: boolean | null): WoodpeckerProgress {
    clearInterval(this.timer);
    this.timer = undefined;
    this.pausedAt = undefined;
    const progress = this.progress(solved);
    this.trial = null;
    return progress;
  }

  private progress(solved: boolean | null): WoodpeckerProgress {
    const set = this.set!;
    const active = set.cycles.at(-1)!;
    return { set_id: set.id, cycle: active.cycle, slot: active.completed,
      step: this.puzzle!.index, solved, elapsed_ms: set.pending_ms + this.tick() };
  }

  private paintBoard(): void {
    const state = this.puzzle;
    if (!state) return;
    const { trial } = this;
    const active = state.status === 'active' && !this.busy && !trial;
    const pos = trial ? { fen: trial.fen, lastMove: trial.uci } : state.status === 'revealed'
      ? solutionPosition(state, this.solutionPly ?? state.played.length)
      : { fen: state.fen, lastMove: state.lastMove ? state.lastMove.from + state.lastMove.to : null };
    this.board?.update({ fen: pos.fen, orientation: state.orientation === 'white' ? 'w' : 'b',
      interactive: active, dests: active ? legalDests(new Chess(pos.fen)) : new Map(),
      hintArrow: null, lastMove: pos.lastMove,
      hintSquare: active && state.hint ? state.solverMoves[state.index]!.slice(0, 2) : null,
      badge: trial?.cls ? { uci: trial.uci, cls: trial.cls } : null });
    const hint = this.host.querySelector<HTMLButtonElement>('[data-action="hint"]');
    if (hint) hint.disabled = !active || !!state.hint;
    const status = this.host.querySelector<HTMLElement>('[role="status"]');
    if (status && status.textContent !== state.message) status.textContent = state.message;
  }

  /**
   * Grade a wrong move while it stands on the board. A strong one is shown for a moment, taken back,
   * and the puzzle goes on. Returns whether it was. The cycle's clock does not run meanwhile.
   */
  private async takenBack(current: PuzzleSolveState, uci: string): Promise<boolean> {
    const fen = playUci(current.fen, uci)?.chess.fen();
    if (!fen) return false;
    const trial = this.trial = { fen, uci, cls: null as MoveBadge['cls'] | null, since: performance.now() };
    this.paintBoard();
    const cls = await gradeTrainMove(this.deps.source, current.fen, uci);
    if (this.trial !== trial) return true;
    const near = isNearMiss(cls);
    if (near) {
      this.puzzle = nearMiss(current, nearMissMessage(current.fen, uci, cls, this.deps.getSettings?.()));
      trial.cls = cls;
      this.paintBoard();
      await new Promise((resolve) => setTimeout(resolve, NEAR_MISS_MS));
      if (this.trial !== trial) return true;
    }
    this.started += performance.now() - trial.since;
    this.trial = null;
    if (near) this.paintBoard();
    return near;
  }

  private async move(uci: string): Promise<void> {
    if (this.disposed || this.busy || this.trial || this.timer === undefined || !this.puzzle) return;
    const next = playPuzzleMove(this.puzzle, uci);
    if (next.status === 'failed' && await this.takenBack(this.puzzle, uci)) return;
    this.puzzle = next;
    if (this.puzzle.status !== 'active') {
      this.finish(this.puzzle.status === 'solved');
      return;
    }
    this.paintBoard();
    // A close/reload may skip disposal. Persist each unfinished decision as well.
    // Later saves include the entire prefix and reject stale slots or shorter times.
    const current = this.set;
    void this.send(this.progress(null)).catch(() => {
      if (!this.disposed && this.set === current && this.timer !== undefined) {
        this.deps.toast(tr('training.woodpecker.couldNotSaveThisStepThe'));
      }
    });
  }

  /** One save at a time: the store refuses an earlier step that arrives after a later one. */
  private send(progress: WoodpeckerProgress): Promise<WoodpeckerSet> {
    const write = () => this.deps.source.saveWoodpecker!(progress);
    const save = this.lastSave ? this.lastSave.then(write, write) : write();
    this.lastSave = save;
    const done = () => { if (this.lastSave === save) this.lastSave = undefined; };
    void save.then(done, done);
    return save;
  }

  private finish(solved: boolean): void {
    if (!this.puzzle) return;
    this.stopPlayback();
    this.solutionPly = null;
    const progress = this.stop(solved);
    if (!solved) {
      const failed = this.puzzle.status === 'failed';
      this.puzzle = showPuzzleSolution(this.puzzle);
      this.puzzle.message = tr('training.woodpecker.solution', { value: failed ? tr('training.woodpecker.missed') : tr('training.woodpecker.revealed'), value2: this.puzzle.played.map((m) => m.san).join(' ') });
      const run = playSolution(this.puzzle.played.length, (ply) => {
        if (!this.playback?.playing) this.playback = null;
        this.paintSolutionStep(ply);
      });
      this.playback = run.playing ? run : null;
      this.solutionPly = run.ply;
      const solutionEl = this.host.querySelector<HTMLElement>('.training-solution');
      if (solutionEl) solutionEl.innerHTML = solutionLineMarkup(this.puzzle, run.ply, 'data-action');
    }
    const { puzzle, startFen, setupMove } = this.puzzle;
    this.deps.coach?.show({
      key: `puzzle:${puzzle.id}`,
      fen: startFen,
      solution: setupMove ? puzzle.moves.slice(1) : puzzle.moves,
      solved,
      gameId: puzzle.origin?.game_id ?? null,
      ply: puzzle.origin?.ply ?? null,
    });
    void this.save(progress);
  }

  private async save(progress: WoodpeckerProgress): Promise<void> {
    this.busy = true;
    this.unsaved = progress;
    const actions = this.host.querySelector<HTMLElement>('.drill-actions')!;
    if (!this.disposed) {
      this.paintBoard();
      actions.textContent = tr('training.woodpecker.saving');
    }
    try {
      const updated = await this.send(progress);
      if (this.disposed || (progress.solved !== null && this.set?.id !== updated.id)) return;
      this.unsaved = undefined;
      if (!this.sets.some((set) => set.id === updated.id)) return;
      this.sets = this.sets.map((set) => set.id === updated.id ? updated : set);
      this.set = updated;
      if (progress.solved === null) {
        this.home();
        return;
      }
      const complete = updated.cycles.at(-1)!.cycle !== progress.cycle;
      if (complete) {
        const canRename = !!this.deps.source.renameWoodpecker;
        const canDelete = !!this.deps.source.deleteWoodpecker;
        const title = updated.options.name?.trim()
          ? `${escapeHtml(updated.options.name.trim())} · ${tr('training.woodpecker.cycleComplete', { value: progress.cycle })}`
          : tr('training.woodpecker.cycleComplete', { value: progress.cycle });
        this.host.querySelector<HTMLElement>('.practice-kicker')!.textContent = tr('training.woodpecker.setCYCLENEXT', { value: updated.id, value2: progress.cycle + 1 });
        this.host.querySelector<HTMLElement>('.drill-banner')!.innerHTML = `<h2>${title}</h2><strong>${target(updated)}</strong>${setMenuHtml(updated, canRename, canDelete)}`;
        this.host.querySelector<HTMLElement>('[data-history]')!.innerHTML = chart(updated);
      } else this.paintHeader();
      actions.innerHTML = `<button class="btn-primary" data-action="next">${complete ? tr('training.woodpecker.startNextCycle') : tr('training.woodpecker.nextPuzzle')}</button>
        <button class="chip-btn" data-action="back">${tr('training.woodpecker.mySets')}</button>`;
    } catch (error) {
      if (!this.disposed) actions.innerHTML = `<p role="alert">${tr('training.woodpecker.couldNotSave', { value: escapeHtml(String(error)) })}</p>
        <button class="chip-btn" data-action="retry">${tr('training.woodpecker.retrySave')}</button><button class="chip-btn" data-action="refresh">${tr('training.woodpecker.reloadSets')}</button>`;
    } finally {
      this.busy = false;
    }
  }
}
