import { toggleTrainGrades, trainGradesOn } from '../../../logic/trainGrades';
import { localizeError } from '../../../i18n/errors';
import { formatDecimal, formatNumber, formatPercentValue, t as tr, tn } from '../../../i18n';
import type {
  ConversionChallenge,
  EngineOpponent,
  EngineStrength,
  OpeningRepertoire,
  PracticeGameInput,
  PracticeLesson,
  PracticeMistake,
  PracticeOverview,
} from '../../../data/appTypes';
import type { Color, GameOrigin, MoveClass } from '../../../data/types';
import {
  availableMode,
  DEPTH,
  engineOpponent,
  readPracticeOpponent,
  TIME_MS,
  writePracticeOpponent,
  type PracticeOpponentPrefs,
  type StrengthMode,
} from '../../../data/practicePrefs';
import { playUci } from '../../../data/chessutil';
import { formatClock } from '../../../logic/clock';
import { PracticeSession } from '../../../logic/practice';
import { MAX_REPERTOIRE_NAME_LEN } from '../../../logic/practicePreview';
import { RepertoireDrill, repertoireScore } from '../../../logic/practiceRepertoire';
import { parseRoute } from '../../../logic/router';
import { DEFAULT_MAIA_MODEL_ID, findMaiaModel, maiaModelBytes } from '../../../maia/catalog';
import { getSharedMaiaClient, type MaiaClient } from '../../../maia/client';
import { exposeDebugGlobals } from '../../debugGlobals';
import { classLabel } from '../../format';
import { icons } from '../../icons';
import { openRenameModal, openWarningModal } from '../../modal';
import type { TrainSectionDeps } from '../registry';
import { keepTabInView } from '../../tabs';
import { lessonCategory, lessonText } from './lessonText';
import { PracticeBoard } from './board';
import { PracticeGamePicker } from './gamePicker';

export type PracticeLaunchDetail = {
  repertoireId?: string;
  lessonId?: string;
  fen?: string;
  userColor?: Color;
  gameId?: string;
  ply?: number;
  rating?: number | null;
  coachMode?: boolean;
  conversionChallenge?: ConversionChallenge;
};

type HomeTab = 'endgames' | 'openings' | 'conversions' | 'position' | 'progress';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const MAIA_RATINGS = [800, 1000, 1100, 1200, 1400, 1500, 1600, 1800, 2000, 2200];

function text(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char] as string);
}

function goal(lesson: PracticeLesson): string {
  if (lesson.goal.kind === 'mate_in') return tr('training.practice.mateIn', { value: lesson.goal.moves });
  return lesson.goal.kind === 'draw' ? tr('training.practice.draw') : tr('training.practice.win');
}

function opponentLabel(strength: EngineOpponent['strength']): string {
  if (strength.kind === 'elo') return `Stockfish ${strength.value} Elo`;
  return strength.kind === 'skill' ? tr('training.practice.stockfishSkill', { value: strength.value }) : tr('training.practice.fullStrengthStockfish');
}

function seconds(ms: number): string {
  return formatNumber(ms / 1000, { style: 'unit', unit: 'second' });
}

function ratingLabel(rating: number | null, maiaReady: boolean): string {
  if (rating == null) return tr('training.practice.fullStrengthStockfish');
  if (maiaReady && rating >= 800 && rating <= 2200) return `Maia-2 ${rating} Elo`;
  return tr('training.practice.ratedStockfishFallback', { value: rating });
}

/** The engine's better move for a mistake, in SAN: read in the position the mistake was played from. */
export function betterSan(session: Pick<PracticeSession, 'initialFen' | 'moves'>, mistake: PracticeMistake): string | null {
  let fen = session.initialFen;
  for (const move of session.moves.slice(0, mistake.ply - 1)) {
    const next = playUci(fen, move.uci);
    if (!next) return null;
    fen = next.chess.fen();
  }
  return mistake.best_uci ? playUci(fen, mistake.best_uci)?.move.san ?? null : null;
}

/** The saved game's id from the finished session, when the game was saved. */
function reviewGameId(review: PracticeSession['review']): string {
  return typeof review?.game_id === 'string' ? review.game_id.trim() : '';
}

/** The mini review after a practice game, with links back into Review when the game was saved. */
export function miniReviewHtml(
  session: Pick<PracticeSession, 'initialFen' | 'moves' | 'review'>,
  gradeName: (cls: MoveClass) => string,
): string {
  const review = session.review;
  if (!review) return '';
  const gameId = reviewGameId(review);
  const mistakes = review.mistakes.map((mistake) => {
    const body = `<span>${mistake.ply}. ${text(mistake.san)}</span><b>${text(gradeName(mistake.class))}</b><small>${tr('training.practice.best', { value: text(betterSan(session, mistake) ?? '—') })}</small>`;
    return gameId
      ? `<button type="button" class="practice-mistake practice-mistake-link" data-action="open-mistake" data-ply="${mistake.ply}" title="${tr('training.practice.openInReview')}">${body}<span class="sr-only">${tr('training.practice.openInReview')}</span></button>`
      : `<div class="practice-mistake">${body}</div>`;
  }).join('');
  const open = gameId
    ? `<button type="button" class="btn btn-primary wide practice-open-review" data-action="open-review">${tr('training.practice.openInReview')}</button>`
    : '';
  return `<section class="practice-review"><p class="practice-kicker">${tr('training.practice.miniREVIEW')}</p><div class="practice-accuracy"><strong>${review.accuracy == null ? '—' : formatPercentValue(review.accuracy, 1)}</strong><span>${tr('training.practice.accuracy')}</span></div><p>${tn('training.practice.mistakesToRevisitSavedAs', review.mistakes.length)}</p>${mistakes}${open}</section>`;
}

function fmtMb(bytes: number): string {
  return `${formatDecimal(bytes / 1_000_000, 1)} MB`;
}

function fmtIncrement(ms: number): string {
  if (ms <= 0) return '+0s';
  const sec = ms / 1000;
  return `+${Number.isInteger(sec) ? sec : formatDecimal(sec, 1)}s`;
}

/** Train > Practice. Library, Summary, and Analysis can launch with `window.dispatchEvent(new CustomEvent(
 * 'openply:practice', { detail: { fen, gameId, ply, lessonId, conversionChallenge } }))` after opening #/train/practice. */
export class PracticeView {
  session: PracticeSession | null = null;
  drill: RepertoireDrill | null = null;

  private tab: HomeTab = 'endgames';
  private lessons: PracticeLesson[] = [];
  private overview: PracticeOverview | null = null;
  private repertoires: OpeningRepertoire[] = [];
  private conversionChallenges: ConversionChallenge[] = [];
  private board: PracticeBoard | null = null;
  private ready: Promise<void> | null = null;
  private disposed = false;
  private busy = false;
  private tablebaseEnabled = false;
  private useMaia = true;
  private playCoachEnabled = false;
  private playCoachVoice = false;
  private opponentPrefs: PracticeOpponentPrefs = readPracticeOpponent();
  /** What the engine offers: null until it is asked, and again after it could not be asked. */
  private engineStrength: EngineStrength | null = null;
  private engineStrengthError: string | null = null;
  private engineStrengthRequest: Promise<void> | null = null;
  private statsRepertoire: OpeningRepertoire | null = null;
  private statsHtml = `<p class="practice-muted">${tr('training.practice.enterAPositionToSeeYour')}</p>`;
  private readonly maia: MaiaClient;
  private gamePicker: PracticeGamePicker | null = null;
  private unsubscribeMaia: (() => void) | null = null;
  private clockTimer: ReturnType<typeof setInterval> | null = null;
  private lastSpokenNudgePly: number | null = null;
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
    maia?: MaiaClient,
  ) {
    this.maia = maia ?? getSharedMaiaClient();
    const signal = this.listeners.signal;
    host.addEventListener('click', (event) => { if (!this.disposed) void this.click(event); }, { signal });
    host.addEventListener('change', (event) => { if (!this.disposed) void this.change(event); }, { signal });
    host.addEventListener('input', (event) => { if (!this.disposed) this.input(event); }, { signal });
    window.addEventListener('openply:practice', this.onCustomLaunch, { signal });
    if (typeof document !== 'undefined') {
      document.addEventListener('click', (event) => {
        const target = event.target as HTMLElement | null;
        this.host.querySelectorAll<HTMLDetailsElement>('details.train-item-more[open]').forEach((menu) => {
          if (!target || !menu.contains(target)) menu.open = false;
        });
      }, { signal });
      document.addEventListener('keydown', (event) => {
        if (event.key !== 'Escape') return;
        const openMenu = this.host.querySelector<HTMLDetailsElement>('details.train-item-more[open]');
        if (!openMenu) return;
        openMenu.open = false;
        openMenu.querySelector<HTMLElement>('summary')?.focus();
      }, { signal });
    }
    this.unsubscribeMaia = this.maia.onChange(() => {
      if (this.disposed) return;
      if (!this.session && !this.drill) this.renderHome();
    });
    // A console handle for development and the browser preview only, never in the desktop app.
    if (exposeDebugGlobals()) (window as unknown as { openplyPractice: PracticeView }).openplyPractice = this;
  }

  start(): Promise<void> {
    this.ready = this.load();
    return this.ready;
  }

  private async load(): Promise<void> {
    this.host.innerHTML = `<section class="practice-home"><p class="practice-loading">${tr('training.practice.loadingPractice')}</p></section>`;
    try {
      const [lessons, overview, repertoires, enabled, conversions] = await Promise.all([
        this.deps.source.practiceLessons(),
        this.deps.source.practiceOverview(),
        this.deps.source.practiceRepertoires(),
        this.deps.source.practiceTablebaseEnabled(),
        this.deps.source.practiceConversionChallenges?.(100).catch(() => []) ?? Promise.resolve([]),
      ]);
      void this.maia.refreshStatus();
      if (this.disposed) return;
      this.lessons = lessons;
      this.overview = overview;
      this.repertoires = repertoires;
      this.tablebaseEnabled = enabled;
      this.conversionChallenges = conversions;
      if (!this.session && !this.drill) this.renderHome();
    } catch (error) {
      this.fail(error);
    }
  }

  dispose(): void {
    this.disposed = true;
    this.gamePicker?.dispose();
    this.gamePicker = null;
    this.stopClockLoop();
    this.session?.clock?.pause();
    this.deps.stopSpeech?.();
    this.deps.coach?.hide();
    this.unsubscribeMaia?.();
    this.unsubscribeMaia = null;
    this.listeners.abort();
    this.board?.dispose();
    this.board = null;
    if ((window as unknown as { openplyPractice?: PracticeView }).openplyPractice === this) {
      delete (window as unknown as { openplyPractice?: PracticeView }).openplyPractice;
    }
  }

  private stopClockLoop(): void {
    if (this.clockTimer != null) {
      clearInterval(this.clockTimer);
      this.clockTimer = null;
    }
  }

  private startClockLoop(): void {
    this.stopClockLoop();
    if (!this.session?.clock) return;
    this.clockTimer = setInterval(() => {
      if (this.disposed || !this.session?.clock) {
        this.stopClockLoop();
        return;
      }
      const snap = this.session.tickClock();
      this.paintClocks();
      if (snap?.flagged && !this.busy) {
        this.stopClockLoop();
        void this.finishSession();
      }
    }, 100);
  }

  private async finishSession(): Promise<void> {
    const session = this.session;
    if (!session || this.busy || session.review) return;
    this.busy = true;
    this.paintSession();
    try {
      await session.finish();
      if (this.session === session) this.stopClockLoop();
    } catch (error) {
      session.feedback = localizeError(error);
    } finally {
      if (!this.disposed && this.session === session) {
        this.busy = false;
        this.paintSession();
      }
    }
  }

  private fail(error: unknown): void {
    if (this.disposed) return;
    const message = localizeError(error);
    this.deps.toast(message);
    if (!this.session && !this.drill) {
      this.host.innerHTML = `<section class="practice-home practice-error" role="alert"><h2>${tr('training.practice.practiceCouldNotOpen')}</h2><p>${text(message)}</p></section>`;
    }
  }

  private async refreshProgress(): Promise<void> {
    const [overview, repertoires, conversions] = await Promise.all([
      this.deps.source.practiceOverview(),
      this.deps.source.practiceRepertoires(),
      this.deps.source.practiceConversionChallenges?.(100).catch(() => this.conversionChallenges) ?? Promise.resolve(this.conversionChallenges),
    ]);
    this.overview = overview;
    this.repertoires = repertoires;
    this.conversionChallenges = conversions;
  }

  private maiaCardHtml(): string {
    const model = findMaiaModel(DEFAULT_MAIA_MODEL_ID);
    const status = this.maia.statusSnapshot;
    const installed = this.maia.isInstalled(DEFAULT_MAIA_MODEL_ID);
    const dl = status?.download;
    const downloading = dl?.phase === 'downloading' && dl.model_id === DEFAULT_MAIA_MODEL_ID;
    const sizeText = model ? fmtMb(maiaModelBytes(model)) : fmtMb(42_500_000);
    const pct = downloading && dl && dl.total_bytes > 0
      ? Math.min(100, Math.round((dl.downloaded_bytes / dl.total_bytes) * 100))
      : 0;

    let body = '';
    if (installed) {
      body = `<div class="practice-maia-head">
          <div><span class="practice-maia-pill is-ready">${tr('training.practice.maia2ONNXReady')}</span><strong>${text(model?.label ?? tr('training.practice.maia2Rapid'))}</strong>
          <p class="practice-muted">${tr('training.practice.localHumanLikeOpponentAcross800', { value: text(sizeText) })}</p></div>
          <button class="btn chip-btn" data-action="maia-delete">${tr('training.practice.removeWeights')}</button>
        </div>
        <label class="practice-toggle"><input type="checkbox" data-action="use-maia" ${this.useMaia ? 'checked' : ''}>
          <span><strong>${tr('training.practice.useMaia2HumanLikeOpponent')}</strong><small>${tr('training.practice.whenOffOrForFullStrength')}</small></span>
        </label>`;
    } else if (downloading && dl) {
      body = `<div class="practice-maia-head">
          <div><span class="practice-maia-pill is-loading">${tr('training.practice.downloading', { value: pct })}</span><strong>${text(model?.label ?? tr('training.practice.maia2Rapid'))}</strong>
          <p class="practice-muted">${tr('training.practice.sha256VerifiedBeforeActivation', { value: fmtMb(dl.downloaded_bytes), value2: fmtMb(dl.total_bytes) })}</p></div>
          <button class="btn chip-btn" data-action="maia-cancel">${tr('modal.cancel')}</button>
        </div>
        <div class="practice-progress-track" role="progressbar" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100"><i style="width:${pct}%"></i></div>`;
    } else {
      const err = dl?.phase === 'failed' && dl.error
        ? `<p class="practice-maia-error">${tr('training.practice.downloadFailed', { value: text(dl.error) })}</p>`
        : '';
      body = `<div class="practice-maia-head">
          <div><span class="practice-maia-pill">${tr('training.practice.zeroDownloadFallback')}</span><strong>${tr('training.practice.upgradeToLocalMaia2ONNX', { value: text(sizeText) })}</strong>
          <p class="practice-muted">${tr('training.practice.optionalOneClickDownloadForReal')}</p>${err}</div>
          <button class="btn chip-btn" data-action="maia-download">${tr('training.practice.downloadMaia2')}</button>
        </div>`;
    }
    return `<section class="practice-maia-card">${body}</section>`;
  }

  private settingsHtml(): string {
    return `<details class="practice-settings"><summary>${tr('training.practice.practiceSettingsAmpMaia2Model')}</summary>
      ${this.maiaCardHtml()}
      <label class="practice-toggle"><input type="checkbox" data-action="tablebase" ${this.tablebaseEnabled ? 'checked' : ''}>
        <span><strong>${tr('training.practice.exactEndgameJudgingOverTheNetwork')}</strong><small>${tr('training.practice.onlyTheCurrentFENIsSent')}</small></span>
      </label></details>`;
  }

  private renderHome(): void {
    if (this.disposed) return;
    this.deps.coach?.hide();
    this.stopClockLoop();
    this.deps.stopSpeech?.();
    this.board?.dispose();
    this.board = null;
    this.busy = false;
    this.session = null;
    this.drill = null;
    this.lastSpokenNudgePly = null;
    const convCount = this.conversionChallenges.length;
    const tabs: [HomeTab, string][] = [
      ['endgames', tr('training.practice.endgames')],
      ['openings', tr('insights.openings')],
      ['conversions', convCount > 0 ? tr('training.practice.conversions', { value: convCount }) : tr('training.practice.conversionsMore')],
      ['position', tr('training.practice.playFromPosition')],
      ['progress', tr('insights.progress')],
    ];
    const content = this.tab === 'endgames'
      ? this.endgamesHtml()
      : this.tab === 'openings'
        ? this.openingsHtml()
        : this.tab === 'conversions'
          ? this.conversionsHtml()
          : this.tab === 'position'
            ? this.positionHtml()
            : this.progressHtml();
    this.host.innerHTML = `<section class="practice-home">
      <header class="practice-home-head"><div><p class="practice-kicker">${tr('training.practice.playITOUT')}</p><h2 id="practiceTitle">${tr('training.practice.practice')}</h2><p>${tr('training.practice.trainEndgamesSparWithPlayCoach')}</p></div>
      <div class="practice-streak"><strong>${this.overview?.current_streak ?? 0}</strong><span>${tr('training.practice.bestCurrentStreak')}</span></div></header>
      <nav class="tabs practice-subnav" aria-label="${tr('training.practice.practiceModes')}">${tabs.map(([id, label]) => `<button class="tab" data-action="tab" data-tab="${id}" aria-pressed="${id === this.tab}">${text(label)}</button>`).join('')}</nav>
      <div class="practice-home-content">${content}</div>${this.settingsHtml()}</section>`;
    keepTabInView(this.host.querySelector<HTMLElement>('.practice-subnav'));
    if (this.tab === 'position' && this.opponentPrefs.opponent === 'stockfish') void this.loadEngineStrength();
  }

  /** Ask the engine once which strength limits it has. A failed answer is asked for again later. */
  private loadEngineStrength(): Promise<void> {
    if (this.engineStrength) return Promise.resolve();
    return this.engineStrengthRequest ??= (async () => {
      try {
        this.engineStrength = await this.deps.source.practiceEngineStrength();
        this.engineStrengthError = null;
      } catch (error) {
        this.engineStrengthError = localizeError(error);
      } finally {
        this.engineStrengthRequest = null;
      }
      if (!this.disposed) this.paintStrength();
    })();
  }

  private paintStrength(): void {
    const box = this.host.querySelector<HTMLElement>('.practice-strength');
    if (!box) return;
    // The controls are written anew, so keep the open part open and the focus where it was.
    const open = box.querySelector('details')?.open ?? false;
    const focused = box.contains(document.activeElement) ? (document.activeElement as HTMLElement).id : '';
    box.innerHTML = this.strengthHtml();
    box.hidden = this.opponentPrefs.opponent !== 'stockfish';
    const details = box.querySelector('details');
    if (details) details.open = open;
    if (focused) box.querySelector<HTMLElement>(`#${focused}`)?.focus();
  }

  private strengthHtml(): string {
    if (this.engineStrengthError) return `<p class="practice-maia-error" role="alert">${text(this.engineStrengthError)}</p>`;
    const ranges = this.engineStrength;
    if (!ranges) return `<p class="practice-muted" role="status">${tr('training.practice.checkingEngine')}</p>`;
    const prefs = this.opponentPrefs;
    const mode = availableMode(prefs.mode, ranges);
    const slider = (id: string, label: string, pref: 'elo' | 'skill' | 'timeMs' | 'depth', min: number, max: number, step: number) => {
      const value = Math.max(min, Math.min(max, prefs[pref]));
      const shown = pref === 'timeMs' ? seconds(value) : String(value);
      return `<label for="${id}"><span class="practice-slider-head">${label}<output for="${id}">${shown}</output></span>
        <input type="range" id="${id}" data-opponent="${pref}" min="${min}" max="${max}" step="${step}" value="${value}" aria-valuetext="${shown}"></label>`;
    };
    const missing = !ranges.elo && !ranges.skill
      ? tr('training.practice.noStrengthOptions')
      : !ranges.elo ? tr('training.practice.noEloOption') : '';
    const main = mode === 'full'
      ? ranges.elo || ranges.skill ? `<p class="practice-muted">${tr('training.practice.fullStrengthStockfish')}</p>` : ''
      : mode === 'elo'
        // Steps of ten reach the top of the range only when it is a multiple of ten away.
        ? slider('practiceElo', 'Elo', 'elo', ...ranges.elo!, (ranges.elo![1] - ranges.elo![0]) % 10 === 0 ? 10 : 1)
        : slider('practiceSkill', tr('training.practice.skillLevel'), 'skill', ...ranges.skill!, 1);
    const option = (value: string, label: string, chosen: boolean, enabled = true) =>
      `<option value="${value}" ${chosen ? 'selected' : ''} ${enabled ? '' : 'disabled'}>${label}</option>`;
    return `${main}${missing ? `<p class="practice-muted">${missing}</p>` : ''}
      <details class="practice-strength-more"><summary>${tr('training.practice.advanced')}</summary>
        <div class="practice-form-row"><label for="practiceStrengthMode">${tr('training.practice.setStrengthBy')}<select id="practiceStrengthMode" data-opponent="mode">
          ${option('elo', 'Elo', mode === 'elo', !!ranges.elo)}${option('skill', tr('training.practice.skillLevel'), mode === 'skill', !!ranges.skill)}${option('full', tr('training.practice.fullStrength'), mode === 'full')}</select></label>
        <label for="practiceThinking">${tr('training.practice.limitThinkingBy')}<select id="practiceThinking" data-opponent="thinking">
          ${option('time', tr('training.practice.timePerMove'), prefs.thinking === 'time')}${option('depth', tr('training.practice.searchDepth'), prefs.thinking === 'depth')}</select></label></div>
        ${ranges.elo && !ranges.skill ? `<p class="practice-muted">${tr('training.practice.noSkillOption')}</p>` : ''}
        ${prefs.thinking === 'time'
          ? slider('practiceTime', tr('training.practice.timePerMove'), 'timeMs', TIME_MS.min, TIME_MS.max, TIME_MS.step)
          : `${slider('practiceDepth', tr('training.practice.searchDepth'), 'depth', DEPTH.min, DEPTH.max, DEPTH.step)}<p class="practice-muted">${tr('training.practice.depthTimeLimit')}</p>`}
      </details>`;
  }

  /** The opponent for a free game: the remembered Stockfish, or null to play by rating. */
  private async chosenEngineOpponent(): Promise<EngineOpponent | null> {
    if (this.opponentPrefs.opponent !== 'stockfish') return null;
    await this.loadEngineStrength();
    return engineOpponent(this.opponentPrefs, this.engineStrength);
  }

  private get chosenRating(): number | null {
    const { opponent } = this.opponentPrefs;
    return typeof opponent === 'number' ? opponent : null;
  }

  private endgamesHtml(): string {
    const progress = new Map(this.overview?.progress.map((item) => [item.lesson_id, item]) ?? []);
    const mastery = new Map(this.overview?.categories.map((item) => [item.category, item.mastery]) ?? []);
    return [...new Set(this.lessons.map((lesson) => lesson.category))].map((cat) => {
      const cards = this.lessons.filter((lesson) => lesson.category === cat).map((lesson) => {
        const done = progress.get(lesson.id);
        return `<button class="practice-lesson-card" data-action="lesson" data-lesson="${lesson.id}">
          <span class="practice-card-top"><span class="practice-goal">${text(goal(lesson))}</span>${done?.completions ? `<span class="practice-complete">${tr('training.practice.completed')}</span>` : ''}</span>
          <strong>${text(lessonText(lesson).title)}</strong><span class="practice-lesson-copy">${text(lessonText(lesson).lesson)}</span>
          <span class="practice-card-foot">${done ? tr('training.practice.completedBestStreak', { value: done.completions, value2: done.attempts, value3: text(done.best_result ?? '—'), value4: done.current_streak }) : tr('training.practice.notAttempted')}</span>
        </button>`;
      }).join('');
      return `<section class="practice-category"><div class="practice-category-head"><h3>${text(lessonCategory(cat))}</h3><span>${tr('training.practice.mastery', { value: Math.round(mastery.get(cat) ?? 0) })}</span></div><div class="practice-lesson-grid">${cards}</div></section>`;
    }).join('');
  }

  private repertoireMenuHtml(repertoire: OpeningRepertoire): string {
    const canRename = !!this.deps.source.practiceRenameRepertoire;
    const canDelete = !!this.deps.source.practiceDeleteRepertoire;
    if (!canRename && !canDelete) return '';
    const id = text(repertoire.id);
    const moreLabel = text(tr('training.manage.moreActions', { value: repertoire.name }));
    return `<details class="tools-more train-item-more">
      <summary class="icon-btn" aria-label="${moreLabel}" title="${text(tr('coach.more'))}">${icons.more(16)}</summary>
      <div class="tm-menu" role="menu">
        ${canRename ? `<button type="button" class="tm-item" role="menuitem" data-action="rename-repertoire" data-repertoire="${id}">${icons.edit(15)}<span>${tr('training.manage.rename')}</span></button>` : ''}
        ${canDelete ? `<button type="button" class="tm-item is-danger" role="menuitem" data-action="delete-repertoire" data-repertoire="${id}">${icons.trash(15)}<span>${tr('training.manage.delete')}</span></button>` : ''}
      </div>
    </details>`;
  }

  private renderHomePreservingDraft(): void {
    const name = this.host.querySelector<HTMLInputElement>('#practiceRepName')?.value;
    const color = this.host.querySelector<HTMLSelectElement>('#practiceRepColor')?.value;
    const pgn = this.host.querySelector<HTMLTextAreaElement>('#practiceRepPgn')?.value;
    const fen = this.host.querySelector<HTMLInputElement>('#practiceStatsFen')?.value;
    this.renderHome();
    if (name !== undefined) {
      const el = this.host.querySelector<HTMLInputElement>('#practiceRepName');
      if (el) el.value = name;
    }
    if (color !== undefined) {
      const el = this.host.querySelector<HTMLSelectElement>('#practiceRepColor');
      if (el) el.value = color;
    }
    if (pgn !== undefined) {
      const el = this.host.querySelector<HTMLTextAreaElement>('#practiceRepPgn');
      if (el) el.value = pgn;
    }
    if (fen !== undefined) {
      const el = this.host.querySelector<HTMLInputElement>('#practiceStatsFen');
      if (el) el.value = fen;
    }
  }

  private async renameRepertoire(id: string): Promise<void> {
    if (!this.deps.source.practiceRenameRepertoire) return;
    const repertoire = this.repertoires.find((item) => item.id === id)
      ?? (this.drill?.repertoire.id === id ? this.drill.repertoire : undefined);
    if (!repertoire) return;
    await openRenameModal({
      title: tr('training.practice.renameRepertoire'),
      label: tr('training.practice.name'),
      value: repertoire.name,
      maxLength: MAX_REPERTOIRE_NAME_LEN,
      confirmLabel: tr('training.manage.save'),
      emptyError: tr('training.practice.nameEmpty'),
      tooLongError: tr('training.practice.nameTooLong', { value: MAX_REPERTOIRE_NAME_LEN }),
      onSave: async (nextName) => {
        const key = nextName.toLowerCase();
        if (this.repertoires.some((item) => item.id !== id && item.color === repertoire.color && item.name.trim().toLowerCase() === key)) {
          throw new Error(tr('training.practice.nameInUse'));
        }
        const updated = await this.deps.source.practiceRenameRepertoire!(id, nextName);
        if (this.disposed) return;
        this.repertoires = this.repertoires.map((item) => item.id === updated.id ? updated : item);
        if (this.statsRepertoire?.id === updated.id) this.statsRepertoire = updated;
        if (this.drill?.repertoire.id === updated.id) {
          this.drill.repertoire.name = updated.name;
          const heading = this.host.querySelector<HTMLElement>('.practice-goal-banner h2');
          if (heading) heading.textContent = updated.name;
          const summary = this.host.querySelector<HTMLElement>('.practice-goal-banner .train-item-more > summary');
          if (summary) summary.setAttribute('aria-label', tr('training.manage.moreActions', { value: updated.name }));
        } else if (!this.session && !this.drill) {
          this.renderHomePreservingDraft();
        }
      },
    });
  }

  private async deleteRepertoire(id: string): Promise<void> {
    if (!this.deps.source.practiceDeleteRepertoire) return;
    const repertoire = this.repertoires.find((item) => item.id === id)
      ?? (this.drill?.repertoire.id === id ? this.drill.repertoire : undefined);
    if (!repertoire) return;
    await openWarningModal({
      title: tr('training.practice.deleteRepertoire'),
      text: tr('training.practice.deleteRepertoireWarning', { value: repertoire.name }),
      confirmLabel: tr('training.manage.delete'),
      danger: true,
      onConfirm: async () => {
        await this.deps.source.practiceDeleteRepertoire!(id);
        if (this.disposed) return;
        this.repertoires = this.repertoires.filter((item) => item.id !== id);
        if (this.statsRepertoire?.id === id) {
          this.statsRepertoire = null;
          this.statsHtml = `<p class="practice-muted">${tr('training.practice.enterAPositionToSeeYour')}</p>`;
        }
        if (this.drill?.repertoire.id === id) {
          this.stopClockLoop();
          this.deps.stopSpeech?.();
          this.board?.dispose();
          this.board = null;
          this.drill = null;
          this.busy = false;
          this.tab = 'openings';
          this.renderHome();
          const route = parseRoute(location.hash);
          if (route.name === 'train' && route.repertoireId) this.deps.go({ name: 'train', section: 'practice' });
        } else if (!this.session && !this.drill) {
          this.renderHomePreservingDraft();
        }
      },
    });
  }

  private openingsHtml(): string {
    const rows = this.repertoires.map((repertoire) => `<article class="practice-repertoire-row"><div><strong>${text(repertoire.name)}</strong><span>${tr('training.practice.positions', { value: repertoire.color === 'w' ? tr('summary.white') : tr('summary.black'), value2: repertoire.positions.length, value3: text(repertoire.source) })}</span></div>
      <div class="practice-row-actions"><button class="btn chip-btn" data-action="drill" data-repertoire="${text(repertoire.id)}">${tr('training.practice.drill')}</button><button class="btn chip-btn" data-action="play-opening" data-repertoire="${text(repertoire.id)}">${tr('training.practice.playTheOpening')}</button>${this.repertoireMenuHtml(repertoire)}</div></article>`).join('');
    return `<div class="practice-opening-grid"><section class="practice-panel"><div class="practice-panel-head"><h3>${tr('training.practice.yourRepertoires')}</h3><button class="btn chip-btn" data-action="mine">${tr('training.practice.mineMyMostPlayedLines')}</button></div>${rows || `<p class="practice-muted">${tr('training.practice.importAPGNOrMineYour')}</p>`}
      <div class="practice-import"><label>${tr('training.practice.name')}<input id="practiceRepName" value="My main lines"></label><label>${tr('insights.colour')}<select id="practiceRepColor"><option value="w">${tr('summary.white')}</option><option value="b">${tr('summary.black')}</option></select></label>
      <label>PGN<textarea id="practiceRepPgn" rows="5" placeholder="[Event &quot;Repertoire&quot;]&#10;&#10;1. e4 e5 2. Nf3 Nc6 *"></textarea></label>
      <button class="btn btn-primary" data-action="import-repertoire">${tr('training.practice.importRepertoire')}</button></div></section>
      <section class="practice-panel"><h3>${tr('training.practice.openingExplorerLite')}</h3><p class="practice-muted">${tr('training.practice.frequencyAndYourScoreFromYour')}</p>
      <label>${tr('training.practice.repertoire')}<select id="practiceStatsRep" ${this.repertoires.length ? '' : 'disabled'}>${this.repertoires.map((rep) => `<option value="${text(rep.id)}" ${this.statsRepertoire?.id === rep.id ? 'selected' : ''}>${text(rep.name)}</option>`).join('')}</select></label>
      <label>FEN<input id="practiceStatsFen" value="${START_FEN}"></label><button class="btn chip-btn" data-action="stats" ${this.repertoires.length ? '' : 'disabled'}>${tr('training.practice.showMoveStatistics')}</button><div class="practice-stats">${this.statsHtml}</div></section></div>`;
  }

  private conversionsHtml(): string {
    const items = this.conversionChallenges;
    const cards = items.length
      ? `<div class="practice-conversion-grid">${items.map((ch) => {
          const moveNo = `${Math.ceil(ch.ply / 2)}${ch.user_color === 'w' ? '.' : '…'} ${ch.played_san}`;
          const myClock = ch.user_color === 'w' ? ch.white_clock_ms : ch.black_clock_ms;
          const oppClock = ch.user_color === 'w' ? ch.black_clock_ms : ch.white_clock_ms;
          const clockText = myClock != null
            ? tr('training.practice.yourClockOpp', { value: formatClock(myClock), value2: fmtIncrement(ch.increment_ms), value3: formatClock(oppClock) })
            : tr('training.practice.noPGNClock300Fallback');
          const eloText = ch.opponent_rating ? `~${ch.opponent_rating} Elo` : '1500 Elo';
          return `<article class="practice-conversion-card">
            <div class="practice-card-top">
              <span class="practice-conversion-eval">${text(ch.eval_before)} → ${text(ch.eval_after)}</span>
              <span class="practice-conversion-elo">${text(eloText)}</span>
            </div>
            <strong>${text(ch.label)}</strong>
            <span class="practice-lesson-copy">${tr('training.practice.threwAwayWith', { value: text(ch.eval_before) })} <b>${text(moveNo)}</b>${ch.recovered ? ` ${tr('training.practice.laterRecovered')}` : ''}.</span>
            <span class="practice-conversion-clock">${text(clockText)}</span>
            <button class="btn btn-primary" data-action="conversion-challenge" data-challenge-id="${text(ch.id)}">${tr('training.practice.convertUnderClock')}</button>
          </article>`;
        }).join('')}</div>`
      : `<section class="practice-panel"><p class="practice-muted">${tr('training.practice.noMissedWins30Or')}</p></section>`;
    return `${this.maiaCardHtml()}
      <section class="practice-category">
        <div class="practice-category-head">
          <h3>${tr('training.practice.clockRestoredConversionChallenges')}</h3>
          <span>${tn('training.practice.missed', items.length)}</span>
        </div>
        ${cards}
      </section>`;
  }

  private positionHtml(): string {
    const maiaReady = this.useMaia && this.maia.isInstalled(DEFAULT_MAIA_MODEL_ID);
    const engineSummary = maiaReady
      ? tr('training.practice.playAgainstLocalMaia2ONNX')
      : tr('training.practice.playAgainstStockfishMultiPVSoftmax');
    return `${this.maiaCardHtml()}
      <div class="practice-opening-grid"><section class="practice-panel"><h3>${tr('training.practice.startFromAFEN')}</h3><p class="practice-muted">${text(engineSummary)}</p>
      <label>FEN<textarea id="practiceFen" rows="3">${START_FEN}</textarea></label><div class="practice-form-row"><label>${tr('training.practice.yourColour')}<select id="practiceColor"><option value="w">${tr('summary.white')}</option><option value="b">${tr('summary.black')}</option></select></label>
      <label>${tr('settings.opponent')}<select id="practiceRating" data-opponent="opponent">${MAIA_RATINGS.map((rating) => `<option value="${rating}" ${rating === this.opponentPrefs.opponent ? 'selected' : ''}>${rating} Elo</option>`).join('')}<option value="full" ${this.opponentPrefs.opponent === 'full' ? 'selected' : ''}>${tr('training.practice.fullStrength')}</option><option value="stockfish" ${this.opponentPrefs.opponent === 'stockfish' ? 'selected' : ''}>${tr('training.practice.stockfishSetStrength')}</option></select></label></div>
      <div class="practice-strength" role="group" aria-label="${tr('training.practice.stockfishStrength')}" ${this.opponentPrefs.opponent === 'stockfish' ? '' : 'hidden'}>${this.strengthHtml()}</div>
      <div class="practice-coach-options">
        <label class="practice-toggle"><input type="checkbox" id="practiceCoachMode" data-action="coach-mode-pref" ${this.playCoachEnabled ? 'checked' : ''}>
          <span><strong>${tr('training.practice.playCoachMode')}</strong><small>${tr('training.practice.evaluatesEachMoveAsynchronouslyWithStockfish')}</small></span>
        </label>
        <label class="practice-toggle"><input type="checkbox" id="practiceCoachVoice" data-action="coach-voice-pref" ${this.playCoachVoice ? 'checked' : ''}>
          <span><strong>${tr('training.practice.voiceCommentaryLocalTTS')}</strong><small>${tr('training.practice.speakPlayCoachNudgesAloudUsing')}</small></span>
        </label>
      </div>
      <button class="btn btn-primary" data-action="start-position">${tr('training.practice.startPractice')}</button></section>
      <section class="practice-panel"><h3>${tr('training.practice.fromALibraryGame')}</h3><p class="practice-muted">${tr('training.practice.pickRecentGameHint')}</p><button class="btn chip-btn" data-action="pick-game">${tr('training.practice.chooseGame')}</button></section></div>`;
  }

  private progressHtml(): string {
    const categories = this.overview?.categories ?? [];
    const progress = new Map(this.overview?.progress.map((item) => [item.lesson_id, item]) ?? []);
    return `<section class="practice-panel"><h3>${tr('training.practice.categoryMastery')}</h3><div class="practice-mastery-list">${categories.map((item) => `<div class="practice-mastery-row"><div><strong>${text(lessonCategory(item.category))}</strong><span>${tr('training.practice.lessonsCompleted', { value: item.completed, value2: item.lessons })}</span></div><div class="practice-progress-track" role="progressbar" aria-valuenow="${Math.round(item.mastery)}" aria-valuemin="0" aria-valuemax="100"><i style="width:${Math.min(100, item.mastery)}%"></i></div><b>${formatPercentValue(Math.round(item.mastery))}</b></div>`).join('')}</div></section>
      <section class="practice-panel"><h3>${tr('training.practice.lessonHistory')}</h3>${this.lessons.map((lesson) => { const item = progress.get(lesson.id); return `<div class="practice-history-row"><span>${text(lessonText(lesson).title)}</span><span>${item ? tr('training.practice.completionsBestCurrentBestStreak', { value: item.completions, value2: text(item.best_result ?? '—'), value3: item.current_streak, value4: item.best_streak }) : tr('training.practice.notAttempted')}</span></div>`; }).join('')}</section>`;
  }

  private async launch(detail: PracticeLaunchDetail): Promise<void> {
    await this.ready;
    if (this.disposed) return;
    this.gamePicker?.close();
    if (detail.conversionChallenge) return this.startConversionChallenge(detail.conversionChallenge);
    if (detail.repertoireId) return this.startDrill(detail.repertoireId, detail.fen);
    if (detail.lessonId) return this.startLesson(detail.lessonId);
    if (detail.gameId) return this.startFromGame(detail.gameId, detail.ply ?? 0);
    return this.startPosition(
      detail.fen ?? START_FEN,
      detail.userColor ?? 'w',
      detail.rating === undefined ? this.chosenRating : detail.rating,
      null,
      detail.coachMode ?? this.playCoachEnabled,
    );
  }

  private async startLesson(id: string): Promise<void> {
    const lesson = this.lessons.find((candidate) => candidate.id === id);
    if (!lesson) throw new Error(tr('training.practice.unknownLesson', { value: id }));
    this.stopClockLoop();
    this.deps.stopSpeech?.();
    this.busy = false;
    this.session = new PracticeSession(this.deps.source, {
      lesson,
      exact: true,
      maia: this.maia,
      useMaia: this.useMaia,
    });
    this.drill = null;
    const words = lessonText(lesson);
    this.buildSessionBoard(words.title, tr('training.practice.goal', { value: goal(lesson) }), words.success, words.lesson);
    await this.startSession(this.session);
  }

  private async startSession(session: PracticeSession): Promise<void> {
    await session.start();
    if (this.disposed || this.session !== session) return;
    this.paintSession();
    this.startClockLoop();
    if (session.awaitingOpponent) {
      await session.respond();
      if (!this.disposed && this.session === session) this.paintSession();
    }
  }

  private async startPosition(
    fen: string,
    userColor: Color,
    rating: number | null,
    origin: GameOrigin | null = null,
    coachMode = this.playCoachEnabled,
  ): Promise<void> {
    const opponent = await this.chosenEngineOpponent();
    if (this.disposed) return;
    this.stopClockLoop();
    this.deps.stopSpeech?.();
    this.lastSpokenNudgePly = null;
    const maiaReady = this.useMaia && this.maia.isInstalled(DEFAULT_MAIA_MODEL_ID);
    this.busy = false;
    this.session = new PracticeSession(this.deps.source, {
      fen,
      userColor,
      rating,
      opponent,
      origin,
      maia: this.maia,
      useMaia: this.useMaia,
      coachMode,
      coachVoice: this.playCoachVoice,
    });
    this.drill = null;
    const title = coachMode ? tr('training.practice.playCoachSparring') : tr('training.practice.playFromPosition');
    const copy = coachMode
      ? tr('training.practice.playCoachWatchesEachMoveAsynchronously')
      : tr('training.practice.playThePositionOutAndOpen');
    this.buildSessionBoard(
      title,
      tr('training.practice.play', { value: userColor === 'w' ? tr('summary.white') : tr('summary.black') }),
      copy,
      tr('training.practice.opponent', { value: opponent ? opponentLabel(opponent.strength) : ratingLabel(rating, maiaReady) }),
    );
    await this.startSession(this.session);
  }

  private async startConversionChallenge(challenge: ConversionChallenge): Promise<void> {
    this.stopClockLoop();
    this.deps.stopSpeech?.();
    this.lastSpokenNudgePly = null;
    const maiaReady = this.useMaia && this.maia.isInstalled(DEFAULT_MAIA_MODEL_ID);
    const matchedElo = Math.max(800, Math.min(2200, challenge.opponent_rating ?? 1500));
    this.busy = false;
    this.session = new PracticeSession(this.deps.source, {
      conversionChallenge: challenge,
      rating: matchedElo,
      maia: this.maia,
      useMaia: this.useMaia,
    });
    this.drill = null;
    const moveNo = `${Math.ceil(challenge.ply / 2)}${challenge.user_color === 'w' ? '.' : '…'} ${challenge.played_san}`;
    this.buildSessionBoard(
      tr('training.practice.conversionChallenge'),
      tr('training.practice.convertUnderClockMore', { value: challenge.eval_before }),
      tr('training.practice.originallyThrewAwayWithIn', { value: challenge.eval_before, value2: challenge.eval_after, value3: moveNo, value4: challenge.label }),
      tr('training.practice.opponentIncrement', { value: ratingLabel(matchedElo, maiaReady), value2: fmtIncrement(challenge.increment_ms) }),
    );
    await this.startSession(this.session);
  }

  private async startFromGame(gameId: string, ply: number): Promise<void> {
    const input: PracticeGameInput = await this.deps.source.practiceFromGame(gameId, ply);
    await this.startPosition(input.initial_fen, input.user_color, input.opponent_rating ?? 1500, input.origin ?? null);
  }

  private openGamePicker(): void {
    if (!this.gamePicker) {
      this.gamePicker = new PracticeGamePicker(this.deps.source, (choice) => {
        void this.startPosition(choice.fen, choice.userColor, choice.rating, choice.origin).catch((error) => this.fail(error));
      });
    }
    this.gamePicker.open();
  }

  private buildSessionBoard(title: string, goalText: string, success: string, lesson: string): void {
    this.board?.dispose();
    const isConversion = !!this.session?.conversionChallenge;
    const finishLabel = isConversion ? tr('training.practice.finishAmpGrade') : tr('training.today.finishAmpReview');
    const clockBar = isConversion
      ? `<div class="practice-clock-bar" aria-label="${tr('training.practice.restoredMatchClocks')}">
          <div class="practice-clock-slot" data-clock-role="opponent"><span class="practice-clock-who">${tr('settings.opponent')}</span><strong class="practice-clock-time" data-clock="opp">--:--</strong></div>
          <span class="practice-clock-inc" data-clock="inc"></span>
          <div class="practice-clock-slot" data-clock-role="user"><span class="practice-clock-who">${tr('settings.you')}</span><strong class="practice-clock-time" data-clock="you">--:--</strong></div>
        </div>`
      : '';
    const liveCoachToggles = !this.session?.lesson && !isConversion
      ? `<div class="practice-live-coach-toggles">
          <label><input type="checkbox" data-action="live-coach-mode" ${this.session?.coachMode ? 'checked' : ''}> ${tr('training.practice.playCoach')}</label>
          <label><input type="checkbox" data-action="move-grades" ${trainGradesOn() ? 'checked' : ''}> ${tr('training.grades.toggle')}</label>
          <label><input type="checkbox" data-action="live-coach-voice" ${this.session?.coachVoice ? 'checked' : ''}> ${tr('training.practice.voiceTTS')}</label>
        </div>`
      : '';
    const takebackBtn = isConversion ? '' : `<button class="btn chip-btn" data-action="takeback">${tr('training.practice.takeback')}</button>`;
    this.host.innerHTML = `<section class="practice-play"><div class="practice-goal-banner"><div><p class="practice-kicker">${isConversion ? tr('training.practice.conversionCHALLENGE') : tr('training.practice.practiceGOAL')}</p><h2>${text(title)}</h2><strong>${text(goalText)}</strong></div><p>${text(success)}</p><button class="btn chip-btn" data-action="home">${tr('training.practice.backToPractice')}</button></div>
      <div class="practice-board-layout"><div class="practice-board-column">${clockBar}<div class="practice-board" aria-label="${tr('training.practice.practiceChessboard')}"></div><div class="practice-controls">${takebackBtn}<button class="btn chip-btn" data-action="hint">${tr('coach.hint')}</button><button class="btn chip-btn" data-action="flip">${tr('training.practice.flip')}</button><button class="btn chip-btn" data-action="claim-draw" hidden>${tr('training.practice.claimDraw')}</button><button class="btn btn-primary" data-action="finish">${finishLabel}</button></div></div>
      <aside class="practice-coach" aria-live="polite"><p class="practice-coach-lesson">${text(lesson)}</p>${liveCoachToggles}<div class="practice-coach-content"></div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board') as HTMLElement, (uci) => void this.playSession(uci));
  }

  private paintClocks(): void {
    const session = this.session;
    if (!session?.clock) return;
    const snap = session.clock.snapshot();
    const userMs = session.userColor === 'w' ? snap.whiteMs : snap.blackMs;
    const oppMs = session.userColor === 'w' ? snap.blackMs : snap.whiteMs;
    const userSlot = this.host.querySelector<HTMLElement>('[data-clock-role="user"]');
    const oppSlot = this.host.querySelector<HTMLElement>('[data-clock-role="opponent"]');
    const youEl = this.host.querySelector<HTMLElement>('[data-clock="you"]');
    const oppEl = this.host.querySelector<HTMLElement>('[data-clock="opp"]');
    const incEl = this.host.querySelector<HTMLElement>('[data-clock="inc"]');
    if (youEl) youEl.textContent = formatClock(userMs);
    if (oppEl) oppEl.textContent = formatClock(oppMs);
    if (incEl) incEl.textContent = fmtIncrement(snap.incrementMs);
    const applyState = (slot: HTMLElement | null, active: boolean, ms: number) => {
      if (!slot) return;
      slot.classList.toggle('is-active', active && snap.running);
      slot.classList.toggle('is-low', ms > 0 && ms <= 20_000);
      slot.classList.toggle('is-scramble', ms <= 10_000);
    };
    applyState(userSlot, snap.active === session.userColor, userMs);
    applyState(oppSlot, snap.active !== session.userColor, oppMs);
  }

  private speakCoachNudgeIfNeeded(): void {
    const session = this.session;
    const nudge = session?.coachNudge;
    if (!session || !nudge || !session.coachVoice) return;
    if (this.lastSpokenNudgePly === nudge.ply) return;
    this.lastSpokenNudgePly = nudge.ply;
    if (nudge.note && this.deps.speakNote) {
      this.deps.speakNote(nudge.note);
    } else if (this.deps.speakText) {
      this.deps.speakText(`${nudge.headlineText} ${nudge.whyText}`);
    }
  }

  private paintSession(): void {
    const session = this.session;
    if (!session || !this.board) return;
    this.paintClocks();
    const finish = this.host.querySelector<HTMLButtonElement>('[data-action="finish"]');
    if (finish) finish.disabled = this.busy || !!session.review;
    const claim = this.busy ? null : session.drawClaim;
    const claimButton = this.host.querySelector<HTMLButtonElement>('[data-action="claim-draw"]');
    if (claimButton) claimButton.hidden = !claim;
    const left = session.heldDrawMovesLeft;
    const claimText = claim === 'threefold'
      ? tr('training.practice.claimThreefold')
      : claim === 'fifty'
        ? tr('training.practice.claimFifty')
        : claim === 'held'
          ? tr('training.practice.claimHeld')
          : left && !session.review ? tn('training.practice.claimAfter', left) : '';
    this.board.update({
      fen: session.fen,
      orientation: session.orientation,
      interactive: !this.busy && !session.awaitingOpponent && !session.review && !session.isGameOver && !session.coachNudge,
      dests: session.dests,
      lastMove: session.lastMove,
      hintArrow: session.hintArrow,
      badge: session.badge,
    });
    const coach = this.host.querySelector<HTMLElement>('.practice-coach-content') as HTMLElement;
    const moves = session.moves.slice(-12).map((move) => `<span>${move.ply}. ${text(move.san)}</span>`).join('');
    const opponentBadge = session.lastOpponentSource === 'maia_onnx' || session.lastOpponentSource === 'mock_policy'
      ? '<span class="practice-judging is-maia">Maia-2 ONNX</span>'
      : '';
    const judgingBadge = `<div class="practice-badge-row"><div class="practice-judging" data-judging="${session.judging}">${session.judging === 'exact' ? tr('training.practice.exactTablebase') : tr('training.practice.approximateEngine')}</div>${opponentBadge}</div>`;

    const nudge = session.coachNudge;
    const nudgeHtml = nudge
      ? `<section class="practice-coach-nudge" data-class="${text(nudge.class)}" role="status">
          <div class="practice-nudge-head"><span class="practice-nudge-pill">${text(this.gradeName(nudge.class))}</span><strong>${text(nudge.headlineText)}</strong></div>
          <p class="practice-nudge-why">${text(nudge.whyText)}</p>
          ${nudge.hintShown ? `<p class="practice-nudge-hint"><strong>${tr('training.practice.coachHint')}</strong> ${text(nudge.hintText)}</p>` : ''}
          <div class="practice-nudge-actions">
            <button class="btn btn-primary" data-action="coach-retry">${tr('training.practice.retryMove')}</button>
            ${nudge.hintShown ? '' : `<button class="btn chip-btn" data-action="coach-hint">${tr('training.practice.showHint')}</button>`}
            <button class="btn chip-btn" data-action="coach-keep">${tr('training.practice.keepPlaying')}</button>
          </div>
        </section>`
      : '';

    const grade = session.conversionGrade;
    const gradeHtml = grade
      ? `<section class="practice-conversion-grade" data-outcome="${text(grade.outcome)}">
          <p class="practice-kicker">${tr('training.practice.conversionGRADE')}</p>
          <strong>${grade.outcome === 'converted' ? tr('training.practice.converted') : grade.outcome === 'held_advantage' ? tr('training.practice.advantageHeld') : grade.outcome === 'flagged' ? tr('training.practice.flaggedOnTime') : tr('training.practice.notConvertedYet')}</strong>
          <p>${text(grade.summary)}</p>
          ${grade.timeRemainingMs != null ? `<small>${tr('training.practice.clockRemaining', { value: formatClock(grade.timeRemainingMs) })}</small>` : ''}
        </section>`
      : '';

    const review = miniReviewHtml(session, (cls) => this.gradeName(cls));

    coach.innerHTML = `${judgingBadge}${nudgeHtml}<p class="practice-feedback">${text(session.feedback)}</p>${session.lastJudgement?.best_san && !session.lastJudgement.keeps_result ? `<p class="practice-better">${tr('training.practice.better')} <strong>${text(session.lastJudgement.best_san)}</strong></p>` : ''}${claimText ? `<p class="practice-claim">${claimText}</p>` : ''}<div class="practice-move-strip">${moves}</div>${gradeHtml}${review}`;
    this.host.dataset['busy'] = String(this.busy);
    this.speakCoachNudgeIfNeeded();
    // The game stays the player's own until it is over; then the coach may discuss where it began.
    if (!session.review) this.deps.coach?.hide();
    else this.deps.coach?.show({
      key: `practice:${session.review.game_id}`,
      fen: session.initialFen,
      solution: [],
      solved: true,
      gameId: session.conversionChallenge?.game_id ?? null,
      ply: session.conversionChallenge?.ply ?? null,
    });
  }

  /** The reader's own name for a grade, else the translated one. */
  private gradeName(cls: MoveClass): string {
    return classLabel(this.deps.getSettings?.() ?? { class_labels: {} }, cls);
  }

  private gradeMove(session: PracticeSession): void {
    if (!trainGradesOn()) return;
    void session.gradeLastMove().then(() => {
      if (!this.disposed && this.session === session) this.paintSession();
    });
  }

  private async playSession(uci: string): Promise<void> {
    const session = this.session;
    if (!session || this.busy) return;
    this.busy = true;
    this.paintSession();
    try {
      await session.play(uci);
      if (this.disposed || this.session !== session) return;
      this.paintSession();
      this.gradeMove(session);
      if (session.awaitingOpponent && !session.coachNudge) {
        await session.respond();
        if (this.disposed || this.session !== session) return;
        this.paintSession();
      }
      if (session.isGameOver) {
        this.stopClockLoop();
        await session.finish();
      }
    } catch (error) {
      session.feedback = localizeError(error);
    } finally {
      if (!this.disposed && this.session === session) {
        this.busy = false;
        this.paintSession();
      }
    }
  }

  private async continueAfterCoachKeep(): Promise<void> {
    const session = this.session;
    if (!session || this.busy) return;
    this.deps.stopSpeech?.();
    this.lastSpokenNudgePly = null;
    session.dismissCoachNudge();
    this.busy = true;
    this.paintSession();
    try {
      if (session.awaitingOpponent) {
        await session.respond();
        if (this.disposed || this.session !== session) return;
        this.paintSession();
      }
      if (session.isGameOver) await session.finish();
    } catch (error) {
      session.feedback = localizeError(error);
    } finally {
      if (!this.disposed && this.session === session) {
        this.busy = false;
        this.paintSession();
      }
    }
  }

  private async startDrill(id: string, fen?: string): Promise<void> {
    const repertoire = this.repertoires.find((candidate) => candidate.id === id);
    if (!repertoire) throw new Error(tr('training.practice.repertoireNotFound'));
    this.stopClockLoop();
    this.deps.stopSpeech?.();
    const drill = new RepertoireDrill(this.deps.source, repertoire, Date.now(), fen);
    if (drill.awaitingOpponent) await drill.respond();
    if (this.disposed) return;
    this.drill = drill;
    this.busy = false;
    this.session = null;
    this.board?.dispose();
    this.host.innerHTML = `<section class="practice-play"><div class="practice-goal-banner"><div><p class="practice-kicker">${tr('training.practice.repertoireDRILL')}</p><h2>${text(repertoire.name)}</h2><strong>${tr('training.practice.goalPlayYourPreparedMoves')}</strong></div><p>${tr('training.practice.mistakesAreReQueuedAutomatically')}</p><div class="practice-goal-banner-actions"><button class="btn chip-btn" data-action="home">${tr('training.practice.backToPractice')}</button>${this.repertoireMenuHtml(repertoire)}</div></div>
      <div class="practice-board-layout"><div class="practice-board-column"><div class="practice-board" aria-label="${tr('training.practice.repertoireChessboard')}"></div><div class="practice-controls"><button class="btn chip-btn" data-action="restart-drill">${tr('training.practice.restartDrill')}</button><button class="btn btn-primary" data-action="home">${tr('insights.openings')}</button></div></div><aside class="practice-coach"><p class="practice-coach-lesson">${tr('training.practice.theOpponentUsesMoveFrequenciesFrom')}</p><div class="practice-coach-content"></div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board') as HTMLElement, (uci) => void this.playDrill(uci));
    this.paintDrill();
  }

  private paintDrill(): void {
    const drill = this.drill;
    if (!drill || !this.board) return;
    this.board.update({ fen: drill.fen, orientation: drill.repertoire.color, interactive: !this.busy && !!drill.expected && !drill.awaitingOpponent && !drill.complete, dests: drill.dests, lastMove: drill.lastMove, hintArrow: null });
    const coach = this.host.querySelector<HTMLElement>('.practice-coach-content') as HTMLElement;
    coach.innerHTML = `<div class="practice-judging">${drill.complete ? tr('training.practice.lineComplete') : tr('training.practice.spacedRepetition')}</div><p class="practice-feedback">${text(drill.feedback)}</p><p>${tn('training.practice.requeued', drill.mistakes)}</p><div class="practice-move-strip">${drill.moves.slice(-12).map((move) => `<span>${move.ply}. ${text(move.san)}</span>`).join('')}</div>`;
    this.host.dataset['busy'] = String(this.busy);
    if (!drill.complete || !drill.moves.length) this.deps.coach?.hide();
    else this.deps.coach?.show({
      key: `drill:${drill.repertoire.id}:${drill.moves.map((move) => move.uci).join()}`,
      fen: drill.startFen ?? START_FEN,
      solution: drill.moves.map((move) => move.uci),
      solved: true,
    });
  }

  private async playDrill(uci: string): Promise<void> {
    const drill = this.drill;
    if (!drill || this.busy) return;
    this.busy = true;
    this.paintDrill();
    try {
      if (await drill.play(uci)) await drill.respond();
    } catch (error) {
      drill.feedback = localizeError(error);
    } finally {
      if (!this.disposed && this.drill === drill) {
        this.busy = false;
        this.paintDrill();
      }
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
        const { session, drill } = this;
        await this.refreshProgress();
        if (this.disposed || session !== this.session || drill !== this.drill) return;
        this.tab = this.drill ? 'openings' : this.session?.conversionChallenge ? 'conversions' : 'endgames';
        this.renderHome();
        const route = parseRoute(location.hash);
        if (route.name === 'train' && route.repertoireId) this.deps.go({ name: 'train', section: 'practice' });
      } else if (action === 'lesson') await this.startLesson(button.dataset['lesson'] as string);
      else if (action === 'takeback') {
        this.deps.stopSpeech?.();
        this.lastSpokenNudgePly = null;
        this.session?.takeback();
        this.paintSession();
      } else if (action === 'flip') { this.session?.flip(); this.paintSession(); }
      else if (action === 'hint') {
        const session = this.session;
        await session?.hint();
        if (!this.disposed && this.session === session) this.paintSession();
      }
      else if (action === 'finish') {
        await this.finishSession();
      } else if (action === 'claim-draw') {
        if (this.busy || !this.session?.claimDraw()) return;
        await this.finishSession();
        // The button is gone with the claim: move the focus to a control that is still there.
        if (!this.disposed) this.host.querySelector<HTMLElement>('[data-action="flip"]')?.focus();
      } else if (action === 'coach-retry') {
        this.deps.stopSpeech?.();
        this.lastSpokenNudgePly = null;
        this.session?.retryCoachMove();
        this.paintSession();
      } else if (action === 'coach-hint') {
        this.session?.revealCoachHint();
        this.paintSession();
        if (this.session?.coachVoice && this.session.coachNudge?.hintText) {
          this.deps.speakText?.(this.session.coachNudge.hintText);
        }
      } else if (action === 'coach-keep') {
        await this.continueAfterCoachKeep();
      } else if (action === 'maia-download') {
        await this.maia.download(DEFAULT_MAIA_MODEL_ID);
        this.deps.toast(tr('training.practice.maia2ONNXWeightsDownloadedAnd'));
        if (!this.session && !this.drill) this.renderHome();
      } else if (action === 'maia-cancel') {
        await this.maia.cancelDownload();
        if (!this.session && !this.drill) this.renderHome();
      } else if (action === 'maia-delete') {
        await this.maia.deleteModel(DEFAULT_MAIA_MODEL_ID);
        this.deps.toast(tr('training.practice.removedMaia2WeightsPracticeUses'));
        if (!this.session && !this.drill) this.renderHome();
      } else if (action === 'conversion-challenge') {
        const challenge = this.conversionChallenges.find((c) => c.id === button.dataset['challengeId']);
        if (!challenge) throw new Error(tr('training.practice.conversionChallengeNotFound'));
        await this.startConversionChallenge(challenge);
      } else if (action === 'start-position') {
        await this.startPosition(
          this.value('#practiceFen'),
          this.value('#practiceColor') as Color,
          this.chosenRating,
          null,
          this.playCoachEnabled,
        );
      } else if (action === 'pick-game') this.openGamePicker();
      else if (action === 'drill') await this.startDrill(button.dataset['repertoire'] as string);
      else if (action === 'rename-repertoire') {
        button.closest('details')?.removeAttribute('open');
        await this.renameRepertoire(button.dataset['repertoire'] as string);
      } else if (action === 'delete-repertoire') {
        button.closest('details')?.removeAttribute('open');
        await this.deleteRepertoire(button.dataset['repertoire'] as string);
      }
      else if (action === 'restart-drill' && this.drill) await this.startDrill(this.drill.repertoire.id, this.drill.startFen);
      else if (action === 'play-opening') {
        const repertoire = this.repertoires.find((rep) => rep.id === button.dataset['repertoire']);
        await this.startPosition(repertoire?.initial_fen ?? START_FEN, repertoire?.color ?? 'w', this.chosenRating);
      }
      else if (action === 'open-review' || action === 'open-mistake') {
        const gameId = reviewGameId(this.session?.review ?? null);
        const ply = action === 'open-mistake' ? Number(button.dataset['ply']) : null;
        if (!gameId) return;
        if (ply != null && (!Number.isInteger(ply) || ply < 1)) return;
        this.leaveForReview(gameId, ply ?? undefined);
      }
      else if (action === 'mine') {
        const color = this.value('#practiceRepColor') as Color;
        await this.deps.source.practiceMineRepertoire(tr('training.practice.myMostPlayedLines'), color, 24);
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
        this.statsHtml = stats.length ? `<table><thead><tr><th>${tr('insights.move')}</th><th>${tr('insights.gamesHeading')}</th><th>${tr('training.practice.yourScore')}</th></tr></thead><tbody>${stats.map((move) => `<tr><td>${text(move.san)}</td><td>${move.games}</td><td>${formatPercentValue(Math.round(repertoireScore(move) * 100))}</td></tr>`).join('')}</tbody></table>` : `<p class="practice-muted">${tr('training.practice.noGamesFromThisPositionIn')}</p>`;
        this.renderHome();
      }
    } catch (error) {
      this.fail(error);
    }
  }

  private async change(event: Event): Promise<void> {
    const input = event.target as HTMLInputElement;
    const action = input.dataset['action'];
    if (input.dataset['opponent']) {
      this.changeOpponent(input.dataset['opponent'] as keyof PracticeOpponentPrefs, input.value);
    } else if (action === 'tablebase') {
      try {
        this.tablebaseEnabled = await this.deps.source.practiceSetTablebase(input.checked);
      } catch (error) {
        input.checked = this.tablebaseEnabled;
        this.fail(error);
      }
    } else if (action === 'use-maia') {
      this.useMaia = input.checked;
    } else if (action === 'coach-mode-pref') {
      this.playCoachEnabled = input.checked;
    } else if (action === 'coach-voice-pref') {
      this.playCoachVoice = input.checked;
    } else if (action === 'move-grades' && this.session) {
      toggleTrainGrades();
      this.gradeMove(this.session);
      this.paintSession();
    } else if (action === 'live-coach-mode' && this.session) {
      this.session.coachMode = input.checked;
      this.playCoachEnabled = input.checked;
      if (!input.checked && this.session.coachNudge) {
        await this.continueAfterCoachKeep();
      }
    } else if (action === 'live-coach-voice' && this.session) {
      this.session.coachVoice = input.checked;
      this.playCoachVoice = input.checked;
      if (!input.checked) this.deps.stopSpeech?.();
    }
  }

  /** Stop the game's timers and speech before handing the saved game to Review. */
  private leaveForReview(gameId: string, ply?: number): void {
    this.stopClockLoop();
    this.session?.clock?.pause();
    this.deps.stopSpeech?.();
    this.deps.coach?.hide();
    this.dispose();
    this.deps.go(ply != null ? { name: 'review', gameId, ply } : { name: 'review', gameId });
  }

  private changeOpponent(field: keyof PracticeOpponentPrefs, value: string): void {
    const prefs = this.opponentPrefs;
    if (field === 'opponent') prefs.opponent = value === 'full' || value === 'stockfish' ? value : Number(value);
    else if (field === 'mode') prefs.mode = value as StrengthMode;
    else if (field === 'thinking') prefs.thinking = value === 'depth' ? 'depth' : 'time';
    else prefs[field] = Number(value);
    writePracticeOpponent(prefs);
    // A slider keeps its element: writing it anew would end a drag.
    if (field !== 'opponent' && field !== 'mode' && field !== 'thinking') return;
    this.paintStrength();
    if (prefs.opponent === 'stockfish') void this.loadEngineStrength();
  }

  /** Show the value of a slider while it moves; `change` stores it. */
  private input(event: Event): void {
    const slider = event.target as HTMLInputElement;
    if (slider.type !== 'range' || !slider.dataset['opponent']) return;
    const shown = slider.dataset['opponent'] === 'timeMs' ? seconds(Number(slider.value)) : slider.value;
    slider.setAttribute('aria-valuetext', shown);
    const output = slider.closest('label')?.querySelector('output');
    if (output) output.textContent = shown;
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
