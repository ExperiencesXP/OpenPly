import { comboLabel } from '../../../logic/puzzleFeedback';
import { puzzleTone, togglePuzzleSounds } from '../../../logic/sounds';
import { formatDayMonth, formatDecimal, formatPercentValue, t as tr } from '../../../i18n';
import { DEFAULT_POSITION } from 'chess.js';
import { playUci } from '../../../data/chessutil';
import { asDrill, playDrill, readTarget, saveTarget, targets } from '../../../logic/mistakeDrills';
import { DEFAULT_SETTINGS } from '../../../data/types';
import type { AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleDownloadStatus, PuzzleQuery, PuzzleStats, ThemeSolveRate } from '../../../data/puzzleTypes';
import { ratedIn, ratedLabel, ratedSwitch, toggleRated, type SwitchedMode } from '../../../logic/puzzleRated';
import { ratedPool, rushPool, themePool } from '../../../logic/puzzlePool';
import { PuzzleRushSession, RushTicker, type RushMinutes, type RushSnapshot } from '../../../logic/puzzleRush';
import { gradeTrainMove, isNearMiss, NEAR_MISS_MS, nearMissMessage, toggleTrainGrades, trainGradesOn } from '../../../logic/trainGrades';
import { nearMiss, parsePuzzleInput, playPuzzleMove, puzzleHint, retryDecision, retryPuzzle, showPuzzleSolution, startPuzzle, withGrade, type PuzzleSolveState } from '../../../logic/puzzles';
import { solveCoachBody, solvePanel, themeLabel } from './solvePanel';
import { escapeHtml } from '../../icons';
import type { TrainSectionDeps } from '../registry';
import { PuzzleBoard, type BoardPosition } from './board';
import { startPoll, type Poller } from './poll';
import { playSolution, updateSolutionLine, type SolutionPlayback } from './solutionPlayback';
import { openConfirmModal } from '../../modal';

type Mode = 'rated' | 'rush' | 'themes' | 'daily' | 'mistakes' | 'stats' | 'database';
const MODES: { id: Mode; label: string }[] = [
  { id: 'rated', get label() { return tr('training.puzzles.rated'); } },
  { id: 'rush', get label() { return tr('training.puzzles.puzzleRush'); } },
  { id: 'themes', get label() { return tr('training.puzzles.themes'); } },
  { id: 'daily', get label() { return tr('training.puzzles.dailyMode'); } },
  { id: 'mistakes', get label() { return tr('training.puzzles.yourMistakes'); } },
  { id: 'stats', get label() { return tr('training.puzzles.stats'); } },
  { id: 'database', get label() { return tr('training.puzzles.database'); } },
];
const THEMES = ['fork', 'pin', 'skewer', 'hangingPiece', 'mateIn1', 'mateIn2', 'backRankMate', 'discoveredAttack', 'deflection', 'trappedPiece', 'sacrifice', 'endgame'];
const DEFAULT_STATS: PuzzleStats = { rating: { rating: 1500, deviation: 200, volatility: 0.06 }, attempts: 0, solved: 0, rated_attempts: 0, current_streak: 0 };

function localDate(): string {
  const date = new Date();
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}
function formatClock(ms: number | null): string {
  if (ms === null) return tr('training.puzzles.survival');
  const seconds = Math.ceil(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}
function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000) return `${formatDecimal(bytes / 1_000_000, 1)} MB`;
  if (bytes >= 1_000) return `${formatDecimal(bytes / 1_000, 1)} kB`;
  return `${bytes} B`;
}

export function mountPuzzles(host: HTMLElement, deps: TrainSectionDeps): () => void {
  let disposed = false;
  let mode: Mode = 'rated';
  let solve: PuzzleSolveState | null = null;
  let pool: Puzzle[] = [];
  let poolIndex = 0;
  let selectedTheme = 'fork';
  let target = readTarget();
  let checking = false;
  let includeOpponent = false;
  let recorded = false;
  /** Whether the attempt on screen counts for the rating. Fixed by its first move, hint or solution. */
  let rated = true;
  /** Where Next goes after the one Daily puzzle: back to the mode before it, or to the themes. */
  let beforeDaily: Mode = 'themes';
  let started = false;
  let schedule = '';
  let notice = '';
  let busy = false;
  let version = 0;
  let counts: PuzzleCounts = { starter: 0, downloaded: 0, game: 0, total: 0 };
  let stats = DEFAULT_STATS;
  let history: AttemptRecord[] = [];
  let themeRates: ThemeSolveRate[] = [];
  let info: LichessPuzzleInfo | null = null;
  let downloadStatus: PuzzleDownloadStatus = { phase: 'idle', url: '', total_bytes: null, downloaded_bytes: 0, imported: 0, rejected: 0, error: null };
  let downloadPoll: Poller | null = null;
  let rush: PuzzleRushSession | null = null;
  let rushSnapshot: RushSnapshot | null = null;
  let rushTicker: RushTicker | null = null;
  let rushMinutes: RushMinutes = 3;
  let rushRated = false;
  let reviewPly: number | null = null;
  let transition: number | undefined;
  let replying = false;
  /** A move on the board that is being graded, or is about to be taken back. */
  let trial: BoardPosition | null = null;
  let playback: SolutionPlayback | null = null;
  const settings = () => deps.getSettings?.() ?? DEFAULT_SETTINGS;
  const switchedMode = (): SwitchedMode | null =>
    mode === 'rush' || mode === 'themes' || mode === 'daily' || mode === 'mistakes' ? mode : null;
  /** The Rated switch for whatever starts next in this mode. */
  const nextRated = () => `<div class="puzzle-rated">${ratedSwitch(ratedIn(switchedMode()!), 'data-action="rated"')}</div>`;

  host.innerHTML = `
    <div class="puzzles-app" data-mode="rated">
      <div class="tabs puzzle-modebar" role="group" aria-label="${tr('training.puzzles.puzzleModes')}">${MODES.map((item) => `<button class="tab puzzle-mode" data-mode="${item.id}" aria-pressed="${item.id === mode}">${item.label}</button>`).join('')}</div>
      <div class="puzzle-stage">
        <div class="puzzle-board-column"><div class="puzzle-board-box" role="group" aria-label="${tr('training.puzzles.puzzleBoard')}"></div><div class="puzzle-notice" role="status" aria-live="polite"></div></div>
        <div class="sr-only puzzle-announcement" role="status" aria-atomic="true"></div>
        <aside class="puzzle-side" aria-label="${tr('training.puzzles.puzzleControlsAndDetails')}"></aside>
      </div>
    </div>`;
  const app = host.querySelector<HTMLElement>('.puzzles-app') as HTMLElement;
  const side = host.querySelector<HTMLElement>('.puzzle-side') as HTMLElement;
  const announcement = host.querySelector<HTMLElement>('.puzzle-announcement')!;
  const noticeEl = host.querySelector<HTMLElement>('.puzzle-notice') as HTMLElement;
  const board = new PuzzleBoard(host.querySelector<HTMLElement>('.puzzle-board-box') as HTMLElement, (uci) => {
    if (disposed || transition !== undefined) return;
    if (rush) onRushMove(uci);
    else void onSolveMove(uci);
  }, () => settings().show_class_on_board && trainGradesOn());

  function cancelPlayback(): void {
    playback?.stop();
    playback = null;
  }

  function cancelTransition(): void {
    window.clearTimeout(transition);
    transition = undefined;
    replying = false;
    trial = null;
    cancelPlayback();
  }

  function stepPlayback(ply: number): void {
    if (disposed || !solve || solve.status !== 'revealed') return;
    reviewPly = ply;
    if (!playback?.playing) playback = null;
    board.update(solve, checking || busy || replying, ply);
    const coachEl = side.querySelector<HTMLElement>('.puzzle-coach');
    if (coachEl) coachEl.innerHTML = solveCoachBody(solve, settings(), ply, replying, mode === 'mistakes' && solve.puzzle.origin ? 'drill' : '');
    updateSolutionLine(side, ply, solve.played.length);
  }

  function pauseBoard(ms: number, done = paint): void {
    transition = window.setTimeout(() => {
      cancelTransition();
      done();
    }, ms);
  }

  const listPuzzles = (query: PuzzleQuery) => deps.source.listPuzzles(query);

  async function refreshRating(): Promise<void> {
    try { stats = await deps.source.puzzleStats(); }
    catch { /* The trainer remains usable while stats are unavailable. */ }
  }

  async function refreshStats(reportError = false): Promise<void> {
    try {
      [stats, history, themeRates, counts] = await Promise.all([
        deps.source.puzzleStats(), deps.source.puzzleHistory(100, true), deps.source.puzzleThemeRates(), deps.source.puzzleCounts(),
      ]);
    } catch (error) {
      // Keep the last good stats while solving, but surface database operation failures.
      if (reportError) throw error;
    }
  }

  async function initialize(): Promise<void> {
    const ticket = ++version;
    busy = true;
    paint();
    try {
      await refreshRating();
      const initial = await ratedPool(listPuzzles, stats.rating.rating);
      if (ticket !== version) return;
      pool = initial;
      if (disposed) return;
      startNext();
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  /** Open the exercise the review handed off, at the head of "Your mistakes". */
  async function openExercise({ puzzleId }: NonNullable<TrainSectionDeps['exercise']>): Promise<void> {
    const ticket = ++version;
    mode = 'mistakes';
    busy = true;
    paint();
    try {
      await refreshRating();
      const [[first], list, totals] = await Promise.all([
        deps.source.listPuzzles({ source: 'game', id: puzzleId, limit: 1 }),
        deps.source.listPuzzles({ source: 'game', limit: 200 }),
        deps.source.puzzleCounts(),
      ]);
      if (ticket !== version) return;
      counts = totals;
      pool = first ? [first, ...list.filter((puzzle) => puzzle.id !== first.id)] : list;
      busy = false;
      if (pool.length > 0) startNext(); else paint();
      if (!first) {
        notice = tr('training.puzzles.thatExerciseIsNoLongerStored');
        paint();
      }
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  function startPuzzleState(puzzle: Puzzle): void {
    cancelTransition();
    reviewPly = null;
    rush = null;
    rushSnapshot = null;
    rushTicker?.stop();
    rushTicker = null;
    try {
      solve = startPuzzle(mode === 'mistakes' ? asDrill(puzzle) : puzzle);
      if (mode === 'mistakes') solve.message = tr('training.puzzles.improveOnTheOriginalMoveAs', { value: solve.orientation === 'white' ? tr('summary.white') : tr('summary.black') });
      recorded = false;
      started = false;
      rated = switchedMode() ? ratedIn(switchedMode()!) : true;
      schedule = '';
      notice = '';
      busy = false;
      side.scrollTop = 0;
      if (solve.setupMove) {
        pauseBoard(240, () => {
          if (solve) board.update(solve, false, 0);
        });
      }
      paint();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
      solve = null;
      busy = false;
      paint();
    }
  }

  function startNext(): void {
    if (pool.length === 0) {
      solve = null;
      busy = false;
      notice = tr('training.puzzles.noPuzzlesMatchThisSelectionYet');
      paint();
      return;
    }
    const puzzle = pool[poolIndex % pool.length] as Puzzle;
    poolIndex += 1;
    startPuzzleState(puzzle);
  }

  async function onSolveMove(uci: string): Promise<void> {
    if (!solve || busy || checking || solve.status !== 'active') return;
    started = true;
    notice = '';
    if (mode === 'mistakes') {
      const current = solve;
      checking = true;
      const pending = playUci(current.fen, uci);
      side.innerHTML = sideMarkup();
      if (pending) board.setPosition({ fen: pending.move.after, orientation: current.orientation, lastMove: pending.move });
      try {
        const result = await playDrill(current, uci, target, deps.source);
        if (disposed || solve !== current) return;
        solve = result;
        checking = false;
      } catch (error) {
        if (disposed || solve !== current) return;
        checking = false;
        notice = error instanceof Error ? error.message : String(error);
        paint();
        return;
      }
    } else {
      const current = solve;
      const next = playPuzzleMove(current, uci);
      const step = next.played.at(-1);
      if (next.status === 'failed' && step && next.played.length > current.played.length) {
        checking = true;
        trial = { fen: step.after, orientation: current.orientation, step: { ...step, cls: null } };
        paint(tr('training.grades.checking'));
        const cls = await gradeTrainMove(deps.source, current.fen, step.uci);
        if (disposed || solve !== current) return;
        checking = false;
        trial = null;
        if (isNearMiss(cls)) {
          solve = nearMiss(current, nearMissMessage(current.fen, step.uci, cls, settings()));
          trial = { fen: step.after, orientation: current.orientation, step: { ...step, cls } };
          pauseBoard(NEAR_MISS_MS);
          paint();
          return;
        }
        solve = withGrade(next, cls);
      } else solve = next;
    }
    if (solve.status === 'solved') void recordAttempt(true);
    else if (solve.status === 'failed') void recordAttempt(false);
    else {
      replying = true;
      pauseBoard(600);
    }
    paint();
  }

  async function recordAttempt(solved: boolean): Promise<void> {
    if (!solve || recorded) return;
    recorded = true;
    puzzleTone(solved);
    const current = solve;
    try {
      // After the hint that shows the move, the puzzle was not solved from memory or calculation.
      const result = await deps.source.recordPuzzleAttempt(solve.puzzle.id, solved && !solve.moveShown, mode, rated);
      if (!disposed && solve?.puzzle === current.puzzle && result.due_at) {
        schedule = tr('training.puzzles.returns', { value: formatDayMonth(result.due_at) });
        const status = side.querySelector('[data-puzzle-schedule]');
        if (status) status.textContent = schedule;
      }
      await refreshRating();
      if (!disposed && solve) {
        const rating = side.querySelector('[data-puzzle-rating]');
        const streak = side.querySelector('[data-puzzle-streak]');
        if (rating) rating.textContent = String(Math.round(stats.rating.rating));
        if (streak) streak.textContent = comboLabel(stats.current_streak);
      }
    } catch (error) {
      if (disposed || solve !== current) return;
      notice = tr('training.puzzles.couldNotSaveAttemptStats', { value: error instanceof Error ? error.message : String(error) });
      paint();
    }
  }

  function stopDownloadPoll(): void {
    downloadPoll?.stop();
    downloadPoll = null;
  }

  function watchDownload(): void {
    if (!['downloading', 'importing'].includes(downloadStatus.phase) || downloadPoll !== null) return;
    const poll = startPoll(async () => {
      const status = await deps.source.puzzleDownloadStatus();
      if (disposed || poll.stopped) return false;
      downloadStatus = status;
      paint();
      if (['downloading', 'importing'].includes(downloadStatus.phase)) return true;
      await refreshStats(true);
      stopDownloadPoll();
      if (!disposed) paint();
      return false;
    }, 500, (error) => {
      stopDownloadPoll();
      if (disposed) return;
      notice = tr('training.puzzles.couldNotReadTheDownloadProgress', { value: error instanceof Error ? error.message : String(error) });
      paint();
    });
    downloadPoll = poll;
  }

  async function startDownload(): Promise<void> {
    notice = '';
    downloadStatus = { ...downloadStatus, phase: 'downloading', error: null };
    watchDownload();
    paint();
    try {
      await deps.source.downloadPuzzleDatabase();
      stopDownloadPoll();
      downloadStatus = await deps.source.puzzleDownloadStatus();
      await refreshStats(true);
    } catch (error) {
      if (['downloading', 'importing'].includes(downloadStatus.phase)) downloadStatus = { ...downloadStatus, phase: 'failed' };
      throw error;
    } finally {
      stopDownloadPoll();
      if (!disposed) paint();
    }
  }

  async function removeDownload(): Promise<void> {
    const confirmed = await openConfirmModal({
      title: tr('training.puzzles.removeTheDownloadedPuzzles'),
      text: tr('training.puzzles.theDownloadedLichessPuzzlesAndTheir'),
      confirmLabel: tr('training.puzzles.removePuzzles'),
      danger: true,
    });
    if (!confirmed || disposed) return;
    const removed = await deps.source.removePuzzleDatabase();
    downloadStatus = await deps.source.puzzleDownloadStatus();
    await refreshStats(true);
    if (disposed) return;
    notice = tr('training.puzzles.removedDownloadedPuzzlesTheStarterSet', { value: removed });
    paint();
  }

  async function selectMode(next: Mode): Promise<void> {
    if (mode === next && ((solve && next !== 'themes') || next === 'rush' || next === 'stats')) return;
    const ticket = ++version;
    stopDownloadPoll();
    if (next === 'daily' && solve && (mode === 'rated' || mode === 'mistakes')) beforeDaily = mode;
    mode = next;
    checking = false;
    trial = null;
    pool = [];
    poolIndex = 0;
    cancelTransition();
    reviewPly = null;
    rush = null;
    rushSnapshot = null;
    rushTicker?.stop();
    rushTicker = null;
    solve = null;
    notice = '';
    busy = next !== 'stats';
    paint();
    try {
      if (next === 'rated') {
        await refreshRating();
        const puzzles = await ratedPool(listPuzzles, stats.rating.rating);
        if (ticket !== version) return;
        pool = puzzles;
        startNext();
      } else if (next === 'daily') {
        const puzzle = await deps.source.dailyPuzzle(localDate());
        if (ticket !== version) return;
        if (puzzle) startPuzzleState(puzzle);
        else { notice = tr('training.puzzles.theLocalPuzzleDatabaseIsEmpty'); busy = false; paint(); }
      } else if (next === 'themes') {
        busy = false;
        paint();
      } else if (next === 'mistakes') {
        const [puzzles, totals] = await Promise.all([
          deps.source.listPuzzles({ source: 'game', limit: 200 }), deps.source.puzzleCounts(),
        ]);
        if (ticket !== version) return;
        counts = totals;
        pool = puzzles;
        busy = false;
        if (pool.length > 0) startNext(); else paint();
      } else if (next === 'rush') {
        await refreshRating();
        const puzzles = await rushPool(listPuzzles, stats.rating.rating);
        if (ticket !== version) return;
        pool = puzzles;
        busy = false;
        paint();
      } else if (next === 'database') {
        [info, downloadStatus] = await Promise.all([deps.source.lichessPuzzleInfo(), deps.source.puzzleDownloadStatus()]);
        await refreshStats();
        if (ticket !== version) return;
        busy = false;
        watchDownload();
        paint();
      } else {
        await refreshStats();
        if (ticket !== version) return;
        busy = false;
        paint();
      }
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  async function chooseTheme(theme: string): Promise<void> {
    const ticket = ++version;
    cancelTransition();
    selectedTheme = theme;
    busy = true;
    paint();
    try {
      const puzzles = await themePool(listPuzzles, theme, stats.rating.rating);
      if (ticket !== version) return;
      pool = puzzles;
      poolIndex = 0;
      startNext();
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  async function generateMistakes(): Promise<void> {
    const ticket = ++version;
    cancelTransition();
    busy = true;
    paint();
    try {
      const generated = await deps.source.generatePuzzles(includeOpponent);
      const puzzles = await deps.source.listPuzzles({ source: 'game', limit: 200 });
      await refreshStats();
      if (ticket !== version) return;
      pool = puzzles;
      poolIndex = 0;
      busy = false;
      if (pool.length) startNext();
      notice = generated.generated > 0 ? tr('training.puzzles.builtPuzzlesFromAnalysedGamesNew', { value: generated.generated, value2: generated.games, value3: generated.inserted }) : tr('training.puzzles.noTrainableErrorsFoundAnalyseA');
      paint();
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  function startRush(): void {
    cancelTransition();
    try {
      rush = PuzzleRushSession.start({ puzzles: pool, seed: Date.now(), now: Date.now(), minutes: rushMinutes });
      rushRated = ratedIn('rush');
      solve = null;
      rushSnapshot = rush.snapshot(Date.now());
      rushTicker?.stop();
      rushTicker = new RushTicker(rush, () => Date.now(), (snapshot) => {
        rushSnapshot = snapshot;
        if (disposed || transition !== undefined) return;
        if (snapshot.status === 'finished') paint();
        else {
          // A clock tick must not reset a drag, promotion picker or keyboard focus.
          const clock = side.querySelector('[data-rush-clock]');
          const time = formatClock(snapshot.remainingMs);
          if (clock && clock.textContent !== time) clock.textContent = time;
        }
      });
      rushTicker.start();
      paint();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
      paint();
    }
  }

  function recordRush(puzzleId: string, solved: boolean): void {
    void deps.source.recordPuzzleAttempt(puzzleId, solved, 'rush', rushRated).catch(error => {
      if (!disposed) deps.toast(tr('training.puzzles.couldNotSaveRushAttempt', { value: String(error) }));
    });
  }

  function onRushMove(uci: string): void {
    if (!rush || !rushSnapshot?.current) return;
    const current = rushSnapshot.current;
    try {
      const now = Date.now();
      rushSnapshot = rush.tick(now);
      if (!rushSnapshot.current) { paint(); return; }
      const result = rush.playMove(uci, now);
      if (result.solvedPuzzle || !result.correct) recordRush(current.puzzle.id, result.solvedPuzzle);
      rushSnapshot = rush.snapshot(Date.now());
      if (result.move) {
        const orientation = current.fen.split(' ')[1] === 'w' ? 'white' : 'black';
        board.setPosition({
          fen: result.move.after, orientation, step: result.move, feedback: result.correct ? 'correct' : 'wrong',
        });
        pauseBoard(350);
      } else paint();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
      paint();
    }
  }

  function skipRush(): void {
    if (!rush || !rushSnapshot?.current) return;
    const puzzleId = rushSnapshot.current.puzzle.id;
    const now = Date.now();
    rushSnapshot = rush.tick(now);
    if (!rushSnapshot.current) { paint(); return; }
    rush.skip(now);
    recordRush(puzzleId, false);
    rushSnapshot = rush.snapshot(Date.now());
    paint();
  }

  function statsMarkup(): string {
    const chronological = [...history].reverse();
    const ratings = chronological.map((item) => item.rating_after);
    const min = Math.min(...ratings, 1400);
    const max = Math.max(...ratings, 1600);
    const points = chronological.map((attempt, index) => {
      const x = chronological.length <= 1 ? 160 : 12 + index * (296 / (chronological.length - 1));
      const y = 116 - ((attempt.rating_after - min) / Math.max(1, max - min)) * 96;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    }).join(' ');
    return `<section class="puzzle-stats-view">
      <div class="puzzle-stat-cards"><div><strong>${Math.round(stats.rating.rating)}</strong><span>${tr('training.puzzles.glicko2Rating')}</span></div><div><strong>${formatPercentValue(stats.attempts ? Math.round(stats.solved / stats.attempts * 100) : 0)}</strong><span>${tr('summary.accuracy')}</span></div><div><strong>${stats.current_streak}</strong><span>${tr('training.puzzles.currentStreak')}</span></div><div><strong>${counts.total}</strong><span>${tr('training.puzzles.localPuzzles')}</span></div></div>
      <div class="puzzle-rating-chart"><h2>${tr('training.puzzles.ratingHistory')}</h2>${points ? `<svg viewBox="0 0 320 128" role="img" aria-label="${tr('training.puzzles.puzzleRatingOverAttempts')}"><path d="M12 116H308M12 20V116" class="axis"/><polyline points="${points}" class="rating-line"/></svg>` : `<p>${tr('training.puzzles.yourRatingGraphAppearsAfterThe')}</p>`}</div>
      <div class="puzzle-theme-rates"><h2>${tr('training.puzzles.accuracyByTheme')}</h2>${themeRates.length ? themeRates.slice(0, 10).map((rate) => `<div class="puzzle-theme-rate"><span>${escapeHtml(themeLabel(rate.theme))}</span><div><i style="width:${Math.round(rate.rate * 100)}%"></i></div><strong>${formatPercentValue(Math.round(rate.rate * 100))}</strong><small>${rate.solved}/${rate.attempts}</small></div>`).join('') : `<p>${tr('training.puzzles.solvePuzzlesToMakePerTheme')}</p>`}</div>
    </section>`;
  }

  function drillSettings(): string {
    return `<div class="drill-settings">
      <label>${tr('training.puzzles.acceptMovesRated')}
        <select data-action="target">${Object.entries(targets).map(([key, label]) =>
          `<option value="${key}" ${target === key ? 'selected' : ''}>${label}</option>`).join('')}</select>
      </label>
      <details ${solve ? '' : 'open'}><summary>${tr('training.puzzles.buildFromAnalysedGames')}</summary>
        <p>${tr('training.puzzles.trainInaccuraciesMistakesMissesAndBlunders')}</p>
        <label class="puzzle-check"><input type="checkbox" data-action="include-opponent" ${includeOpponent ? 'checked' : ''}> ${tr('training.puzzles.includeOpponentMistakesWhenBuilding')}</label>
        <button class="btn-primary puzzle-main-action" data-action="generate">${tr('training.puzzles.buildPuzzles')}</button>
        <p class="puzzle-small">${tr('training.puzzles.gamePuzzlesStored', { value: counts.game })}</p>
      </details>
    </div>`;
  }

  function sideMarkup(): string {
    if (checking) return `<div class="puzzle-panel" role="status">${tr('training.puzzles.checkingYourMove')}</div>`;
    if (busy) return `<div class="puzzle-panel"><span class="an-spin"></span><p>${tr('training.puzzles.loadingLocalPuzzles')}</p></div>`;
    if (mode === 'stats') return statsMarkup();
    if (mode === 'database') {
      const active = ['downloading', 'importing'].includes(downloadStatus.phase);
      const total = downloadStatus.total_bytes ?? info?.compressed_size ?? 0;
      const percent = total > 0 ? Math.min(100, Math.round(downloadStatus.downloaded_bytes / total * 100)) : 0;
      return `<section class="puzzle-panel puzzle-database"><p class="eyebrow">${tr('training.puzzles.openDataStoredOnYourDevice')}</p><h2>${tr('training.puzzles.lichessPuzzleDatabase')}</h2><p>${tr('training.puzzles.useThemForResearchCommercialPurpose', { value: escapeHtml(info?.licence ?? 'Creative Commons CC0') })}</p><p class="puzzle-small">${escapeHtml(info?.url ?? downloadStatus.url)}</p><div class="database-counts"><div><strong>${counts.starter}</strong><span>${tr('training.puzzles.bundledStarter')}</span></div><div><strong>${counts.downloaded}</strong><span>${tr('training.puzzles.downloadedPuzzles')}</span></div></div>${active ? `<div class="database-progress"><div><i style="width:${downloadStatus.phase === 'importing' ? 100 : percent}%"></i></div><strong>${downloadStatus.phase === 'importing' ? tr('training.puzzles.verifyingAndImporting') : formatPercentValue(percent)}</strong><span>${tr('training.puzzles.of', { value: formatBytes(downloadStatus.downloaded_bytes), value2: formatBytes(total) })}</span></div>` : `<p>${tr('training.puzzles.fullCompressedDownloadNothingIsDownloaded', { value: formatBytes(info?.compressed_size ?? total) })}</p>`}${downloadStatus.imported ? `<p class="puzzle-small">${tr('training.puzzles.importedInThisRun', { value: downloadStatus.imported, value2: downloadStatus.rejected ? ` ${tr('training.puzzles.rejected', { value: downloadStatus.rejected })}` : '' })}</p>` : ''}${downloadStatus.error ? `<p class="database-error">${escapeHtml(downloadStatus.error)}</p>` : ''}<div class="database-actions">${active ? `<button data-action="download-cancel">${tr('modal.cancel')}</button>` : `<button class="btn-primary" data-action="download-start">${downloadStatus.phase === 'cancelled' || downloadStatus.downloaded_bytes ? tr('training.puzzles.resumeDownload') : tr('training.puzzles.downloadPuzzleDatabase')}</button>`}<button data-action="download-remove" ${counts.downloaded === 0 ? 'disabled' : ''}>${tr('training.puzzles.removeDownloadedData')}</button></div><p class="puzzle-small">${tr('training.puzzles.downloadsResumeFromThePartialFile')}</p></section>`;
    }
    if (mode === 'rush') {
      if (!rushSnapshot) {
        return `<section class="puzzle-panel"><p class="eyebrow">${tr('training.puzzles.threeStrikesNoRepeats')}</p><h2>${tr('training.puzzles.puzzleRush')}</h2><p>${tr('training.puzzles.scoreBySolvingAsManyPuzzles')}</p><div class="rush-lengths">${([3, 5, null] as RushMinutes[]).map((minutes) => `<button data-action="rush-minutes" data-minutes="${minutes ?? 'survival'}" class="${rushMinutes === minutes ? 'is-active' : ''}">${minutes === null ? tr('training.puzzles.survival') : `${minutes} min`}</button>`).join('')}</div>${nextRated()}<button class="btn-primary puzzle-main-action" data-action="rush-start">${tr('training.puzzles.startPuzzleRush')}</button></section>`;
      }
      const current = rushSnapshot.current;
      return `<section class="puzzle-panel rush-panel"><p class="eyebrow">${tr('training.puzzles.puzzleRush')} · <span data-rush-rated>${ratedLabel(rushRated)}</span></p><div class="rush-score"><strong>${rushSnapshot.score}</strong><span>${tr('training.puzzles.points')}</span></div><div class="rush-grid"><div><span>${tr('summary.time')}</span><strong data-rush-clock>${formatClock(rushSnapshot.remainingMs)}</strong></div><div><span>${tr('training.puzzles.strikes')}</span><strong>${rushSnapshot.strikes} / 3</strong></div><div><span>${tr('training.puzzles.solved')}</span><strong>${rushSnapshot.solved}</strong></div><div><span>${tr('training.puzzles.streak')}</span><strong>${rushSnapshot.streak}</strong></div></div>${rushSnapshot.status === 'finished' ? `<h2>${tr('training.puzzles.runComplete')}</h2><p>${rushSnapshot.endReason === 'time' ? tr('training.puzzles.timeIsUp') : rushSnapshot.endReason === 'strikes' ? tr('training.puzzles.threeStrikes') : tr('training.puzzles.noMorePuzzles')}.</p>${nextRated()}<button class="btn-primary puzzle-main-action" data-action="rush-start">${tr('training.puzzles.playAgain')}</button>` : `<p>${current ? tr('training.puzzles.puzzleToMove', { value: rushSnapshot.puzzleIndex + 1, value2: current.fen.split(' ')[1] === 'w' ? tr('summary.white') : tr('summary.black') }) : ''}</p><button data-action="rush-skip">${tr('training.puzzles.skipPuzzleOneStrike')}</button>`}</section>`;
    }
    if (!solve) {
      if (mode === 'themes') {
        return `<section class="puzzle-panel"><p class="eyebrow">${tr('training.puzzles.trainOnePattern')}</p><h2>${tr('training.puzzles.themes')}</h2><p>${tr('training.puzzles.chooseAThemeFromTheLocal')}</p>${nextRated()}<div class="puzzle-theme-grid">${THEMES.map((theme) => `<button data-action="theme" data-theme="${theme}" class="${selectedTheme === theme ? 'is-active' : ''}">${themeLabel(theme)}</button>`).join('')}</div></section>`;
      }
      if (mode === 'mistakes') {
        return `<section class="puzzle-panel"><p class="eyebrow">${tr('training.puzzles.learnFromYourOwnGames')}</p><h2>${tr('training.puzzles.yourMistakes')}</h2><p>${tr('training.puzzles.findAStrongerMoveInA')}</p>${nextRated()}${drillSettings()}</section>`;
      }
      return `<section class="puzzle-panel"><h2>${tr('training.puzzles.puzzles')}</h2><p>${escapeHtml(notice || tr('training.puzzles.chooseAPuzzleToBegin'))}</p></section>`;
    }
    return solvePanel(solve, {
      title: mode === 'daily' ? tr('training.puzzles.daily', { value: localDate() }) : mode === 'themes' ? themeLabel(selectedTheme)
        : mode === 'mistakes' ? tr('training.puzzles.yourMistakes') : tr('training.puzzles.rated'),
      guide: mode === 'rated' ? tr('training.puzzles.guide') : undefined,
      schedule,
      canChangeTheme: mode === 'themes',
      ratedSwitch: switchedMode() ? ratedSwitch(rated, 'data-action="rated"', started) : '',
      stats, settings: settings(), replying, ply: displayedPly(solve),
      drill: mode === 'mistakes' && solve.puzzle.origin ? drillSettings() : '',
    });
  }

  function displayedPly(state: PuzzleSolveState): number {
    return reviewPly ?? state.played.length - Number(replying);
  }

  function paint(announce?: string): void {
    if (disposed) return;
    app.dataset['mode'] = mode;
    host.querySelectorAll<HTMLButtonElement>('button[data-mode]').forEach((button) => button.setAttribute('aria-pressed', String(button.dataset['mode'] === mode)));
    const focused = side.contains(document.activeElement) ? document.activeElement as HTMLElement : null;
    const action = focused?.dataset['action'];
    const typing = focused?.matches('.puzzle-entry input');
    side.innerHTML = sideMarkup();
    // Database mode hides the board column, including its live status region.
    if (mode === 'database') side.prepend(noticeEl);
    else if (!noticeEl.isConnected) app.querySelector('.puzzle-board-column')?.append(noticeEl);
    if (typing && replying) {
      // A replacement disabled input cannot take focus. Restore after the reply.
      side.tabIndex = -1;
      side.focus({ preventScroll: true });
    } else if (typing || focused === side) side.querySelector<HTMLInputElement>('.puzzle-entry input')?.focus({ preventScroll: true });
    else if (action) {
      const match = action === 'step' ? '[data-ply][aria-current="true"]' : `[data-action="${action}"]`;
      side.querySelector<HTMLElement>(match)?.focus({ preventScroll: true });
    }
    noticeEl.textContent = notice;
    noticeEl.classList.toggle('is-error', Boolean(notice && !notice.startsWith('Built')));
    if (announce !== undefined) {
      if (announcement.textContent !== announce) announcement.textContent = announce;
    } else if (!playback?.playing) {
      const summary = side.querySelector('.puzzle-coach')?.textContent?.trim() ?? '';
      if (announcement.textContent !== summary) announcement.textContent = summary;
    }
    if (trial) board.setPosition(trial);
    else if (solve && transition !== undefined && !replying) board.setPosition({ fen: solve.rawFen, orientation: solve.orientation });
    else if (solve) board.update(solve, checking || busy || replying, displayedPly(solve));
    else if (rushSnapshot?.current) {
      const { fen, lastMove } = rushSnapshot.current;
      board.setPosition({ fen, orientation: fen.split(' ')[1] === 'w' ? 'white' : 'black', lastMove, active: true });
    } else board.setPosition({ fen: DEFAULT_POSITION, orientation: 'white' });
    paintCoach();
  }

  /** Ask Coach joins once the solution is out; a failed puzzle can still be retried. */
  function paintCoach(): void {
    if (!solve || busy || checking || (solve.status !== 'solved' && solve.status !== 'revealed')) {
      deps.coach?.hide();
      return;
    }
    const { puzzle, startFen, setupMove, status } = solve;
    deps.coach?.show({
      key: `puzzle:${puzzle.id}`,
      fen: startFen,
      solution: setupMove ? puzzle.moves.slice(1) : puzzle.moves,
      solved: status === 'solved',
      gameId: puzzle.origin?.game_id ?? null,
      ply: puzzle.origin?.ply ?? null,
      again: () => solveAction('retry'),
    });
  }

  function solveAction(action: string, ply = 0): void {
    if (!solve || checking || busy) return;
    if (action === 'hint' && (replying || solve.hint === 'move' || solve.status !== 'active')) return;
    if (action === 'solution' && (solve.status === 'solved' || solve.status === 'revealed')) return;
    if (action === 'step' && (solve.status === 'active' || !Number.isInteger(ply))) return;
    if (action === 'hint' || action === 'solution') started = true;
    cancelTransition();
    reviewPly = null;
    notice = '';
    switch (action) {
      case 'hint': solve = puzzleHint(solve); break;
      case 'solution': {
        solve = showPuzzleSolution(solve);
        void recordAttempt(false);
        const run = playSolution(solve.played.length, stepPlayback);
        playback = run.playing ? run : null;
        reviewPly = run.ply;
        paint(`${tr('training.puzzles.solution')}: ${solve.played.map((m) => m.san).join(' ')}. ${solve.message}`);
        return;
      }
      case 'retry': solve = retryPuzzle(solve); break;
      case 'continue': solve = retryDecision(solve); break;
      case 'step': reviewPly = Math.max(0, Math.min(solve.played.length, ply)); break;
      case 'next': if (mode === 'daily') void selectMode(beforeDaily); else startNext(); return;
    }
    paint();
  }

  async function onClick(event: MouseEvent): Promise<void> {
    const target = (event.target as HTMLElement).closest<HTMLElement>('button[data-mode], button[data-action]');
    if (!target) return;
    const selectedMode = target.dataset['mode'] as Mode | undefined;
    if (selectedMode) { await selectMode(selectedMode); return; }
    if (checking || busy) return;
    switch (target.dataset['action']) {
      case 'sounds': togglePuzzleSounds(); paint(); break;
      case 'grades': toggleTrainGrades(); paint(); break;
      case 'rated': {
        const switched = switchedMode();
        if (!switched || (solve && started)) break;
        toggleRated(switched);
        rated = ratedIn(switched);
        paint();
        break;
      }
      case 'hint': case 'solution': case 'retry': case 'continue': case 'next': case 'step':
        solveAction(target.dataset['action'], Number(target.dataset['ply'])); break;
      case 'themes': await selectMode('themes'); break;
      case 'theme': await chooseTheme(target.dataset['theme'] ?? selectedTheme); break;
      case 'generate': await generateMistakes(); break;
      case 'download-start': await startDownload(); break;
      case 'download-cancel':
        await deps.source.cancelPuzzleDownload();
        downloadStatus = await deps.source.puzzleDownloadStatus();
        if (!disposed) paint();
        break;
      case 'download-remove': await removeDownload(); break;
      case 'rush-start': startRush(); break;
      case 'rush-skip': if (transition === undefined) skipRush(); break;
      case 'rush-minutes': rushMinutes = target.dataset['minutes'] === 'survival' ? null : Number(target.dataset['minutes']) as 3 | 5; paint(); break;
      case 'review-game': cancelTransition(); deps.go({ name: 'review', gameId: target.dataset['gameId'] as string }); break;
    }
  }

  function onKey(event: KeyboardEvent): void {
    if (checking || busy || !solve) return;
    const target = event.target as HTMLElement | null;
    if (target?.matches?.('input, textarea, select') || target?.isContentEditable || target?.closest?.('[role="dialog"], dialog[open]') || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.defaultPrevented || event.repeat || event.isComposing) return;
    const shortcuts: Record<string, string> = { h: 'hint', s: 'solution', r: 'retry', n: 'next' };
    const action = shortcuts[event.key.toLowerCase()];
    if (action) solveAction(action);
    else if (solve.status !== 'active' && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      solveAction('step', displayedPly(solve) + (event.key === 'ArrowLeft' ? -1 : 1));
    } else return;
    event.preventDefault();
  }

  // Aborted on dispose: the host is shared with the other Train sections, so no handler may outlive this screen.
  const listeners = new AbortController();
  const signal = listeners.signal;
  host.addEventListener('click', (event) => {
    if (disposed) return;
    void onClick(event as MouseEvent).catch((error: unknown) => {
      if (disposed) return;
      notice = error instanceof Error ? error.message : String(error);
      paint();
    });
  }, { signal });
  host.addEventListener('submit', event => {
    event.preventDefault();
    if (!solve || checking || busy || replying || solve.status !== 'active') return;
    const input = side.querySelector<HTMLInputElement>('.puzzle-entry input');
    if (!input) return;
    const uci = parsePuzzleInput(solve.fen, input.value);
    if (!uci) {
      noticeEl.textContent = tr('training.puzzles.enterALegalMoveInChess');
      noticeEl.classList.add('is-error');
      input.select();
      return;
    }
    cancelTransition();
    void onSolveMove(uci);
  }, { signal });
  host.addEventListener('change', (event) => {
    if (disposed) return;
    const input = event.target as HTMLSelectElement;
    if (input.dataset['action'] === 'target') {
      const value = input.value;
      if (value === 'good' || value === 'excellent' || value === 'improve') {
        target = value;
        saveTarget(target);
      }
    }
    if ((event.target as HTMLElement).dataset['action'] === 'include-opponent') includeOpponent = (event.target as HTMLInputElement).checked;
  }, { signal });
  window.addEventListener('keydown', onKey, { signal });
  void (deps.exercise ? openExercise(deps.exercise) : initialize());

  return () => {
    disposed = true;
    version += 1;
    cancelTransition();
    listeners.abort();
    stopDownloadPoll();
    rushTicker?.stop();
    board.destroy();
    host.innerHTML = '';
  };
}
