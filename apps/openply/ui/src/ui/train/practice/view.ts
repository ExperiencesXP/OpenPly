import type {
  OpeningRepertoire,
  PracticeGameInput,
  PracticeLesson,
  PracticeOverview,
} from '../../../data/appTypes';
import type { Color, GameOrigin } from '../../../data/types';
import { PracticeSession } from '../../../logic/practice';
import { RepertoireDrill, repertoireScore } from '../../../logic/practiceRepertoire';
import { parseRoute } from '../../../logic/router';
import { exposeDebugGlobals } from '../../debugGlobals';
import type { TrainSectionDeps } from '../registry';
import { PracticeBoard } from './board';

export type PracticeLaunchDetail = {
  repertoireId?: string;
  lessonId?: string;
  fen?: string;
  userColor?: Color;
  gameId?: string;
  ply?: number;
  rating?: number | null;
};

type HomeTab = 'endgames' | 'openings' | 'position' | 'progress';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

function text(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char] as string);
}

function goal(lesson: PracticeLesson): string {
  if (lesson.goal.kind === 'mate_in') return `Mate in ${lesson.goal.moves}`;
  return lesson.goal.kind === 'draw' ? 'Draw' : 'Win';
}

function category(value: string): string {
  return value.replaceAll('_', ' ').replace(/\b\w/g, (letter) => letter.toUpperCase());
}

function ratingLabel(rating: number | null): string {
  return rating == null ? 'Full strength' : `${rating} rated`;
}

/** Train > Practice. Library and puzzles can launch with `window.dispatchEvent(new CustomEvent(
 * 'openply:practice', { detail: { fen, gameId, ply, lessonId } }))` after opening #/train/practice. */
export class PracticeView {
  session: PracticeSession | null = null;
  drill: RepertoireDrill | null = null;

  private tab: HomeTab = 'endgames';
  private lessons: PracticeLesson[] = [];
  private overview: PracticeOverview | null = null;
  private repertoires: OpeningRepertoire[] = [];
  private board: PracticeBoard | null = null;
  private ready: Promise<void> | null = null;
  private disposed = false;
  private busy = false;
  private tablebaseEnabled = false;
  private statsRepertoire: OpeningRepertoire | null = null;
  private statsHtml = '<p class="practice-muted">Enter a position to see your frequency and score by move.</p>';
  /** Aborted on dispose: the host is shared with the other Train sections, so no handler may outlive this view. */
  private readonly listeners = new AbortController();
  private readonly onCustomLaunch = (event: Event): void => {
    if (this.disposed) return;
    const detail = (event as CustomEvent<PracticeLaunchDetail>).detail;
    void this.launch(detail).catch((error) => this.fail(error));
  };

  constructor(
    private readonly host: HTMLElement,
    private readonly deps: TrainSectionDeps,
  ) {
    const signal = this.listeners.signal;
    host.addEventListener('click', (event) => { if (!this.disposed) void this.click(event); }, { signal });
    host.addEventListener('change', (event) => { if (!this.disposed) void this.change(event); }, { signal });
    window.addEventListener('openply:practice', this.onCustomLaunch, { signal });
    // A console handle for development and the browser preview only, never in the desktop app.
    if (exposeDebugGlobals()) (window as unknown as { openplyPractice: PracticeView }).openplyPractice = this;
  }

  start(): Promise<void> {
    this.ready = this.load();
    return this.ready;
  }

  private async load(): Promise<void> {
    this.host.innerHTML = '<section class="practice-home"><p class="practice-loading">Loading Practice…</p></section>';
    try {
      const [lessons, overview, repertoires, enabled] = await Promise.all([
        this.deps.source.practiceLessons(),
        this.deps.source.practiceOverview(),
        this.deps.source.practiceRepertoires(),
        this.deps.source.practiceTablebaseEnabled(),
      ]);
      if (this.disposed) return;
      this.lessons = lessons;
      this.overview = overview;
      this.repertoires = repertoires;
      this.tablebaseEnabled = enabled;
      if (!this.session && !this.drill) this.renderHome();
    } catch (error) {
      this.fail(error);
    }
  }

  dispose(): void {
    this.disposed = true;
    this.listeners.abort();
    this.board?.dispose();
    this.board = null;
    if ((window as unknown as { openplyPractice?: PracticeView }).openplyPractice === this) {
      delete (window as unknown as { openplyPractice?: PracticeView }).openplyPractice;
    }
  }

  private fail(error: unknown): void {
    if (this.disposed) return;
    const message = error instanceof Error ? error.message : String(error);
    this.deps.toast(message);
    if (!this.session && !this.drill) {
      this.host.innerHTML = `<section class="practice-home practice-error" role="alert"><h2>Practice could not open</h2><p>${text(message)}</p></section>`;
    }
  }

  private async refreshProgress(): Promise<void> {
    this.overview = await this.deps.source.practiceOverview();
    this.repertoires = await this.deps.source.practiceRepertoires();
  }

  private settingsHtml(): string {
    return `<details class="practice-settings"><summary>Practice settings</summary>
      <label class="practice-toggle"><input type="checkbox" data-action="tablebase" ${this.tablebaseEnabled ? 'checked' : ''}>
        <span><strong>Exact endgame judging over the network</strong><small>Only the current FEN is sent to tablebase.lichess.ovh. When off, the shared local engine is used and judging is labelled approximate. Applies to new lessons.</small></span>
      </label></details>`;
  }

  private renderHome(): void {
    this.board?.dispose();
    this.board = null;
    this.session = null;
    this.drill = null;
    const tabs: [HomeTab, string][] = [['endgames', 'Endgames'], ['openings', 'Openings'], ['position', 'Play from position'], ['progress', 'Progress']];
    const content = this.tab === 'endgames' ? this.endgamesHtml() : this.tab === 'openings' ? this.openingsHtml() : this.tab === 'position' ? this.positionHtml() : this.progressHtml();
    this.host.innerHTML = `<section class="practice-home">
      <header class="practice-home-head"><div><p class="practice-kicker">PLAY IT OUT</p><h2 id="practiceTitle">Practice</h2><p>Train a technique against exact tablebase defence or the shared engine, then review what happened.</p></div>
      <div class="practice-streak"><strong>${this.overview?.current_streak ?? 0}</strong><span>best current streak</span></div></header>
      <nav class="practice-subnav" aria-label="Practice modes">${tabs.map(([id, label]) => `<button class="practice-subtab" data-action="tab" data-tab="${id}" aria-pressed="${id === this.tab}">${label}</button>`).join('')}</nav>
      <div class="practice-home-content">${content}</div>${this.settingsHtml()}</section>`;
  }

  private endgamesHtml(): string {
    const progress = new Map(this.overview?.progress.map((item) => [item.lesson_id, item]) ?? []);
    const mastery = new Map(this.overview?.categories.map((item) => [item.category, item.mastery]) ?? []);
    return [...new Set(this.lessons.map((lesson) => lesson.category))].map((cat) => {
      const cards = this.lessons.filter((lesson) => lesson.category === cat).map((lesson) => {
        const done = progress.get(lesson.id);
        return `<button class="practice-lesson-card" data-action="lesson" data-lesson="${lesson.id}">
          <span class="practice-card-top"><span class="practice-goal">${text(goal(lesson))}</span>${done?.completions ? '<span class="practice-complete">Completed</span>' : ''}</span>
          <strong>${text(lesson.title)}</strong><span class="practice-lesson-copy">${text(lesson.lesson)}</span>
          <span class="practice-card-foot">${done ? `${done.completions}/${done.attempts} completed · best ${text(done.best_result ?? '—')} · streak ${done.current_streak}` : 'Not attempted'}</span>
        </button>`;
      }).join('');
      return `<section class="practice-category"><div class="practice-category-head"><h3>${text(category(cat))}</h3><span>${Math.round(mastery.get(cat) ?? 0)}% mastery</span></div><div class="practice-lesson-grid">${cards}</div></section>`;
    }).join('');
  }

  private openingsHtml(): string {
    const rows = this.repertoires.map((repertoire) => `<article class="practice-repertoire-row"><div><strong>${text(repertoire.name)}</strong><span>${repertoire.color === 'w' ? 'White' : 'Black'} · ${repertoire.positions.length} positions · ${text(repertoire.source)}</span></div>
      <div class="practice-row-actions"><button class="btn secondary" data-action="drill" data-repertoire="${text(repertoire.id)}">Drill</button><button class="btn ghost" data-action="play-opening" data-repertoire="${text(repertoire.id)}">Play the opening</button></div></article>`).join('');
    return `<div class="practice-opening-grid"><section class="practice-panel"><div class="practice-panel-head"><h3>Your repertoires</h3><button class="btn secondary" data-action="mine">Mine my most-played lines</button></div>${rows || '<p class="practice-muted">Import a PGN or mine your archive to build a repertoire.</p>'}
      <div class="practice-import"><label>Name<input id="practiceRepName" value="My main lines"></label><label>Colour<select id="practiceRepColor"><option value="w">White</option><option value="b">Black</option></select></label>
      <label>PGN<textarea id="practiceRepPgn" rows="5" placeholder="[Event &quot;Repertoire&quot;]&#10;&#10;1. e4 e5 2. Nf3 Nc6 *"></textarea></label>
      <button class="btn primary" data-action="import-repertoire">Import repertoire</button></div></section>
      <section class="practice-panel"><h3>Opening explorer-lite</h3><p class="practice-muted">Frequency and your score from your own games, not a public database.</p>
      <label>Repertoire<select id="practiceStatsRep">${this.repertoires.map((rep) => `<option value="${text(rep.id)}" ${this.statsRepertoire?.id === rep.id ? 'selected' : ''}>${text(rep.name)}</option>`).join('')}</select></label>
      <label>FEN<input id="practiceStatsFen" value="${START_FEN}"></label><button class="btn secondary" data-action="stats">Show move statistics</button><div class="practice-stats">${this.statsHtml}</div></section></div>`;
  }

  private positionHtml(): string {
    return `<div class="practice-opening-grid"><section class="practice-panel"><h3>Start from a FEN</h3><p class="practice-muted">Play either side against the shared Stockfish process. Takebacks and hints are available during play.</p>
      <label>FEN<textarea id="practiceFen" rows="4">${START_FEN}</textarea></label><div class="practice-form-row"><label>Your colour<select id="practiceColor"><option value="w">White</option><option value="b">Black</option></select></label>
      <label>Opponent<select id="practiceRating">${[400, 800, 1200, 1600, 2000, 2400, 2800].map((rating) => `<option value="${rating}" ${rating === 1200 ? 'selected' : ''}>${rating}</option>`).join('')}<option value="full">Full strength</option></select></label></div>
      <button class="btn primary" data-action="start-position">Start practice</button></section>
      <section class="practice-panel"><h3>From a Library game</h3><p class="practice-muted">Use “practise from move N” without altering the original game.</p><label>Game id<input id="practiceGameId" placeholder="lichess:abcdefgh"></label><label>Start after ply<input id="practiceGamePly" type="number" min="0" value="15"></label><button class="btn secondary" data-action="from-game">Practise this position</button></section></div>`;
  }

  private progressHtml(): string {
    const categories = this.overview?.categories ?? [];
    const progress = new Map(this.overview?.progress.map((item) => [item.lesson_id, item]) ?? []);
    return `<section class="practice-panel"><h3>Category mastery</h3><div class="practice-mastery-list">${categories.map((item) => `<div class="practice-mastery-row"><div><strong>${text(category(item.category))}</strong><span>${item.completed}/${item.lessons} lessons completed</span></div><div class="practice-progress-track" role="progressbar" aria-valuenow="${Math.round(item.mastery)}" aria-valuemin="0" aria-valuemax="100"><i style="width:${Math.min(100, item.mastery)}%"></i></div><b>${Math.round(item.mastery)}%</b></div>`).join('')}</div></section>
      <section class="practice-panel"><h3>Lesson history</h3>${this.lessons.map((lesson) => { const item = progress.get(lesson.id); return `<div class="practice-history-row"><span>${text(lesson.title)}</span><span>${item ? `${item.completions} completions · best ${text(item.best_result ?? '—')} · current ${item.current_streak} · best streak ${item.best_streak}` : 'Not attempted'}</span></div>`; }).join('')}</section>`;
  }

  private async launch(detail: PracticeLaunchDetail): Promise<void> {
    await this.ready;
    if (this.disposed) return;
    if (detail.repertoireId) return this.startDrill(detail.repertoireId, detail.fen);
    if (detail.lessonId) return this.startLesson(detail.lessonId);
    if (detail.gameId) return this.startFromGame(detail.gameId, detail.ply ?? 0);
    return this.startPosition(detail.fen ?? START_FEN, detail.userColor ?? 'w', detail.rating ?? 1200);
  }

  private async startLesson(id: string): Promise<void> {
    const lesson = this.lessons.find((candidate) => candidate.id === id);
    if (!lesson) throw new Error(`Unknown lesson ${id}`);
    this.session = new PracticeSession(this.deps.source, { lesson, exact: true });
    this.drill = null;
    this.buildSessionBoard(lesson.title, `Goal: ${goal(lesson)}`, lesson.success_check, lesson.lesson);
    await this.session.start();
    this.paintSession();
    if (this.session.awaitingOpponent) {
      await this.session.respond();
      this.paintSession();
    }
  }

  private async startPosition(
    fen: string,
    userColor: Color,
    rating: number | null,
    origin: GameOrigin | null = null,
  ): Promise<void> {
    this.session = new PracticeSession(this.deps.source, { fen, userColor, rating, origin });
    this.drill = null;
    this.buildSessionBoard('Play from position', `Play ${userColor === 'w' ? 'White' : 'Black'}`, 'Play the position out and open the mini review.', `Opponent: ${ratingLabel(rating)}. Engine judging is approximate.`);
    await this.session.start();
    this.paintSession();
    if (this.session.awaitingOpponent) {
      await this.session.respond();
      this.paintSession();
    }
  }

  private async startFromGame(gameId: string, ply: number): Promise<void> {
    const input: PracticeGameInput = await this.deps.source.practiceFromGame(gameId, ply);
    await this.startPosition(input.initial_fen, input.user_color, 1200, input.origin ?? null);
  }

  private buildSessionBoard(title: string, goalText: string, success: string, lesson: string): void {
    this.board?.dispose();
    this.host.innerHTML = `<section class="practice-play"><div class="practice-goal-banner"><div><p class="practice-kicker">PRACTICE GOAL</p><h2>${text(title)}</h2><strong>${text(goalText)}</strong></div><p>${text(success)}</p><button class="btn ghost" data-action="home">Back to Practice</button></div>
      <div class="practice-board-layout"><div class="practice-board-column"><div class="practice-board" aria-label="Practice chessboard"></div><div class="practice-controls"><button class="btn secondary" data-action="takeback">Takeback</button><button class="btn secondary" data-action="hint">Hint</button><button class="btn secondary" data-action="flip">Flip</button><button class="btn primary" data-action="finish">Finish &amp; review</button></div></div>
      <aside class="practice-coach" aria-live="polite"><p class="practice-coach-lesson">${text(lesson)}</p><div class="practice-coach-content"></div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board') as HTMLElement, (uci) => void this.playSession(uci));
  }

  private paintSession(): void {
    const session = this.session;
    if (!session || !this.board) return;
    this.board.update({
      fen: session.fen,
      orientation: session.orientation,
      interactive: !this.busy && !session.awaitingOpponent && !session.review && !session.isGameOver,
      dests: session.dests,
      lastMove: session.lastMove,
      hintArrow: session.hintArrow,
    });
    const coach = this.host.querySelector<HTMLElement>('.practice-coach-content') as HTMLElement;
    const moves = session.moves.slice(-12).map((move) => `<span>${move.ply}. ${text(move.san)}</span>`).join('');
    const review = session.review ? `<section class="practice-review"><p class="practice-kicker">MINI REVIEW</p><div class="practice-accuracy"><strong>${session.review.accuracy == null ? '—' : `${session.review.accuracy.toFixed(1)}%`}</strong><span>accuracy</span></div><p>${session.review.mistakes.length} mistakes to revisit · saved as ${text(session.review.game_id)}</p>${session.review.mistakes.map((mistake) => `<div class="practice-mistake"><span>${mistake.ply}. ${text(mistake.san)}</span><b>${text(mistake.class)}</b><small>Best: ${text(mistake.best_uci ?? '—')}</small></div>`).join('')}</section>` : '';
    coach.innerHTML = `<div class="practice-judging" data-judging="${session.judging}">${session.judging === 'exact' ? 'Exact tablebase' : 'Approximate engine'}</div><p class="practice-feedback">${text(session.feedback)}</p>${session.lastJudgement?.best_san && !session.lastJudgement.keeps_result ? `<p class="practice-better">Better: <strong>${text(session.lastJudgement.best_san)}</strong></p>` : ''}<div class="practice-move-strip">${moves}</div>${review}`;
    this.host.dataset['busy'] = String(this.busy);
  }

  private async playSession(uci: string): Promise<void> {
    const session = this.session;
    if (!session || this.busy) return;
    this.busy = true;
    this.paintSession();
    try {
      await session.play(uci);
      this.paintSession();
      if (session.awaitingOpponent) {
        await session.respond();
        this.paintSession();
      }
      if (session.isGameOver) await session.finish();
    } catch (error) {
      session.feedback = error instanceof Error ? error.message : String(error);
    } finally {
      this.busy = false;
      this.paintSession();
    }
  }

  private async startDrill(id: string, fen?: string): Promise<void> {
    const repertoire = this.repertoires.find((candidate) => candidate.id === id);
    if (!repertoire) throw new Error('Repertoire not found');
    const drill = new RepertoireDrill(this.deps.source, repertoire, Date.now(), fen);
    if (drill.awaitingOpponent) await drill.respond();
    if (this.disposed) return;
    this.drill = drill;
    this.session = null;
    this.board?.dispose();
    this.host.innerHTML = `<section class="practice-play"><div class="practice-goal-banner"><div><p class="practice-kicker">REPERTOIRE DRILL</p><h2>${text(repertoire.name)}</h2><strong>Goal: play your prepared moves</strong></div><p>Mistakes are re-queued automatically.</p><button class="btn ghost" data-action="home">Back to Practice</button></div>
      <div class="practice-board-layout"><div class="practice-board-column"><div class="practice-board" aria-label="Repertoire chessboard"></div><div class="practice-controls"><button class="btn secondary" data-action="restart-drill">Restart drill</button><button class="btn primary" data-action="home">Openings</button></div></div><aside class="practice-coach"><p class="practice-coach-lesson">The opponent uses move frequencies from the games in this repertoire.</p><div class="practice-coach-content"></div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board') as HTMLElement, (uci) => void this.playDrill(uci));
    this.paintDrill();
  }

  private paintDrill(): void {
    const drill = this.drill;
    if (!drill || !this.board) return;
    this.board.update({ fen: drill.fen, orientation: drill.repertoire.color, interactive: !this.busy && !!drill.expected && !drill.awaitingOpponent && !drill.complete, dests: drill.dests, lastMove: drill.lastMove, hintArrow: null });
    const coach = this.host.querySelector<HTMLElement>('.practice-coach-content') as HTMLElement;
    coach.innerHTML = `<div class="practice-judging">${drill.complete ? 'Line complete' : 'Spaced repetition'}</div><p class="practice-feedback">${text(drill.feedback)}</p><p>${drill.mistakes} ${drill.mistakes === 1 ? 'mistake' : 'mistakes'} re-queued</p><div class="practice-move-strip">${drill.moves.slice(-12).map((move) => `<span>${move.ply}. ${text(move.san)}</span>`).join('')}</div>`;
    this.host.dataset['busy'] = String(this.busy);
  }

  private async playDrill(uci: string): Promise<void> {
    const drill = this.drill;
    if (!drill || this.busy) return;
    this.busy = true;
    this.paintDrill();
    try {
      if (await drill.play(uci)) await drill.respond();
    } catch (error) {
      drill.feedback = error instanceof Error ? error.message : String(error);
    } finally {
      this.busy = false;
      this.paintDrill();
    }
  }

  private async click(event: Event): Promise<void> {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!button) return;
    const action = button.dataset['action'];
    try {
      if (action === 'tab') {
        this.tab = button.dataset['tab'] as HomeTab;
        this.renderHome();
      } else if (action === 'home') {
        await this.refreshProgress();
        this.tab = this.drill ? 'openings' : 'endgames';
        this.renderHome();
        const route = parseRoute(location.hash);
        if (route.name === 'train' && route.repertoireId) this.deps.go({ name: 'train', section: 'practice' });
      } else if (action === 'lesson') await this.startLesson(button.dataset['lesson'] as string);
      else if (action === 'takeback') { this.session?.takeback(); this.paintSession(); }
      else if (action === 'flip') { this.session?.flip(); this.paintSession(); }
      else if (action === 'hint') { await this.session?.hint(); this.paintSession(); }
      else if (action === 'finish') { await this.session?.finish(); this.paintSession(); }
      else if (action === 'start-position') {
        const rating = this.value('#practiceRating');
        await this.startPosition(this.value('#practiceFen'), this.value('#practiceColor') as Color, rating === 'full' ? null : Number(rating));
      } else if (action === 'from-game') await this.startFromGame(this.value('#practiceGameId'), Number(this.value('#practiceGamePly')) || 0);
      else if (action === 'drill') await this.startDrill(button.dataset['repertoire'] as string);
      else if (action === 'restart-drill' && this.drill) await this.startDrill(this.drill.repertoire.id, this.drill.startFen);
      else if (action === 'play-opening') {
        const repertoire = this.repertoires.find((rep) => rep.id === button.dataset['repertoire']);
        await this.startPosition(repertoire?.initial_fen ?? START_FEN, repertoire?.color ?? 'w', 1200);
      }
      else if (action === 'mine') {
        const color = this.value('#practiceRepColor') as Color;
        await this.deps.source.practiceMineRepertoire('My most-played lines', color, 24);
        await this.refreshProgress();
        this.renderHome();
      } else if (action === 'import-repertoire') {
        await this.deps.source.practiceImportRepertoire(this.value('#practiceRepName'), this.value('#practiceRepColor') as Color, this.value('#practiceRepPgn'), 24);
        await this.refreshProgress();
        this.renderHome();
      } else if (action === 'stats') {
        const repertoire = this.repertoires.find((rep) => rep.id === this.value('#practiceStatsRep'));
        this.statsRepertoire = repertoire ?? null;
        if (!repertoire) return;
        const stats = await this.deps.source.practiceOpeningStats(repertoire.id, this.value('#practiceStatsFen'));
        this.statsHtml = stats.length ? `<table><thead><tr><th>Move</th><th>Games</th><th>Your score</th></tr></thead><tbody>${stats.map((move) => `<tr><td>${text(move.san)}</td><td>${move.games}</td><td>${Math.round(repertoireScore(move) * 100)}%</td></tr>`).join('')}</tbody></table>` : '<p class="practice-muted">No games from this position in the selected repertoire.</p>';
        this.renderHome();
      }
    } catch (error) {
      this.fail(error);
    }
  }

  private async change(event: Event): Promise<void> {
    const input = event.target as HTMLInputElement;
    if (input.dataset['action'] !== 'tablebase') return;
    try {
      this.tablebaseEnabled = await this.deps.source.practiceSetTablebase(input.checked);
    } catch (error) {
      input.checked = this.tablebaseEnabled;
      this.fail(error);
    }
  }

  private value(selector: string): string {
    return (this.host.querySelector<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>(selector)?.value ?? '').trim();
  }
}

export function mountPractice(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new PracticeView(host, deps);
  void view.start();
  return () => view.dispose();
}
