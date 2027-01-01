import { localizeError } from '../../../i18n/errors';
import { comboLabel } from '../../../logic/puzzleFeedback';
import { puzzleSoundsOn, puzzleTone, togglePuzzleSounds } from '../../../logic/sounds';
import { gradeTrainMove, isNearMiss, NEAR_MISS_MS, nearMissMessage, toggleTrainGrades, trainGradesOn, type MoveBadge } from '../../../logic/trainGrades';
import { ratedIn, ratedLabel, ratedSwitch, toggleRated } from '../../../logic/puzzleRated';
import { themeLabel } from '../puzzles/solvePanel';
import { playSolution, solutionLineMarkup, solutionPosition, updateSolutionLine, type SolutionPlayback } from '../puzzles/solutionPlayback';
import type { ThemeSolveRate } from '../../../data/puzzleTypes';
import { formatDayMonth, formatPercentValue, t as tr, tn } from '../../../i18n';
import { findingText } from '../../../i18n/findings';
import { Chess } from 'chess.js';
import { legalDests, playUci } from '../../../data/chessutil';
import { PracticeSession } from '../../../logic/practice';
import { coachHint, SessionReactions, sessionClosing, sessionOpening, toggleTrainingCoach, trainingCoachOn, trainingVoice, type SessionFacts, type TrainingEvent } from '../../../logic/puzzleCoach';
import { nearMiss, parsePuzzleInput, pieceHint, retryDecision, retryPuzzle, playPuzzleMove, showPuzzleSolution, startPuzzle, withGrade, type PuzzleSolveState } from '../../../logic/puzzles';
import { causeFacts, planCause, planToday, requestWoodpecker, takeTodayFocus, teachesTheme, type TrainingExercise, type TrainingFocus } from '../../../logic/trainingToday';
import { escapeHtml } from '../../icons';
import { trainIcon } from '../icon';
import { lessonText } from '../practice/lessonText';
import { PracticeBoard } from '../practice/board';
import { registerTrainSection, type TrainSectionDeps } from '../registry';
import './today.css';

function exerciseTitle(exercise: TrainingExercise): string {
  switch (exercise.kind) {
    case 'repertoire': return exercise.repertoire.name;
    case 'puzzle': return exercise.puzzle.origin ? tr('training.today.mistakePuzzle') : tr('training.puzzles.puzzles');
    case 'lesson': return lessonText(exercise.lesson).title || tr('training.today.kind.lesson');
    case 'position': return exercise.title;
  }
}

function reason(item: TrainingExercise): string {
  return tr(`training.today.kind.${item.kind === 'puzzle' ? item.reason ?? 'game' : item.kind}`);
}

function sessionRoute(exercises: TrainingExercise[]): string {
  const groups = new Map<string, number>();
  for (const item of exercises) {
    const title = item.kind === 'puzzle' ? reason(item) : exerciseTitle(item);
    groups.set(title, (groups.get(title) ?? 0) + 1);
  }
  return [...groups].map(([title, count]) =>
    `<li><strong>× ${count}</strong><span>${escapeHtml(title)}</span></li>`).join('');
}

function themeNames(themes: readonly string[]): string {
  return themes.filter(teachesTheme).slice(0, 2).map(themeLabel).join(' · ');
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
  /** A move on the board that is being graded, or is about to be taken back. */
  private trial: { fen: string; uci: string; cls: MoveBadge['cls'] | null } | null = null;
  /** The piece a repertoire hint points at. */
  private hintSquare: string | null = null;
  private attempted = false;
  private completed = 0;
  private recorded = false;
  /** Whether this session's puzzles count for the rating. Fixed when it starts. */
  private rated = false;
  private streak = 0;
  private solved = 0;
  private rates: ThemeSolveRate[] = [];
  private changes = new Map<string, { attempts: number; solved: number }>();
  private returns: { title: string; due: number }[] = [];
  private facts: SessionFacts | undefined;
  private reactions = new SessionReactions();
  private coachLine = '';
  /** When the current exercise is due again. */
  private due: number | null = null;
  /** Exercises that were answered right or wrong, right on the first try, and due ones still known. */
  private tally = { answered: 0, right: 0, kept: 0 };
  /** The prepared move of an answered repertoire position. */
  private answer = '';
  private solvedReview = false;
  /** A puzzle solved already is being played again for fun: nothing more to say about it. */
  private replaying = false;
  private learned: string[] = [];
  private playback: SolutionPlayback | null = null;
  private solutionPly: number | null = null;
  private readonly listeners = new AbortController();

  constructor(private readonly host: HTMLElement, private readonly deps: TrainSectionDeps) {
    const signal = this.listeners.signal;
    host.addEventListener('submit', this.onSubmit, { signal });
    host.addEventListener('click', this.onClick, { signal });
    if (typeof document !== 'undefined') document.addEventListener('keydown', this.onKey, { signal });
  }

  dispose(): void {
    this.disposed = true;
    this.stopPlayback();
    this.listeners.abort();
    this.board?.dispose();
  }

  private stopPlayback(): void {
    this.playback?.stop();
    this.playback = null;
  }

  private paintSolutionStep(ply: number): void {
    const puzzle = this.puzzle;
    if (this.disposed || !puzzle || puzzle.status !== 'revealed') return;
    const clamped = Math.max(0, Math.min(puzzle.played.length, ply));
    this.solutionPly = clamped;
    const pos = solutionPosition(puzzle, clamped);
    this.chess = new Chess(pos.fen);
    this.board?.update({
      fen: pos.fen,
      orientation: puzzle.orientation === 'black' ? 'b' : 'w',
      interactive: false,
      arrows: [],
      dests: new Map(),
      hintArrow: null,
      lastMove: pos.lastMove,
    });
    updateSolutionLine(this.host.querySelector('.training-solution'), clamped, puzzle.played.length);
  }

  private startPlayback(): void {
    this.stopPlayback();
    const puzzle = this.puzzle;
    if (!puzzle || puzzle.status !== 'revealed') return;
    const run = playSolution(puzzle.played.length, (ply) => {
      if (!this.playback?.playing) this.playback = null;
      this.paintSolutionStep(ply);
    });
    this.playback = run.playing ? run : null;
    this.solutionPly = run.ply;
    this.chess = new Chess(solutionPosition(puzzle, run.ply).fen);
  }

  private stepTo(ply: number): void {
    if (this.disposed || !this.puzzle || this.puzzle.status !== 'revealed' || !Number.isInteger(ply)) return;
    this.stopPlayback();
    this.paintSolutionStep(ply);
  }

  private onKey = (event: KeyboardEvent): void => {
    if (this.disposed || !this.puzzle || this.puzzle.status !== 'revealed') return;
    const target = event.target as HTMLElement | null;
    if (target?.matches?.('input, textarea, select') || target?.isContentEditable || target?.closest?.('[role="dialog"], dialog[open]') || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.defaultPrevented || event.repeat || event.isComposing) return;
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    const current = this.solutionPly ?? this.puzzle.played.length;
    this.stepTo(current + (event.key === 'ArrowLeft' ? -1 : 1));
    event.preventDefault();
  };

  private onSubmit = (event: Event): void => {
    event.preventDefault();
    const fen = this.practice?.fen ?? this.chess?.fen();
    if (!fen || this.busy || this.attempted) return;
    const input = this.host.querySelector<HTMLInputElement>('.puzzle-entry input');
    const uci = parsePuzzleInput(fen, input?.value ?? '');
    if (uci) void this.run(() => this.move(uci)).then(() => this.focusMove());
    else {
      this.feedback = tr('training.puzzles.thatIsNotALegalMove');
      this.paint();
      this.focusMove();
    }
  };

  private focusMove(): void {
    if (!this.disposed) this.host.querySelector<HTMLElement>('.puzzle-entry input, [data-today-action="again"], [data-today-action="next"]')?.focus?.();
  }

  private onClick = (event: Event): void => {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-today-action]');
    if (!button) return;
    if (button.dataset['todayAction'] === 'step') {
      this.stepTo(Number(button.dataset['ply']));
      return;
    }
    if (this.busy) return;
    switch (button.dataset['todayAction']) {
      case 'woodpecker':
        this.stopPlayback();
        requestWoodpecker(Number(button.dataset['set']));
        this.deps.go({ name: 'train', section: 'woodpecker' });
        break;
      case 'coach':
        toggleTrainingCoach();
        button.setAttribute('aria-pressed', String(trainingCoachOn()));
        this.paintOpening();
        break;
      case 'sounds':
        togglePuzzleSounds();
        button.setAttribute('aria-pressed', String(puzzleSoundsOn()));
        break;
      case 'again':
        if (this.puzzle?.status === 'failed') {
          this.puzzle = retryDecision(this.puzzle);
          this.chess = new Chess(this.puzzle.fen);
          this.feedback = this.puzzle.message;
          this.attempted = false;
          this.coachLine = '';
          this.paint();
          this.focusMove();
        }
        break;
      case 'grades':
        toggleTrainGrades();
        button.setAttribute('aria-pressed', String(trainGradesOn()));
        break;
      case 'hint': void this.run(() => this.hint()).then(() => this.focusMove()); break;
      case 'rated':
        toggleRated('today');
        button.setAttribute('aria-checked', String(ratedIn('today')));
        break;
      case 'start':
        this.rated = ratedIn('today');
        void this.startExercise();
        break;
      case 'next':
        if (this.attempted || this.recorded) this.completed++;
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
    this.stopPlayback();
    this.solutionPly = null;
    this.host.innerHTML = `<section class="training-today" aria-busy="true"><h2>${tr('training.today.today')}</h2><p>${tr('training.today.loadingTraining')}</p></section>`;
    this.plan = undefined;
    this.index = 0;
    this.completed = this.solved = this.streak = 0;
    this.changes.clear();
    this.returns = [];
    this.learned = [];
    this.rates = [];
    this.finished = false;
    this.facts = undefined;
    this.reactions = new SessionReactions();
    this.tally = { answered: 0, right: 0, kept: 0 };
    this.deps.coach?.hide();
    if (this.focus?.cause !== undefined) return this.loadCause(this.focus);
    try {
      const plan = await planToday(this.deps.source, this.focus);
      if (this.disposed) return;
      this.plan = plan;
      this.rates = plan.rates;
      this.streak = plan.streak;
      this.facts = plan.exercises.length ? plan.coach : undefined;
      this.host.innerHTML = `<section class="training-today">
        <header class="practice-home-head"><div><p class="practice-kicker">${tr('training.today.today')}</p>
        <h2 tabindex="-1">${this.focus ? escapeHtml(findingText(this.focus.title)) : tr('training.today.dailyMix')}</h2>
        <p>${tr('training.today.dailyMixTime')}</p>
        ${this.focus && !plan.focusMatched ? `<p>${tr('training.today.thereAreNoPlayableExamplesFor')}</p>` : ''}
        </div><div class="drill-actions">
        ${plan.exercises.length ? `<button class="btn-primary" data-today-action="start">${tn('training.today.start', plan.exercises.length)}</button>` : `<p>${tr('training.today.newRepertoireReviewsAndMistakePuzzles')}</p>`}
        </div></header>
        ${this.coachHtml()}
        <div class="today-grid">
        <section class="practice-panel"><h3>${tr('training.today.inThisSession')}</h3>
        <ol class="today-route">${sessionRoute(plan.exercises)}</ol>
        <div class="drill-actions"><strong>${comboLabel(this.streak)}</strong>
        <button class="chip-btn" data-today-action="sounds" aria-pressed="${puzzleSoundsOn()}">${tr('training.puzzles.sounds')}</button>
        <button class="chip-btn" data-today-action="grades" aria-pressed="${trainGradesOn()}">${tr('training.grades.toggle')}</button>
        <button class="chip-btn" data-today-action="coach" aria-pressed="${trainingCoachOn()}">${tr('todayCoach.toggle')}</button>
        ${this.ratedChoice(plan.exercises)}</div>
        </section><div>
        <dl class="training-counts practice-panel">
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
        <div class="drill-actions"><a class="chip-btn" href="#/train/practice">${tr('training.today.manageRepertoireAndLessons')}</a>
        <a class="chip-btn" href="#/train/puzzles">${tr('training.today.findPuzzlesFromYourMistakes')}</a></div>
        </div></div></section>`;
      this.paintOpening();
    } catch (error) {
      if (this.disposed) return;
      this.host.innerHTML = `<section class="training-today" role="alert"><h2>${tr('training.today.todayCouldNotLoad')}</h2><p>${escapeHtml(localizeError(error))}</p><button class="chip-btn" data-today-action="reload">${tr('insights.tryAgain')}</button></section>`;
    }
  }

  private async loadCause(focus: TrainingFocus): Promise<void> {
    const header = `<header><h2 tabindex="-1">${escapeHtml(findingText(focus.title))}</h2></header>`;
    const exits = `<div class="training-actions"><button class="chip-btn" data-today-action="reload">${tr('training.today.backToToday')}</button><a class="chip-btn" href="#/insights">${tr('nav.insights')}</a></div>`;
    try {
      const [drill, rates] = await Promise.all([
        planCause(this.deps.source, focus),
        this.deps.source.puzzleThemeRates?.().catch(() => []) ?? [],
      ]);
      if (this.disposed) return;
      this.rates = rates;
      this.plan = drill ?? undefined;
      if (!drill) {
        this.host.innerHTML = `<section class="training-today">${header}<p role="status">${tr('training.today.causeUnsupported')}</p>${exits}</section>`;
        return;
      }
      const missing = drill.unavailable > 0
        ? `<p>${tn('training.today.causeUnavailable', drill.games, { value: drill.unavailable })}</p>` : '';
      const body = drill.exercises.length
        ? `<p>${tn('training.today.causeReady', drill.exercises.length)}</p>${missing}${this.coachHtml()}<div class="drill-actions">${this.ratedChoice(drill.exercises)}</div><button class="btn-primary" data-today-action="start">${tn('training.today.start', drill.exercises.length)}</button>`
        : `<p role="status">${tr('training.today.causeEmpty')}</p><p>${tr('training.today.causeEmptyHint')}</p>${missing}`;
      this.host.innerHTML = `<section class="training-today">${header}${body}${exits}</section>`;
      if (drill.exercises.length) {
        this.facts = causeFacts(drill.exercises);
        this.paintOpening();
      }
    } catch (error) {
      if (this.disposed) return;
      this.host.innerHTML = `<section class="training-today" role="alert">${header}<h3>${tr('training.today.todayCouldNotLoad')}</h3><p>${escapeHtml(localizeError(error))}</p><button class="chip-btn" data-today-action="retry">${tr('insights.tryAgain')}</button>${exits}</section>`;
    }
  }

  /** The Rated switch of a session that has puzzles in it. */
  private ratedChoice(exercises: TrainingExercise[]): string {
    return exercises.some(item => item.kind === 'puzzle') ? ratedSwitch(ratedIn('today'), 'data-today-action="rated"') : '';
  }

  private get exercise(): TrainingExercise | undefined {
    return this.plan?.exercises[this.index];
  }

  private schedule(title: string, due: number | null): void {
    this.due = due ?? null;
    if (due) this.returns.push({ title, due });
  }

  private get voice() {
    return trainingVoice(this.deps.getSettings?.());
  }

  /** Empty and hidden until the coach has something to say. */
  private coachHtml(): string {
    const avatar = this.deps.getSettings?.().coach_avatar ? '<span class="coach-avatar" aria-hidden="true"></span>' : '';
    return `<div class="today-coach" hidden>${avatar}<div><strong>${tr('settings.coach')}</strong><p role="status"></p></div></div>`;
  }

  private paintCoach(): void {
    const card = this.host.querySelector<HTMLElement>('.today-coach');
    const text = this.host.querySelector<HTMLElement>('.today-coach p');
    if (!card || !text) return;
    const line = trainingCoachOn() ? this.coachLine : '';
    card.hidden = !line;
    // Only a new line is written, so a screen reader hears each one once.
    if (text.textContent !== line) text.textContent = line;
  }

  private paintOpening(): void {
    this.coachLine = this.facts ? sessionOpening(this.facts, this.voice, themeLabel) : '';
    this.paintCoach();
  }

  private react(event: TrainingEvent): void {
    if (this.replaying) return;
    // A phase of the game says where the puzzle comes from, not what to look for.
    const idea = themeNames((this.puzzle?.puzzle.themes ?? []).filter(theme => theme !== 'opening' && !/endgame$/i.test(theme)));
    this.coachLine = this.reactions.next(event, this.voice, idea, this.due);
  }

  /** One exercise with a right and a wrong answer, counted once. */
  private count(right: boolean, due: boolean): void {
    this.tally.answered++;
    if (!right) return;
    this.tally.right++;
    if (due) this.tally.kept++;
  }

  private async record(state: PuzzleSolveState): Promise<void> {
    if (this.recorded) return;
    const solved = state.status === 'solved';
    const result = await this.deps.source.recordPuzzleAttempt(state.puzzle.id, solved, 'today', this.rated);
    if (this.disposed) return;
    this.recorded = true;
    puzzleTone(solved);
    this.streak = solved ? this.streak + 1 : 0;
    if (solved) this.solved++;
    this.count(solved, this.exercise?.kind === 'puzzle' && this.exercise.reason === 'due');
    for (const theme of state.puzzle.themes.filter(teachesTheme)) {
      const row = this.changes.get(theme) ?? { attempts: 0, solved: 0 };
      row.attempts++;
      if (solved) row.solved++;
      this.changes.set(theme, row);
    }
    const label = themeNames(state.puzzle.themes) || exerciseTitle(this.exercise!);
    this.schedule(label, result.due_at);
  }

  /** Every theme of the session, with its solve rate before and after in percent. */
  private themeChanges() {
    return [...this.changes].map(([theme, delta]) => {
      const previous = this.rates.find(row => row.theme === theme);
      return {
        theme, delta,
        before: previous ? Math.round(previous.rate * 100) : null,
        after: Math.round(100 * ((previous?.solved ?? 0) + delta.solved) / ((previous?.attempts ?? 0) + delta.attempts)),
      };
    });
  }

  private closing(): string {
    const improved = this.themeChanges()
      .flatMap(({ theme, before, after }) => before !== null && after > before ? [{ theme, before, after }] : [])
      .sort((a, b) => (b.after - b.before) - (a.after - a.before))[0];
    return sessionClosing({
      exercises: this.index, attempted: this.completed, ...this.tally,
      returns: this.returns.map(item => item.due), ...(improved ? { improved } : {}),
    }, this.voice, themeLabel);
  }

  private recap(): string {
    const card = (title: string, rows: string[]) => rows.length
      ? `<section class="practice-panel"><h3>${title}</h3><ul>${rows.map(row => `<li>${row}</li>`).join('')}</ul></section>` : '';
    const row = (label: string, value: string) => `<span>${escapeHtml(label)}</span><strong>${escapeHtml(value)}</strong>`;
    return `<div class="today-recap">
      ${card(tr('todayCoach.result'), [
        escapeHtml(tr('training.today.attemptedOfExercises', { value: this.completed, value2: this.index })),
        escapeHtml(tr('training.today.solvedFirstTry', { value: this.solved })),
      ])}
      ${card(tr('todayCoach.practised'), this.learned.map(item => escapeHtml(item)))}
      ${card(tr('training.today.themeAccuracy'), this.themeChanges().map(({ theme, delta, before, after }) =>
        row(themeLabel(theme), `${before === null ? tr('training.today.firstAttempt') : formatPercentValue(before)} → ${formatPercentValue(after)} (${delta.solved}/${delta.attempts})`)))}
      ${card(tr('training.today.scheduledReviews'), [...this.returns].sort((a, b) => a.due - b.due)
        .map(({ title, due }) => row(title, formatDayMonth(due))))}
    </div>`;
  }

  private async startExercise(): Promise<void> {
    this.stopPlayback();
    this.solutionPly = null;
    this.board?.dispose();
    this.board = undefined;
    this.puzzle = undefined;
    this.practice = undefined;
    this.chess = undefined;
    this.recorded = false;
    this.feedback = '';
    this.attempted = false;
    this.trial = null;
    this.hintSquare = null;
    this.coachLine = '';
    this.due = null;
    this.answer = '';
    this.replaying = false;
    this.deps.coach?.hide();
    const exercise = this.exercise;
    if (!exercise) {
      this.finished = true;
      this.host.innerHTML = `<section class="training-today"><header class="practice-home-head"><div><p class="practice-kicker">${tr('training.today.today')}</p>
        <h2 tabindex="-1">${tr('training.today.sessionComplete')}</h2></div>
        <div class="drill-actions"><button class="btn-primary" data-today-action="reload">${tr('training.today.backToToday')}</button></div></header>
        ${this.coachHtml()}${this.recap()}</section>`;
      this.coachLine = this.closing();
      this.paintCoach();
      this.host.querySelector<HTMLElement>('h2')?.focus?.();
      return;
    }
    this.host.innerHTML = `<section class="practice-play training-today"><header class="practice-goal-banner drill-banner"><p>${tr('training.today.exerciseOf', { value: this.index + 1, value2: this.plan?.exercises.length ?? 0 })}${exercise.kind === 'puzzle' ? ` · ${ratedLabel(this.rated)}` : ''}</p><progress aria-label="${tr('training.today.inThisSession')}" value="${this.index}" max="${this.plan!.exercises.length}"></progress><h2 tabindex="-1">${escapeHtml(exerciseTitle(exercise))}</h2></header>
      <div class="practice-board-layout"><div class="practice-board" aria-label="${tr('training.today.trainingChessboard')}"></div>
        <aside class="practice-coach"><p class="practice-kicker">${escapeHtml(reason(exercise))}</p><p class="today-combo"></p><p class="training-instruction"></p><p class="training-feedback" role="status"></p><div class="training-solution"></div>${this.coachHtml()}<div class="training-actions"></div></aside></div></section>`;
    this.host.querySelector<HTMLElement>('h2')?.focus?.();
    await this.run(async () => {
      switch (exercise.kind) {
        case 'repertoire':
          this.chess = new Chess(exercise.reviews[0]!.fen);
          this.feedback = tr('training.today.playAPreparedMoveFromThis');
          break;
        case 'puzzle':
          this.puzzle = startPuzzle(exercise.puzzle);
          this.chess = new Chess(this.puzzle.fen);
          this.feedback = tr('training.puzzles.findTheBestMoveStartBy');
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
      this.feedback = localizeError(error);
    } finally {
      this.busy = false;
      this.paint();
    }
  }

  /** One hint per move: the piece to look at, or the engine's move where the game is played out. */
  private async hint(): Promise<void> {
    const exercise = this.exercise;
    if (!exercise || this.attempted || this.hinted) return;
    if (this.practice) {
      await this.practice.hint();
      this.feedback = this.practice.feedback;
    } else if (this.puzzle) {
      this.puzzle = pieceHint(this.puzzle);
      this.feedback = this.puzzle.message;
    } else if (exercise.kind === 'repertoire') {
      const { fen, uci } = exercise.reviews[0]!;
      this.hintSquare = uci.slice(0, 2);
      this.feedback = coachHint(fen, uci, 'piece');
    }
  }

  private get hinted(): boolean {
    return !!(this.practice?.hintArrow ?? this.puzzle?.hint ?? this.hintSquare);
  }

  /**
   * Grade a move that is not the answer while it stands on the board. A strong one is shown for a
   * moment and taken back: then this returns its message, and the exercise goes on as it was.
   */
  private async tryOther(fen: string, uci: string): Promise<{ cls: MoveBadge['cls'] | null; near: string | null }> {
    const exercise = this.exercise;
    const after = playUci(fen, uci)?.chess.fen() ?? fen;
    this.feedback = tr('training.grades.checking');
    this.trial = { fen: after, uci, cls: null };
    this.paint();
    const cls = await gradeTrainMove(this.deps.source, fen, uci);
    const near = isNearMiss(cls) ? nearMissMessage(fen, uci, cls, this.deps.getSettings?.()) : null;
    if (near && !this.disposed && this.exercise === exercise) {
      this.trial = { fen: after, uci, cls };
      this.feedback = near;
      this.paint();
      await new Promise((resolve) => setTimeout(resolve, NEAR_MISS_MS));
    }
    this.trial = null;
    return { cls, near };
  }

  private async move(uci: string): Promise<void> {
    const exercise = this.exercise;
    if (!exercise || this.attempted) return;
    if (exercise.kind === 'repertoire' && this.chess) {
      const move = playUci(this.chess.fen(), uci);
      if (!move) return;
      const match = exercise.reviews.find((item) => item.uci === uci);
      if (!match && (await this.tryOther(this.chess.fen(), uci)).near) return;
      if (this.disposed) return;
      this.hintSquare = null;
      const review = match ?? exercise.reviews[0]!;
      const schedule = await this.deps.source.practiceReviewMove(exercise.repertoire.id, review.fen, review.uci, !!match);
      this.schedule(exercise.repertoire.name, schedule.due_at);
      this.count(!!match, true);
      this.answer = review.uci;
      this.solvedReview = !!match;
      this.react(match ? 'solved' : 'shown');
      const answer = playUci(review.fen, review.uci);
      this.learned.push(exercise.repertoire.name + ' · ' + (match ? move.move.san : answer?.move.san ?? review.uci));
      this.chess = (match ? move : answer)?.chess ?? this.chess;
      this.feedback = match ? tr('training.today.correctYourNextReviewHasBeen') : tr('training.today.thePreparedMoveWasItHas', { value: answer?.move.san ?? review.uci });
      this.attempted = true;
    } else if (this.puzzle) {
      const current = this.puzzle;
      let next = playPuzzleMove(current, uci);
      if (next.status === 'failed' && next.played.length > current.played.length) {
        const { cls, near } = await this.tryOther(current.fen, uci);
        if (this.disposed) return;
        if (near) {
          this.puzzle = nearMiss(current, near);
          return;
        }
        next = withGrade(next, cls);
      }
      if (next.status !== 'active') {
        const first = !this.recorded;
        await this.record(next);
        this.attempted = true;
        this.react(next.status === 'failed' ? 'missed' : first ? 'solved' : 'retried');
      } else this.coachLine = '';
      this.puzzle = next;
      this.chess = new Chess(next.status === 'failed' ? next.played.at(-1)?.after ?? next.fen : next.fen);
      this.feedback = next.message;
    } else if (this.practice) {
      const session = this.practice;
      await session.play(uci);
      if (trainGradesOn()) void session.gradeLastMove().then(() => { if (this.practice === session) this.paint(); });
      if (this.practice.awaitingOpponent && !this.disposed) await this.practice.respond();
      this.feedback = this.practice.feedback;
      if (this.practice.isGameOver && !this.disposed) await this.finishPractice();
    }
  }

  private async finishPractice(): Promise<void> {
    if (!this.practice) return;
    await this.practice.finish();
    this.feedback = this.practice.feedback;
    this.learned.push(exerciseTitle(this.exercise!) + ' · ' + this.feedback);
    // Only a lesson has a goal to meet. A freely played position is neither right nor wrong.
    if (this.practice.lesson) this.count(this.practice.succeeded, false);
    this.react('played');
    this.attempted = true;
  }

  private async revealPuzzle(): Promise<void> {
    if (!this.puzzle || this.puzzle.status === 'solved' || this.puzzle.status === 'revealed') return;
    const next = showPuzzleSolution(this.puzzle);
    await this.record(next);
    if (this.disposed || this.puzzle?.puzzle.id !== next.puzzle.id) return;
    this.puzzle = next;
    this.feedback = next.message;
    this.attempted = true;
    this.react('shown');
    this.startPlayback();
  }

  /** Ask Coach joins once nothing is left to give away; a failed puzzle can still be retried. */
  private paintAskCoach(): void {
    const { coach } = this.deps;
    const { exercise, puzzle, practice } = this;
    if (!coach) return;
    if (!exercise || this.busy || !this.attempted || !trainingCoachOn() || puzzle?.status === 'failed') coach.hide();
    else if (puzzle) {
      const { puzzle: { id, moves, origin }, startFen, setupMove, status } = puzzle;
      coach.show({
        key: `puzzle:${id}`,
        fen: startFen,
        solution: setupMove ? moves.slice(1) : moves,
        solved: status === 'solved',
        gameId: origin?.game_id ?? null,
        ply: origin?.ply ?? null,
        again: () => this.replay(),
      });
    } else if (exercise.kind === 'repertoire') {
      const { fen } = exercise.reviews[0]!;
      coach.show({ key: `repertoire:${exercise.repertoire.id}:${fen}`, fen, solution: [this.answer], solved: this.solvedReview });
    } else if (practice?.review) {
      coach.show({ key: `practice:${practice.review.game_id}`, fen: practice.initialFen, solution: [], solved: true });
    }
  }

  /** Play a finished puzzle again. The first attempt stays the one that counts. */
  private replay(): void {
    if (!this.puzzle || this.busy) return;
    this.stopPlayback();
    this.solutionPly = null;
    this.replaying ||= this.puzzle.status === 'solved';
    this.puzzle = retryPuzzle(this.puzzle);
    this.chess = new Chess(this.puzzle.fen);
    this.feedback = this.puzzle.message;
    this.attempted = false;
    this.coachLine = '';
    this.paint();
    this.focusMove();
  }

  private get boardSide(): 'w' | 'b' {
    const exercise = this.exercise;
    return exercise?.kind === 'repertoire' ? exercise.repertoire.color : this.puzzle?.orientation === 'black' ? 'b' : 'w';
  }

  private paint(): void {
    if (this.disposed) return;
    const exercise = this.exercise;
    const feedback = this.host.querySelector<HTMLElement>('.training-feedback');
    const actions = this.host.querySelector<HTMLElement>('.training-actions');
    const instruction = this.host.querySelector<HTMLElement>('.training-instruction');
    if (!exercise || !feedback || !actions || !instruction) return;
    if (feedback.textContent !== this.feedback) feedback.textContent = this.feedback;
    const solutionEl = this.host.querySelector<HTMLElement>('.training-solution');
    if (solutionEl) {
      solutionEl.innerHTML = this.puzzle?.status === 'revealed'
        ? solutionLineMarkup(this.puzzle, this.solutionPly ?? this.puzzle.played.length, 'data-today-action')
        : '';
    }
    this.paintCoach();
    this.paintAskCoach();
    const { practice, chess, puzzle } = this;
    const combo = this.host.querySelector<HTMLElement>('.today-combo');
    if (combo && puzzle) combo.textContent = comboLabel(this.streak);
    if (practice) {
      instruction.textContent = practice.lesson
        ? `${lessonText(practice.lesson).success} ${lessonText(practice.lesson).lesson}`
        : tr('training.today.playOutThisPositionAgainstThe');
      this.board?.update({ fen: practice.fen, orientation: practice.orientation,
        interactive: !this.busy && !this.attempted && !practice.awaitingOpponent && !practice.isGameOver,
        dests: practice.dests, hintArrow: practice.hintArrow, lastMove: practice.lastMove, badge: practice.badge });
    } else if (this.trial) {
      const { fen, uci, cls } = this.trial;
      instruction.textContent = '';
      this.board?.update({ fen, orientation: this.boardSide, interactive: false, dests: new Map(), hintArrow: null,
        lastMove: uci, badge: cls && { uci, cls } });
    } else if (chess) {
      instruction.textContent = tr('training.puzzles.toMove', { value: chess.turn() === 'w' ? tr('summary.white') : tr('summary.black') });
      if (this.attempted) instruction.textContent = '';
      const orientation = this.boardSide;
      const shown = puzzle?.feedback && puzzle.lastMove ? puzzle.played.findLast((step) => step.cls) : null;
      const revealed = puzzle?.status === 'revealed' ? solutionPosition(puzzle, this.solutionPly ?? puzzle.played.length) : null;
      this.board?.update({ fen: revealed?.fen ?? chess.fen(), orientation, interactive: !this.busy && !this.attempted,
        arrows: puzzle?.feedback && puzzle.lastMove ? [{ uci: puzzle.lastMove.from + puzzle.lastMove.to,
          brush: puzzle.feedback === 'wrong' ? 'red' : 'green' }] : [],
        dests: revealed ? new Map() : legalDests(chess), hintArrow: null,
        hintSquare: this.attempted ? null : puzzle?.hint ? puzzle.solverMoves[puzzle.index]?.slice(0, 2) : this.hintSquare,
        badge: !revealed && shown?.cls && this.attempted ? { uci: shown.uci, cls: shown.cls } : null,
        lastMove: revealed ? revealed.lastMove : (puzzle?.lastMove ? puzzle.lastMove.from + puzzle.lastMove.to : null) });
    }
    const disabled = this.busy ? ' disabled' : '';
    actions.innerHTML = `${!this.attempted ? `<form class="puzzle-entry"><input autocomplete="off" autocapitalize="off" aria-label="${tr('training.puzzles.enterAMoveInSANOr')}" placeholder="${tr('training.puzzles.typeAMoveEGNf3')}"${disabled}><button${disabled}>${tr('training.puzzles.play')}</button></form>` : ''}
      ${puzzle?.status === 'failed' ? `<button class="btn-primary" data-today-action="again"${disabled}>${tr('insights.tryAgain')}</button>` : ''}
      ${!this.attempted ? `<button class="chip-btn" data-today-action="hint"${this.busy || this.hinted ? ' disabled' : ''}>${tr('coach.hint')}</button>` : ''}
      ${practice && !this.attempted && practice.moves.length ? `<button class="chip-btn" data-today-action="finish"${disabled}>${tr('training.today.finishAmpReview')}</button>` : ''}
      ${puzzle && (puzzle.status === 'active' || puzzle.status === 'failed') ? `<button class="chip-btn" data-today-action="reveal"${disabled}>${tr('coach.showSolution')}</button>` : ''}
      <button class="${this.attempted && puzzle?.status !== 'failed' ? 'btn-primary' : 'chip-btn'}" data-today-action="next"${disabled}>${this.attempted ? tr('coach.continue') : tr('training.today.skipExercise')}</button>`;
  }
}

registerTrainSection({ id: 'today', get label() { return tr('training.today.today'); }, icon: trainIcon, mount: mountToday });
