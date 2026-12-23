import { t as tr, tn } from '../../../i18n';
import { Chess } from 'chess.js';
import { legalDests, playUci } from '../../../data/chessutil';
import { PracticeSession } from '../../../logic/practice';
import { playPuzzleMove, showPuzzleSolution, startPuzzle, type PuzzleSolveState } from '../../../logic/puzzles';
import { planCause, planToday, requestWoodpecker, takeTodayFocus, type TrainingExercise, type TrainingFocus } from '../../../logic/trainingToday';
import { escapeHtml } from '../../icons';
import { trainIcon } from '../icon';
import { PracticeBoard } from '../practice/board';
import { registerTrainSection, type TrainSectionDeps } from '../registry';
import './today.css';

function exerciseTitle(exercise: TrainingExercise): string {
  switch (exercise.kind) {
    case 'repertoire': return exercise.repertoire.name;
    case 'puzzle': return tr('training.today.mistakePuzzle');
    case 'lesson': return exercise.lesson.title;
    case 'position': return exercise.title;
  }
}

function mountToday(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new TodayView(host, deps);
  void view.load();
  return () => view.dispose();
}

class TodayView {
  private focus = takeTodayFocus();
  private plan: { exercises: TrainingExercise[] } | undefined;
  private board: PracticeBoard | undefined;
  private puzzle: PuzzleSolveState | undefined;
  private practice: PracticeSession | undefined;
  private chess: Chess | undefined;
  private index = 0;
  private finished = false;
  private busy = false;
  private disposed = false;
  private feedback = '';
  private attempted = false;
  private completed = 0;

  constructor(private readonly host: HTMLElement, private readonly deps: TrainSectionDeps) {
    host.addEventListener('click', this.onClick);
  }

  dispose(): void {
    this.disposed = true;
    this.board?.dispose();
    this.host.removeEventListener('click', this.onClick);
  }

  private onClick = (event: Event): void => {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-today-action]');
    if (!button || this.busy) return;
    switch (button.dataset['todayAction']) {
      case 'woodpecker':
        requestWoodpecker(Number(button.dataset['set']));
        this.deps.go({ name: 'train', section: 'woodpecker' });
        break;
      case 'start': void this.startExercise(); break;
      case 'next':
        if (this.attempted) this.completed++;
        this.index++;
        void this.startExercise();
        break;
      case 'finish': void this.run(() => this.finishPractice()); break;
      case 'reveal': void this.run(() => this.revealPuzzle()); break;
      case 'reload':
        this.focus = undefined;
        void this.load();
        break;
      // Keeps the focus: a failed cause session must not turn into ordinary training.
      // The pressed button is gone, so keyboard focus moves to the session heading.
      case 'retry': void this.load().then(() => this.host.querySelector<HTMLElement>('h2')?.focus?.()); break;
    }
  };

  async load(): Promise<void> {
    this.host.innerHTML = `<section class="training-today" aria-busy="true"><h2>${tr('training.today.today')}</h2><p>${tr('training.today.loadingTraining')}</p></section>`;
    this.plan = undefined;
    this.index = 0;
    this.completed = 0;
    this.finished = false;
    if (this.focus?.cause !== undefined) return this.loadCause(this.focus);
    try {
      const plan = await planToday(this.deps.source, this.focus);
      if (this.disposed) return;
      this.plan = plan;
      this.host.innerHTML = `<section class="training-today"><header><h2>${this.focus ? escapeHtml(this.focus.title) : tr('training.today.today')}</h2>
        ${this.focus && !plan.focusMatched ? `<p>${tr('training.today.thereAreNoPlayableExamplesFor')}</p>` : ''}
        </header><dl class="training-counts">
        <div><dt>${tr('training.today.repertoireMovesDue')}</dt><dd>${plan.reviewCount}</dd></div>
        <div><dt>${tr('training.today.mistakePuzzlesReady')}</dt><dd>${plan.puzzleCount === 1000 ? '1,000+' : plan.puzzleCount}</dd></div>
        <div><dt>${tr('training.today.endgameLessonsToComplete')}</dt><dd>${plan.lessonCount}</dd></div>
        </dl>
        ${plan.shieldDue || plan.woodpeckerDue.length ? `<section class="practice-panel"><h3>${tr('training.today.dailyDrills')}</h3><div class="drill-actions">
          ${plan.shieldDue ? `<a class="chip-btn" href="#/train/blunder-shield">${tr('training.today.blunderShieldChooseTheSafeMove')}</a>` : ''}
          ${plan.woodpeckerDue.map((set) => {
            const cycle = set.cycles.at(-1)!;
            return `<button class="chip-btn" data-today-action="woodpecker" data-set="${set.id}">${tr('training.today.woodpeckerCycle', { value: set.id, value2: cycle.cycle, value3: cycle.completed, value4: set.options.size })}</button>`;
          }).join('')}
        </div></section>` : ''}
        ${plan.exercises.length ? `<button class="btn-primary" data-today-action="start">${tn('training.today.start', plan.exercises.length)}</button>` : `<p>${tr('training.today.newRepertoireReviewsAndMistakePuzzles')}</p>`}
        <p><a href="#/train/practice">${tr('training.today.manageRepertoireAndLessons')}</a> · <a href="#/train/puzzles">${tr('training.today.findPuzzlesFromYourMistakes')}</a></p></section>`;
    } catch (error) {
      if (this.disposed) return;
      this.host.innerHTML = `<section class="training-today" role="alert"><h2>${tr('training.today.todayCouldNotLoad')}</h2><p>${escapeHtml(String(error))}</p><button class="chip-btn" data-today-action="reload">${tr('insights.tryAgain')}</button></section>`;
    }
  }

  private async loadCause(focus: TrainingFocus): Promise<void> {
    const header = `<header><h2 tabindex="-1">${escapeHtml(focus.title)}</h2></header>`;
    const exits = `<div class="training-actions"><button class="chip-btn" data-today-action="reload">${tr('training.today.backToToday')}</button><a class="chip-btn" href="#/insights">${tr('nav.insights')}</a></div>`;
    try {
      const drill = await planCause(this.deps.source, focus);
      if (this.disposed) return;
      this.plan = drill ?? undefined;
      if (!drill) {
        this.host.innerHTML = `<section class="training-today">${header}<p role="status">${tr('training.today.causeUnsupported')}</p>${exits}</section>`;
        return;
      }
      const missing = drill.unavailable > 0
        ? `<p>${tn('training.today.causeUnavailable', drill.games, { value: drill.unavailable })}</p>` : '';
      const body = drill.exercises.length
        ? `<p>${tn('training.today.causeReady', drill.exercises.length)}</p>${missing}<button class="btn-primary" data-today-action="start">${tn('training.today.start', drill.exercises.length)}</button>`
        : `<p role="status">${tr('training.today.causeEmpty')}</p><p>${tr('training.today.causeEmptyHint')}</p>${missing}`;
      this.host.innerHTML = `<section class="training-today">${header}${body}${exits}</section>`;
    } catch (error) {
      if (this.disposed) return;
      this.host.innerHTML = `<section class="training-today" role="alert">${header}<h3>${tr('training.today.todayCouldNotLoad')}</h3><p>${escapeHtml(String(error))}</p><button class="chip-btn" data-today-action="retry">${tr('insights.tryAgain')}</button>${exits}</section>`;
    }
  }

  private get exercise(): TrainingExercise | undefined {
    return this.plan?.exercises[this.index];
  }

  private async startExercise(): Promise<void> {
    this.board?.dispose();
    this.board = undefined;
    this.puzzle = undefined;
    this.practice = undefined;
    this.chess = undefined;
    this.feedback = '';
    this.attempted = false;
    const exercise = this.exercise;
    if (!exercise) {
      this.finished = true;
      this.host.innerHTML = `<section class="training-today"><h2>${tr('training.today.sessionComplete')}</h2><p>${tr('training.today.attemptedOfExercises', { value: this.completed, value2: this.index })}</p><button class="btn-primary" data-today-action="reload">${tr('training.today.backToToday')}</button></section>`;
      return;
    }
    this.host.innerHTML = `<section class="practice-play training-today"><header><p>${tr('training.today.exerciseOf', { value: this.index + 1, value2: this.plan?.exercises.length ?? 0 })}</p><h2>${escapeHtml(exerciseTitle(exercise))}</h2></header>
      <div class="practice-board-layout"><div class="practice-board" aria-label="${tr('training.today.trainingChessboard')}"></div>
        <aside class="practice-coach"><p class="training-instruction"></p><p class="training-feedback" role="status"></p><div class="training-actions"></div></aside></div></section>`;
    await this.run(async () => {
      switch (exercise.kind) {
        case 'repertoire':
          this.chess = new Chess(exercise.reviews[0]!.fen);
          this.feedback = tr('training.today.playAPreparedMoveFromThis');
          break;
        case 'puzzle':
          this.puzzle = startPuzzle(exercise.puzzle);
          this.chess = new Chess(this.puzzle.fen);
          this.feedback = this.puzzle.message;
          break;
        case 'position':
        case 'lesson':
          this.practice = new PracticeSession(this.deps.source, exercise.kind === 'lesson'
            ? { lesson: exercise.lesson, exact: true }
            : { fen: exercise.fen, userColor: exercise.color, rating: 1200 });
          await this.practice.start();
          if (this.practice.awaitingOpponent && !this.disposed) await this.practice.respond();
          this.feedback = this.practice.feedback;
          break;
      }
      if (this.disposed) return;
      this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board')!, (uci) =>
        void this.run(() => this.move(uci)));
    });
  }

  private async run(task: () => Promise<void>): Promise<void> {
    if (this.busy || this.disposed || this.finished) return;
    this.busy = true;
    this.paint();
    try {
      await task();
    } catch (error) {
      this.feedback = error instanceof Error ? error.message : String(error);
    } finally {
      this.busy = false;
      this.paint();
    }
  }

  private async move(uci: string): Promise<void> {
    const exercise = this.exercise;
    if (!exercise || this.attempted) return;
    if (exercise.kind === 'repertoire' && this.chess) {
      const move = playUci(this.chess.fen(), uci);
      if (!move) return;
      const match = exercise.reviews.find((item) => item.uci === uci);
      const review = match ?? exercise.reviews[0]!;
      await this.deps.source.practiceReviewMove(exercise.repertoire.id, review.fen, review.uci, !!match);
      const answer = playUci(review.fen, review.uci);
      this.chess = (match ? move : answer)?.chess ?? this.chess;
      this.feedback = match ? tr('training.today.correctYourNextReviewHasBeen') : tr('training.today.thePreparedMoveWasItHas', { value: answer?.move.san ?? review.uci });
      this.attempted = true;
    } else if (this.puzzle) {
      const next = playPuzzleMove(this.puzzle, uci);
      if (next.status !== 'active') {
        await this.deps.source.recordPuzzleAttempt(next.puzzle.id, next.status === 'solved', 'today');
        this.attempted = true;
      }
      this.puzzle = next;
      this.chess = new Chess(next.fen);
      this.feedback = next.message;
    } else if (this.practice) {
      await this.practice.play(uci);
      if (this.practice.awaitingOpponent && !this.disposed) await this.practice.respond();
      this.feedback = this.practice.feedback;
      if (this.practice.isGameOver && !this.disposed) await this.finishPractice();
    }
  }

  private async finishPractice(): Promise<void> {
    if (!this.practice) return;
    await this.practice.finish();
    this.feedback = this.practice.feedback;
    this.attempted = true;
  }

  private async revealPuzzle(): Promise<void> {
    if (!this.puzzle || this.puzzle.status === 'solved' || this.puzzle.status === 'revealed') return;
    const next = showPuzzleSolution(this.puzzle);
    if (!this.attempted) await this.deps.source.recordPuzzleAttempt(next.puzzle.id, false, 'today');
    this.puzzle = next;
    this.chess = new Chess(next.fen);
    this.feedback = next.message;
    this.attempted = true;
  }

  private paint(): void {
    if (this.disposed) return;
    const exercise = this.exercise;
    const feedback = this.host.querySelector<HTMLElement>('.training-feedback');
    const actions = this.host.querySelector<HTMLElement>('.training-actions');
    const instruction = this.host.querySelector<HTMLElement>('.training-instruction');
    if (!exercise || !feedback || !actions || !instruction) return;
    feedback.textContent = this.feedback;
    const { practice, chess, puzzle } = this;
    if (practice) {
      instruction.textContent = practice.lesson
        ? `${practice.lesson.success_check} ${practice.lesson.lesson}`
        : tr('training.today.playOutThisPositionAgainstThe');
      this.board?.update({ fen: practice.fen, orientation: practice.orientation,
        interactive: !this.busy && !this.attempted && !practice.awaitingOpponent && !practice.isGameOver,
        dests: practice.dests, hintArrow: practice.hintArrow, lastMove: practice.lastMove });
    } else if (chess) {
      const orientation = exercise.kind === 'repertoire' ? exercise.repertoire.color
        : puzzle?.orientation === 'black' ? 'b' : 'w';
      this.board?.update({ fen: chess.fen(), orientation, interactive: !this.busy && !this.attempted,
        dests: legalDests(chess), hintArrow: null, lastMove: puzzle?.lastMove ? puzzle.lastMove.from + puzzle.lastMove.to : null });
    }
    const disabled = this.busy ? ' disabled' : '';
    actions.innerHTML = `${practice && !this.attempted && practice.moves.length ? `<button class="chip-btn" data-today-action="finish"${disabled}>${tr('training.today.finishAmpReview')}</button>` : ''}
      ${puzzle && (puzzle.status === 'active' || puzzle.status === 'failed') ? `<button class="chip-btn" data-today-action="reveal"${disabled}>${tr('coach.showSolution')}</button>` : ''}
      <button class="${this.attempted ? 'btn-primary' : 'chip-btn'}" data-today-action="next"${disabled}>${this.attempted ? tr('coach.continue') : tr('training.today.skipExercise')}</button>`;
  }
}

registerTrainSection({ id: 'today', get label() { return tr('training.today.today'); }, icon: trainIcon, mount: mountToday });
