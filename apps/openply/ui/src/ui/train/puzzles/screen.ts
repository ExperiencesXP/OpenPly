import { asDrill, playDrill, readTarget, saveTarget, targets } from '../../../logic/mistakeDrills';
import { DEFAULT_CLASS_LABELS } from '../../../data/types';
import type { AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleDownloadStatus, PuzzleStats, ThemeSolveRate } from '../../../data/puzzleTypes';
import { PuzzleRushSession, RushTicker, type RushMinutes, type RushSnapshot } from '../../../logic/puzzleRush';
import { playPuzzleMove, puzzleHint, retryPuzzle, showPuzzleSolution, startPuzzle, type PuzzleSolveState } from '../../../logic/puzzles';
import { escapeHtml, icons } from '../../icons';
import type { TrainSectionDeps } from '../registry';
import { PuzzleBoard } from './board';
import { startPoll, type Poller } from './poll';

type Mode = 'rated' | 'rush' | 'themes' | 'daily' | 'mistakes' | 'stats' | 'database';
const MODES: { id: Mode; label: string }[] = [
  { id: 'rated', label: 'Rated' }, { id: 'rush', label: 'Puzzle Rush' }, { id: 'themes', label: 'Themes' },
  { id: 'daily', label: 'Daily' }, { id: 'mistakes', label: 'Your mistakes' }, { id: 'stats', label: 'Stats' }, { id: 'database', label: 'Database' },
];
const THEMES = ['fork', 'pin', 'skewer', 'hangingPiece', 'mateIn1', 'mateIn2', 'backRankMate', 'discoveredAttack', 'deflection', 'trappedPiece', 'sacrifice', 'endgame'];
const DEFAULT_STATS: PuzzleStats = { rating: { rating: 1500, deviation: 200, volatility: 0.06 }, attempts: 0, solved: 0, current_streak: 0 };

function localDate(): string {
  const date = new Date();
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}
function themeLabel(theme: string): string {
  return theme.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, (letter) => letter.toUpperCase());
}
function formatClock(ms: number | null): string {
  if (ms === null) return 'Survival';
  const seconds = Math.ceil(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}
function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1_000) return `${(bytes / 1_000).toFixed(1)} kB`;
  return `${bytes} B`;
}
function lastUci(played: { uci: string }[]): { from: string; to: string } | null {
  const uci = played.at(-1)?.uci;
  return uci ? { from: uci.slice(0, 2), to: uci.slice(2, 4) } : null;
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
  let rushFeedback: 'correct' | 'wrong' | null = null;
  let rushLastMove: { from: string; to: string } | null = null;

  host.innerHTML = `
    <div class="puzzles-app" data-mode="rated">
      <div class="puzzle-modebar" role="group" aria-label="Puzzle modes">${MODES.map((item) => `<button class="puzzle-mode" data-mode="${item.id}" aria-pressed="${item.id === mode}">${item.label}</button>`).join('')}</div>
      <div class="puzzle-stage">
        <div class="puzzle-board-column"><div class="puzzle-board-box" aria-label="Puzzle board"></div><div class="puzzle-notice" role="status" aria-live="polite"></div></div>
        <aside class="puzzle-side" aria-label="Puzzle controls and details"></aside>
      </div>
    </div>`;
  const app = host.querySelector<HTMLElement>('.puzzles-app') as HTMLElement;
  const side = host.querySelector<HTMLElement>('.puzzle-side') as HTMLElement;
  const noticeEl = host.querySelector<HTMLElement>('.puzzle-notice') as HTMLElement;
  const board = new PuzzleBoard(host.querySelector<HTMLElement>('.puzzle-board-box') as HTMLElement, (uci) => {
    if (rush) onRushMove(uci);
    else onSolveMove(uci);
  });

  async function refreshStats(): Promise<void> {
    try {
      [stats, history, themeRates, counts] = await Promise.all([
        deps.source.puzzleStats(), deps.source.puzzleHistory(100), deps.source.puzzleThemeRates(), deps.source.puzzleCounts(),
      ]);
    } catch { /* Keep the last good stats while the current puzzle remains playable. */ }
  }

  async function initialize(): Promise<void> {
    const ticket = ++version;
    busy = true;
    paint();
    try {
      await refreshStats();
      const initial = await deps.source.listPuzzles({ limit: 200 });
      if (ticket !== version) return;
      pool = initial;
      pool.sort((a, b) => Math.abs(a.rating - stats.rating.rating) - Math.abs(b.rating - stats.rating.rating));
      if (disposed) return;
      startNext();
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  function startPuzzleState(puzzle: Puzzle): void {
    rush = null;
    rushSnapshot = null;
    rushTicker?.stop();
    rushTicker = null;
    try {
      solve = startPuzzle(mode === 'mistakes' ? asDrill(puzzle) : puzzle);
      if (mode === 'mistakes') solve.message = `Improve on the original move as ${solve.orientation === 'white' ? 'White' : 'Black'}.`;
      recorded = false;
      notice = '';
      busy = false;
      paint();
      if (solve.setupMove) board.showSetup(solve);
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
      notice = 'No puzzles match this selection yet.';
      paint();
      return;
    }
    const puzzle = pool[poolIndex % pool.length] as Puzzle;
    poolIndex += 1;
    startPuzzleState(puzzle);
  }

  async function onSolveMove(uci: string): Promise<void> {
    if (!solve || busy || checking || solve.status !== 'active') return;
    if (mode === 'mistakes') {
      const current = solve;
      checking = true;
      notice = '';
      paint();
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
    } else solve = playPuzzleMove(solve, uci);
    if (solve.status === 'solved') void recordAttempt(true);
    else if (solve.status === 'failed') void recordAttempt(false);
    paint();
  }

  async function recordAttempt(solved: boolean): Promise<void> {
    if (!solve || recorded) return;
    recorded = true;
    try {
      await deps.source.recordPuzzleAttempt(solve.puzzle.id, solved, mode);
      await refreshStats();
      if (!disposed) paint();
    } catch (error) {
      notice = `Could not save attempt stats: ${error instanceof Error ? error.message : String(error)}`;
    }
  }

  function stopDownloadPoll(): void {
    downloadPoll?.stop();
    downloadPoll = null;
  }

  function watchDownload(): void {
    if (!['downloading', 'importing'].includes(downloadStatus.phase) || downloadPoll !== null) return;
    downloadPoll = startPoll(async () => {
      const status = await deps.source.puzzleDownloadStatus();
      if (disposed) return false;
      downloadStatus = status;
      paint();
      if (['downloading', 'importing'].includes(downloadStatus.phase)) return true;
      stopDownloadPoll();
      await refreshStats();
      if (!disposed) paint();
      return false;
    }, 500, (error) => {
      if (disposed) return;
      notice = `Could not read the download progress: ${error instanceof Error ? error.message : String(error)}`;
      paint();
    });
  }

  async function startDownload(): Promise<void> {
    downloadStatus = { ...downloadStatus, phase: 'downloading', error: null };
    watchDownload();
    paint();
    try {
      await deps.source.downloadPuzzleDatabase();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
    }
    downloadStatus = await deps.source.puzzleDownloadStatus();
    await refreshStats();
    stopDownloadPoll();
    if (!disposed) paint();
  }

  async function removeDownload(): Promise<void> {
    if (!window.confirm('Remove the downloaded Lichess puzzles and archive file? The 300 starter puzzles stay available.')) return;
    const removed = await deps.source.removePuzzleDatabase();
    downloadStatus = await deps.source.puzzleDownloadStatus();
    await refreshStats();
    notice = `Removed ${removed} downloaded puzzles. The starter set is unchanged.`;
    paint();
  }

  async function selectMode(next: Mode): Promise<void> {
    if (mode === next && (solve || next === 'rush' || next === 'stats')) return;
    const ticket = ++version;
    stopDownloadPoll();
    mode = next;
    checking = false;
    pool = [];
    poolIndex = 0;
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
        const puzzles = await deps.source.listPuzzles({ limit: 200 });
        if (ticket !== version) return;
        pool = puzzles;
        startNext();
      } else if (next === 'daily') {
        const puzzle = await deps.source.dailyPuzzle(localDate());
        if (ticket !== version) return;
        if (puzzle) startPuzzleState(puzzle);
        else { notice = 'The local puzzle database is empty.'; busy = false; paint(); }
      } else if (next === 'themes') {
        busy = false;
        paint();
      } else if (next === 'mistakes') {
        const puzzles = await deps.source.listPuzzles({ source: 'game', limit: 200 });
        if (ticket !== version) return;
        pool = puzzles;
        busy = false;
        if (pool.length > 0) startNext(); else paint();
      } else if (next === 'rush') {
        const puzzles = await deps.source.listPuzzles({ limit: 200 });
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
    selectedTheme = theme;
    busy = true;
    paint();
    try {
      const puzzles = await deps.source.listPuzzles({ theme, limit: 200 });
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
      notice = generated.generated > 0 ? `Built ${generated.generated} puzzles from ${generated.games} analysed games. ${generated.inserted} new.` : 'No trainable errors found. Analyse a game first.';
      paint();
    } catch (error) {
      if (ticket !== version) return;
      notice = error instanceof Error ? error.message : String(error);
      busy = false;
      paint();
    }
  }

  function startRush(): void {
    try {
      rush = PuzzleRushSession.start({ puzzles: pool, seed: Date.now(), now: Date.now(), minutes: rushMinutes });
      solve = null;
      rushSnapshot = rush.snapshot(Date.now());
      rushFeedback = null;
      rushLastMove = null;
      rushTicker = new RushTicker(rush, () => Date.now(), (snapshot) => {
        rushSnapshot = snapshot;
        if (!disposed) paint();
      });
      rushTicker.start();
      paint();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
      paint();
    }
  }

  function onRushMove(uci: string): void {
    if (!rush || !rushSnapshot?.current) return;
    const puzzleId = rushSnapshot.current.puzzle.id;
    try {
      const result = rush.playMove(uci, Date.now());
      rushFeedback = result.correct ? 'correct' : 'wrong';
      rushLastMove = { from: uci.slice(0, 2), to: uci.slice(2, 4) };
      if (result.solvedPuzzle || !result.correct) void deps.source.recordPuzzleAttempt(puzzleId, result.solvedPuzzle, 'rush');
      rushSnapshot = rush.snapshot(Date.now());
      paint();
    } catch (error) {
      notice = error instanceof Error ? error.message : String(error);
      paint();
    }
  }

  function skipRush(): void {
    if (!rush || !rushSnapshot?.current) return;
    const puzzleId = rushSnapshot.current.puzzle.id;
    rush.skip(Date.now());
    rushFeedback = 'wrong';
    void deps.source.recordPuzzleAttempt(puzzleId, false, 'rush');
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
      <div class="puzzle-stat-cards"><div><strong>${Math.round(stats.rating.rating)}</strong><span>Glicko-2 rating</span></div><div><strong>${stats.attempts ? Math.round(stats.solved / stats.attempts * 100) : 0}%</strong><span>Accuracy</span></div><div><strong>${stats.current_streak}</strong><span>Current streak</span></div><div><strong>${counts.total}</strong><span>Local puzzles</span></div></div>
      <div class="puzzle-rating-chart"><h2>Rating history</h2>${points ? `<svg viewBox="0 0 320 128" role="img" aria-label="Puzzle rating over attempts"><path d="M12 116H308M12 20V116" class="axis"/><polyline points="${points}" class="rating-line"/></svg>` : '<p>Your rating graph appears after the first attempt.</p>'}</div>
      <div class="puzzle-theme-rates"><h2>Accuracy by theme</h2>${themeRates.length ? themeRates.slice(0, 10).map((rate) => `<div class="puzzle-theme-rate"><span>${escapeHtml(themeLabel(rate.theme))}</span><div><i style="width:${Math.round(rate.rate * 100)}%"></i></div><strong>${Math.round(rate.rate * 100)}%</strong><small>${rate.solved}/${rate.attempts}</small></div>`).join('') : '<p>Solve puzzles to make per-theme rates queryable here and for Insights.</p>'}</div>
    </section>`;
  }

  function drillSettings(): string {
    return `<div class="drill-settings">
      <label>Accept moves rated
        <select data-action="target">${Object.entries(targets).map(([key, label]) =>
          `<option value="${key}" ${target === key ? 'selected' : ''}>${label}</option>`).join('')}</select>
      </label>
      <details ${solve ? '' : 'open'}><summary>Build from analysed games</summary>
        <p>Train inaccuracies, mistakes, misses and blunders, including defensive positions.</p>
        <label class="puzzle-check"><input type="checkbox" data-action="include-opponent" ${includeOpponent ? 'checked' : ''}> Include opponent mistakes when building</label>
        <button class="btn-primary puzzle-main-action" data-action="generate">Build puzzles</button>
        <p class="puzzle-small">${counts.game} game puzzles stored</p>
      </details>
    </div>`;
  }

  function sideMarkup(): string {
    if (checking) return '<div class="puzzle-panel" role="status">Checking your move…</div>';
    if (busy) return '<div class="puzzle-panel"><span class="an-spin"></span><p>Loading local puzzles…</p></div>';
    if (mode === 'stats') return statsMarkup();
    if (mode === 'database') {
      const active = ['downloading', 'importing'].includes(downloadStatus.phase);
      const total = downloadStatus.total_bytes ?? info?.compressed_size ?? 0;
      const percent = total > 0 ? Math.min(100, Math.round(downloadStatus.downloaded_bytes / total * 100)) : 0;
      return `<section class="puzzle-panel puzzle-database"><p class="eyebrow">Open data, stored on your device</p><h2>Lichess puzzle database</h2><p>${escapeHtml(info?.licence ?? 'Creative Commons CC0')} Use them for research, commercial purpose, publication, anything you like.</p><p class="puzzle-small">${escapeHtml(info?.url ?? downloadStatus.url)}</p><div class="database-counts"><div><strong>${counts.starter}</strong><span>bundled starter</span></div><div><strong>${counts.downloaded}</strong><span>downloaded puzzles</span></div></div>${active ? `<div class="database-progress"><div><i style="width:${downloadStatus.phase === 'importing' ? 100 : percent}%"></i></div><strong>${downloadStatus.phase === 'importing' ? 'Verifying and importing…' : `${percent}%`}</strong><span>${formatBytes(downloadStatus.downloaded_bytes)} of ${formatBytes(total)}</span></div>` : `<p>Full compressed download: ${formatBytes(info?.compressed_size ?? total)}. Nothing is downloaded until you ask.</p>`}${downloadStatus.imported ? `<p class="puzzle-small">${downloadStatus.imported} imported in this run${downloadStatus.rejected ? ` · ${downloadStatus.rejected} rejected` : ''}</p>` : ''}${downloadStatus.error ? `<p class="database-error">${escapeHtml(downloadStatus.error)}</p>` : ''}<div class="database-actions">${active ? '<button data-action="download-cancel">Cancel</button>' : `<button class="btn-primary" data-action="download-start">${downloadStatus.phase === 'cancelled' || downloadStatus.downloaded_bytes ? 'Resume download' : 'Download puzzle database'}</button>`}<button data-action="download-remove" ${counts.downloaded === 0 ? 'disabled' : ''}>Remove downloaded data</button></div><p class="puzzle-small">Downloads resume from the partial file. Cancellation keeps completed bytes. Import verifies CSV structure and every move before indexing ratings and themes.</p></section>`;
    }
    if (mode === 'rush') {
      if (!rushSnapshot) {
        return `<section class="puzzle-panel"><p class="eyebrow">Three strikes. No repeats.</p><h2>Puzzle Rush</h2><p>Score by solving as many puzzles as you can. Survival keeps the three strikes but removes the clock.</p><div class="rush-lengths">${([3, 5, null] as RushMinutes[]).map((minutes) => `<button data-action="rush-minutes" data-minutes="${minutes ?? 'survival'}" class="${rushMinutes === minutes ? 'is-active' : ''}">${minutes === null ? 'Survival' : `${minutes} min`}</button>`).join('')}</div><button class="btn-primary puzzle-main-action" data-action="rush-start">Start Puzzle Rush</button></section>`;
      }
      const current = rushSnapshot.current;
      return `<section class="puzzle-panel rush-panel"><p class="eyebrow">Puzzle Rush</p><div class="rush-score"><strong>${rushSnapshot.score}</strong><span>points</span></div><div class="rush-grid"><div><span>Time</span><strong>${formatClock(rushSnapshot.remainingMs)}</strong></div><div><span>Strikes</span><strong>${rushSnapshot.strikes} / 3</strong></div><div><span>Solved</span><strong>${rushSnapshot.solved}</strong></div><div><span>Streak</span><strong>${rushSnapshot.streak}</strong></div></div>${rushSnapshot.status === 'finished' ? `<h2>Run complete</h2><p>${rushSnapshot.endReason === 'time' ? 'Time is up' : rushSnapshot.endReason === 'strikes' ? 'Three strikes' : 'No more puzzles'}.</p><button class="btn-primary puzzle-main-action" data-action="rush-start">Play again</button>` : `<p>${current ? `Puzzle ${rushSnapshot.puzzleIndex + 1}. Find the best move.` : ''}</p><button data-action="rush-skip">Skip puzzle (one strike)</button>`}</section>`;
    }
    if (!solve) {
      if (mode === 'themes') {
        return `<section class="puzzle-panel"><p class="eyebrow">Train one pattern</p><h2>Themes</h2><p>Choose a theme from the local database.</p><div class="puzzle-theme-grid">${THEMES.map((theme) => `<button data-action="theme" data-theme="${theme}" class="${selectedTheme === theme ? 'is-active' : ''}">${themeLabel(theme)}</button>`).join('')}</div></section>`;
      }
      if (mode === 'mistakes') {
        return `<section class="puzzle-panel"><p class="eyebrow">Learn from your own games</p><h2>Your mistakes</h2><p>Find a stronger move in a position you played.</p>${drillSettings()}</section>`;
      }
      return `<section class="puzzle-panel"><h2>Puzzles</h2><p>${escapeHtml(notice || 'Choose a puzzle to begin.')}</p></section>`;
    }
    const puzzle = solve.puzzle;
    const finished = solve.status !== 'active';
    const origin = puzzle.origin;
    const drill = mode === 'mistakes' && origin;
    const moveList = solve.played.length ? solve.played.map((move, index) => `<li><span>${index % 2 === 0 ? `${Math.floor(index / 2) + 1}.` : ''}</span>${escapeHtml(move.san)}</li>`).join('') : '<li class="is-empty">Your line appears here.</li>';
    return `<section class="puzzle-panel" data-feedback="${solve.feedback ?? ''}">
      <p class="eyebrow">${mode === 'daily' ? `Daily · ${localDate()}` : mode === 'themes' ? themeLabel(selectedTheme) : mode === 'mistakes' ? 'Your mistakes' : 'Rated puzzles'}</p>
      ${drill ? `<p class="drill-original">Original grade · <strong>${DEFAULT_CLASS_LABELS[drill.mistake_class]}</strong></p>`
        : `<div class="puzzle-rating"><strong>${Math.round(stats.rating.rating)}</strong><span>Your rating</span></div>`}
      <h2>${escapeHtml(solve.message)}</h2>
      ${origin ? `<button class="puzzle-origin" data-action="review-game" data-game-id="${escapeHtml(origin.game_id)}">From your game vs ${escapeHtml(origin.opponent)}, move ${Math.ceil(origin.ply / 2)} ${icons.chevronRight(14)}</button>` : `<p class="puzzle-small">${puzzle.source === 'lichess_starter' ? 'Lichess CC0 starter set' : 'Lichess CC0 database'} · stored locally</p>`}
      <div class="puzzle-controls">
        <button data-action="hint" ${finished ? 'disabled' : ''}>${icons.bulb(16)} ${solve.hint === 'piece' ? 'Show move' : 'Hint'}</button>
        <button data-action="solution" ${finished ? 'disabled' : ''}>${icons.eye(16)} Show solution</button>
        <button data-action="retry">${icons.retry(16)} Retry</button>
        <button class="btn-primary" data-action="next">Next ${icons.chevronRight(16)}</button>
      </div>
      ${drill ? drillSettings() : ''}
      <div class="puzzle-line"><h3>${drill && solve.status !== 'revealed' ? 'Your move' : 'Solution line'}</h3><ol>${moveList}</ol></div>
      ${finished && !drill ? `<div class="puzzle-reveal"><strong>${puzzle.rating}</strong><span>puzzle rating</span><div>${puzzle.themes.slice(0, 6).map((theme) => `<span class="puzzle-theme-chip">${escapeHtml(themeLabel(theme))}</span>`).join('')}</div></div>` : ''}
    </section>`;
  }

  function paint(): void {
    if (disposed) return;
    app.dataset['mode'] = mode;
    host.querySelectorAll<HTMLButtonElement>('button[data-mode]').forEach((button) => button.setAttribute('aria-pressed', String(button.dataset['mode'] === mode)));
    side.innerHTML = sideMarkup();
    noticeEl.textContent = notice;
    noticeEl.classList.toggle('is-error', Boolean(notice && !notice.startsWith('Built')));
    if (solve) board.update(solve, checking || busy);
    else if (rushSnapshot?.current) board.updateRush(rushSnapshot.current.fen, rushLastMove ?? lastUci(rushSnapshot.current.played), rushSnapshot.status === 'running', rushFeedback);
  }

  async function onClick(event: MouseEvent): Promise<void> {
    const target = (event.target as HTMLElement).closest<HTMLElement>('button[data-mode], button[data-action]');
    if (!target) return;
    const selectedMode = target.dataset['mode'] as Mode | undefined;
    if (selectedMode) { await selectMode(selectedMode); return; }
    if (checking || busy) return;
    switch (target.dataset['action']) {
      case 'hint': if (solve) { solve = puzzleHint(solve); paint(); } break;
      case 'solution': if (solve) { void recordAttempt(false); solve = showPuzzleSolution(solve); paint(); } break;
      case 'retry': if (solve) { solve = retryPuzzle(solve); paint(); } break;
      case 'next': if (mode === 'daily') await selectMode('rated'); else startNext(); break;
      case 'theme': await chooseTheme(target.dataset['theme'] ?? selectedTheme); break;
      case 'generate': await generateMistakes(); break;
      case 'download-start': await startDownload(); break;
      case 'download-cancel': await deps.source.cancelPuzzleDownload(); downloadStatus = await deps.source.puzzleDownloadStatus(); paint(); break;
      case 'download-remove': await removeDownload(); break;
      case 'rush-start': startRush(); break;
      case 'rush-skip': skipRush(); break;
      case 'rush-minutes': rushMinutes = target.dataset['minutes'] === 'survival' ? null : Number(target.dataset['minutes']) as 3 | 5; paint(); break;
      case 'review-game': deps.go({ name: 'review', gameId: target.dataset['gameId'] as string }); break;
    }
  }

  function onKey(event: KeyboardEvent): void {
    if (checking || busy || !solve) return;
    if ((event.target as HTMLElement).matches('input, textarea, select') || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key.toLowerCase() === 'h' && solve) solve = puzzleHint(solve);
    else if (event.key.toLowerCase() === 'r' && solve) solve = retryPuzzle(solve);
    else if (event.key.toLowerCase() === 's' && solve) { void recordAttempt(false); solve = showPuzzleSolution(solve); }
    else if (event.key.toLowerCase() === 'n') {
      if (mode === 'daily') void selectMode('rated');
      else startNext();
    }
    else return;
    event.preventDefault();
    paint();
  }

  // Aborted on dispose: the host is shared with the other Train sections, so no handler may outlive this screen.
  const listeners = new AbortController();
  const signal = listeners.signal;
  host.addEventListener('click', (event) => { if (!disposed) void onClick(event as MouseEvent); }, { signal });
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
  void initialize();

  return () => {
    disposed = true;
    version += 1;
    listeners.abort();
    stopDownloadPoll();
    rushTicker?.stop();
    board.destroy();
    host.innerHTML = '';
  };
}
