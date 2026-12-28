import { themeLabel } from '../puzzles/solvePanel';
import { t as tr } from '../../../i18n';
import { Chess } from 'chess.js';
import { legalDests } from '../../../data/chessutil';
import type { WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet } from '../../../data/puzzleTypes';
import { playPuzzleMove, showPuzzleSolution, startPuzzle, type PuzzleSolveState } from '../../../logic/puzzles';
import { takeWoodpeckerRequest } from '../../../logic/trainingToday';
import { escapeHtml } from '../../icons';
import { PracticeBoard } from '../practice/board';
import type { TrainSectionDeps } from '../registry';
import { accuracy, chart, clock, target } from './stats';

const themes = ['fork', 'pin', 'skewer', 'hangingPiece', 'mateIn1', 'mateIn2', 'backRankMate',
  'discoveredAttack', 'deflection', 'trappedPiece', 'sacrifice', 'endgame', 'opening'];

function card(set: WoodpeckerSet): string {
  const active = set.cycles.at(-1)!;
  const { source, size, min_rating, max_rating, themes } = set.options;
  const label = source === 'game' ? tr('training.woodpecker.myMistakes') : `Lichess · ${min_rating ?? 0}–${max_rating ?? '∞'}${themes.length ? ' · ' + themes.map(themeLabel).join(', ') : ''}`;
  return `<article class="practice-panel"><p class="practice-kicker">${tr('training.woodpecker.set', { value: set.id })}</p><h3>${escapeHtml(label)}</h3>
    <p>${tr('training.woodpecker.cycle', { value: active.cycle, value2: active.completed, value3: size, value4: clock(active.elapsed_ms), value5: target(set) })}</p>
    ${chart(set)}
    <div class="drill-actions"><button class="btn-primary" data-action="resume" data-id="${set.id}">
      ${tr('training.woodpecker.cycleMore', { value: active.completed || active.elapsed_ms ? tr('engine.resume') : tr('training.woodpecker.start'), value2: active.cycle })}</button></div></article>`;
}

export function mountWoodpecker(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new WoodpeckerView(host, deps);
  void view.load();
  return () => view.dispose();
}

class WoodpeckerView {
  private sets: WoodpeckerSet[] = [];
  private set!: WoodpeckerSet;
  private puzzle!: PuzzleSolveState;
  private board?: PracticeBoard;
  private timer?: ReturnType<typeof setInterval>;
  private started = 0;
  private busy = false;
  private disposed = false;
  private unsaved?: WoodpeckerProgress;
  private lastSave?: Promise<unknown>;

  constructor(private readonly host: HTMLElement, private readonly deps: TrainSectionDeps) {
    host.addEventListener('click', this.onClick);
    host.addEventListener('change', this.onChange);
    host.addEventListener('submit', this.onSubmit);
  }

  dispose(): void {
    this.disposed = true;
    if (this.timer !== undefined) void this.save(this.stop(null));
    this.board?.dispose();
    this.host.removeEventListener('click', this.onClick);
    this.host.removeEventListener('change', this.onChange);
    this.host.removeEventListener('submit', this.onSubmit);
  }

  async load(): Promise<void> {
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
    this.deps.coach?.hide();
    this.board?.dispose();
    this.board = undefined;
    this.host.innerHTML = `<section class="practice-home drill-home">
      <header class="practice-home-head"><div><p class="practice-kicker">${tr('training.woodpecker.timedREPETITION')}</p><h2>${tr('training.woodpecker.woodpeckerMethod')}</h2>
      <p>${tr('training.woodpecker.repeatTheSamePuzzlesInThe')}</p></div></header>
      ${this.sets.map(card).join('')}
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
    if (!button || this.busy) return;
    switch (button.dataset['action']) {
      case 'reload': void this.load(); break;
      case 'resume': this.start(this.sets.find((s) => s.id === Number(button.dataset['id']))!); break;
      case 'reveal': this.finish(false); break;
      case 'next': this.start(this.set); break;
      case 'pause': void this.save(this.stop(null)); break;
      case 'back': this.home(); break;
      case 'retry': if (this.unsaved) void this.save(this.unsaved); break;
      case 'refresh': this.board?.dispose(); this.board = undefined; void this.load(); break;
    }
  };

  private start(set: WoodpeckerSet): void {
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
          <p role="status" class="drill-line"></p><div class="drill-actions">
          <button class="chip-btn" data-action="reveal">${tr('coach.showSolution')}</button>
          <button class="chip-btn" data-action="pause">${tr('training.woodpecker.saveAmpPause')}</button></div>
          <div data-history>${chart(set)}</div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board')!, (uci) => this.move(uci));
    this.paintHeader();
    this.paintBoard();
    this.started = performance.now();
    this.timer = setInterval(() => this.tick(), 100);
  }

  private paintHeader(): void {
    const active = this.set.cycles.at(-1)!;
    this.host.querySelector<HTMLElement>('.drill-banner')!.innerHTML = `<h2>${tr('training.woodpecker.cycleMoreMore', { value: active.cycle })}</h2>
      <strong>${active.completed}/${this.set.options.size}</strong>
      <progress aria-label="${tr('training.woodpecker.puzzlesCompleted')}" value="${active.completed}" max="${this.set.options.size}"></progress>
      <span>${tr('training.woodpecker.accuracy', { value: accuracy(active) })}</span><span role="timer" class="drill-clock">${clock(active.elapsed_ms)}</span>`;
  }

  private tick(): number {
    const elapsed = Math.round(performance.now() - this.started);
    if (!this.disposed) this.host.querySelector<HTMLElement>('[role="timer"]')!.textContent = clock(this.set.cycles.at(-1)!.elapsed_ms + elapsed);
    return elapsed;
  }

  private stop(solved: boolean | null): WoodpeckerProgress {
    clearInterval(this.timer);
    this.timer = undefined;
    return this.progress(solved);
  }

  private progress(solved: boolean | null): WoodpeckerProgress {
    const active = this.set.cycles.at(-1)!;
    return { set_id: this.set.id, cycle: active.cycle, slot: active.completed,
      step: this.puzzle.index, solved, elapsed_ms: this.set.pending_ms + this.tick() };
  }

  private paintBoard(): void {
    const state = this.puzzle;
    const active = state.status === 'active' && !this.busy;
    this.board?.update({ fen: state.fen, orientation: state.orientation === 'white' ? 'w' : 'b',
      interactive: active, dests: active ? legalDests(new Chess(state.fen)) : new Map(),
      hintArrow: null, lastMove: state.lastMove ? state.lastMove.from + state.lastMove.to : null });
    this.host.querySelector<HTMLElement>('[role="status"]')!.textContent = state.message;
  }

  private move(uci: string): void {
    if (this.disposed || this.busy || this.timer === undefined) return;
    this.puzzle = playPuzzleMove(this.puzzle, uci);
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
    const progress = this.stop(solved);
    if (!solved) {
      const failed = this.puzzle.status === 'failed';
      this.puzzle = showPuzzleSolution(this.puzzle);
      this.puzzle.message = tr('training.woodpecker.solution', { value: failed ? tr('training.woodpecker.missed') : tr('training.woodpecker.revealed'), value2: this.puzzle.played.map((m) => m.san).join(' ') });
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
      if (this.disposed) return;
      this.unsaved = undefined;
      this.sets = this.sets.map((set) => set.id === updated.id ? updated : set);
      this.set = updated;
      if (progress.solved === null) {
        this.home();
        return;
      }
      const complete = updated.cycles.at(-1)!.cycle !== progress.cycle;
      if (complete) {
        this.host.querySelector<HTMLElement>('.practice-kicker')!.textContent = tr('training.woodpecker.setCYCLENEXT', { value: updated.id, value2: progress.cycle + 1 });
        this.host.querySelector<HTMLElement>('.drill-banner')!.innerHTML = `<h2>${tr('training.woodpecker.cycleComplete', { value: progress.cycle })}</h2><strong>${target(updated)}</strong>`;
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
