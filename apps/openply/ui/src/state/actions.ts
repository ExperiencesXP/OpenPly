import { localClock } from '../logic/insightsTime';
import type { AnalysisPartialEvent, AnalysisProgress, AppSource, ArchiveExplorer, QueueSnapshot } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { NamedBranch, ReviewBookmark } from '../data/reviewBookmarks';
import type { ConfidenceLevel, DecisionDraft, EvalAssessment } from '../logic/decisionJournal';
import { clearReviewProgress, readReviewProgress, writeReviewProgress } from '../data/reviewProgress';
import {
  markReviewComplete,
  recordExaminedExplanation,
  recordExaminedPosition,
  recordExaminedVariation,
  resumePlyForReview,
  reviewProgressSummary,
  type ReviewProgress,
} from '../logic/reviewProgress';
import { retryEligible, type Color, type OwnerSide, type ReviewBundle, type ReviewSettings, type VisualButton } from '../data/types';
import type { KeyAction } from '../logic/keyboard';
import { clampPly, nextTarget, prevTarget, type NavFilter } from '../logic/nav';
import { isPassDone } from '../logic/library';
import { heldByPause, targetDepth } from '../logic/queue';
import { changedPlies, isNotAnalysed, needsContinuing } from '../logic/refine';
import { isSpoilerHidden as isReplayHidden } from '../logic/spoilerFree';
import type { ThreatTab } from '../logic/threat';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import { Voice, type NoteInFull } from '../ui/voice';
import { richNoteKey, type NoteRewriter, type RichNote } from './noteRewriter';
import {
  effectivePlyNote,
  guideTargets,
  isSpoilerHidden,
  plyPosition,
  repertoireReplies,
  totalPlies,
  trainingKey,
  reviewTargets,
} from './selectors';
import type { InsightsReport } from '../data/insightsTypes';
import { resetCoachChatMessages, type BuiltInReply, type CoachAbout } from '../logic/coachChat';
import { speechLanguageName } from '../logic/speechLanguage';
import { t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import { retoldTalk } from './coachContext';
import type { TrainingStatus } from '../data/puzzleTypes';
import {
  KIND_LABEL,
  collectStops,
  sessionQuery,
  sessionTitle,
  stepSession,
  type ReviewSession,
  type SessionSpec,
  type SessionStop,
} from '../logic/session';
import type { LiveModel } from './live';
import type { GuideState } from '../logic/guide';
import type { AppState, PendingGame, Store } from './store';
import { CloudActions } from './actionsCloud';
import { ExploreActions } from './actionsExplore';
import { ReviewToolsActions } from './actionsTools';
import { PlayoutActions } from './actionsPlayout';
import { ReviewPanelsActions } from './actionsPanels';

const AUTOPLAY_MS = 1250;

function requestFrame(fn: () => void): number {
  if (typeof globalThis.requestAnimationFrame === 'function') return globalThis.requestAnimationFrame(fn);
  return globalThis.setTimeout(fn, 16) as unknown as number;
}

function cancelFrame(id: number): void {
  if (typeof globalThis.cancelAnimationFrame === 'function') globalThis.cancelAnimationFrame(id);
  else globalThis.clearTimeout(id);
}

function trainingMessage(status: TrainingStatus, solverMoves: number): string {
  switch (status) {
    case 'added':
      return solverMoves > 1
        ? tr('reviewAction.trainingAddedMulti', { count: solverMoves })
        : tr('reviewAction.trainingAddedOne');
    case 'already_there':
      return tr('reviewAction.trainingAlreadyThere');
    case 'not_an_error':
      return tr('reviewAction.trainingNotAnError');
    case 'no_solution':
      return tr('reviewAction.trainingNoSolution');
  }
}

/** How long the voice waits for a rewritten note before it reads the built-in one. */
export const REWRITE_SPEECH_WAIT_MS = 15_000;

/** All user intents. The DOM layer calls these; they only touch the store. */
export class Controller {
  private autoplayTimer: number | null = null;
  private toastTimer: number | null = null;
  readonly voice = new Voice();
  /** Set by the review screen: the model's rewrite of a note, see `NoteRewriter.expect`. */
  expectRewrite: NoteRewriter['expect'] | null = null;
  private loadToken = 0;
  /** A ply from a link, applied once the game's summary has loaded. */
  private openPly: number | null = null;
  /** One insights report per speed for the session: the owner's history changes slowly. */
  private personalReports = new Map<string, Promise<InsightsReport>>();
  /** Bumped by every load of the personal context, so a late report never replaces a newer one. */
  private personalRun = 0;
  private readonly rewriteTimers = new Set<ReturnType<typeof setTimeout>>();
  private stopCloudPreview: (() => void) | null;
  private refreshing = false;
  private refreshAgain = false;
  private unlive: (() => void) | null = null;
  private unqueue: (() => void) | null = null;
  private unpartial: (() => void) | null = null;
  private navFrame: number | null = null;
  private pendingPly: number | null = null;
  private pendingNavCallbacks: (() => void)[] = [];
  private navGeneration = 0;
  private readonly cloud: CloudActions;
  private readonly explore: ExploreActions;
  private readonly tools: ReviewToolsActions;
  private readonly playout: PlayoutActions;
  private readonly panels: ReviewPanelsActions;

  constructor(
    readonly store: Store,
    private readonly source: AppSource,
    live: LiveModel,
    private readonly onOwnershipChanged?: () => void,
  ) {
    this.explore = new ExploreActions({
      store: this.store,
      source: this.source,
      loadToken: () => this.loadToken,
      stopAutoplay: () => this.stopAutoplay(),
      stopAll: () => this.stopAll(),
      cancelPendingNavigation: () => this.cancelPendingNavigation(),
      clearTransient: () => this.clearTransient(),
      noteExaminedVariation: (ply, id) => this.noteExaminedVariation(ply, id),
      toast: (msg) => this.toast(msg),
    });
    this.cloud = new CloudActions({
      store: this.store,
      source: this.source,
      loadToken: () => this.loadToken,
      isActive: () => Boolean(this.stopCloudPreview),
      goto: (ply) => this.goto(ply),
      stopAutoplay: () => this.stopAutoplay(),
      stopAll: () => this.stopAll(),
      clearTransient: () => this.clearTransient(),
      buildVariation: (kind, startFen, ucis, label, note, arrows) => this.explore.buildVariation(kind, startFen, ucis, label, note, arrows),
      setVariation: (v, animate) => this.explore.setVariation(v, animate),
      toast: (msg) => this.toast(msg),
    });
    this.tools = new ReviewToolsActions({
      store: this.store,
      source: this.source,
      stopAll: () => this.stopAll(),
      clearTransient: () => this.clearTransient(),
      noteExaminedVariation: (ply, id) => this.noteExaminedVariation(ply, id),
      replayUcisInExplore: (fromPly, rootFen, ucis) => this.explore.replayUcisInExplore(fromPly, rootFen, ucis),
      backToSummary: () => this.backToSummary(),
      goto: (ply) => this.goto(ply),
      toast: (msg) => this.toast(msg),
    });
    this.playout = new PlayoutActions({
      store: this.store,
      source: this.source,
      stopAll: () => this.stopAll(),
      clearTransient: () => this.clearTransient(),
      attachBranchToBookmark: (ply, branch) => this.explore.attachBranchToBookmark(ply, branch),
      toast: (msg) => this.toast(msg),
    });
    this.panels = new ReviewPanelsActions({
      store: this.store,
      source: this.source,
      stopAll: () => this.stopAll(),
      clearTransient: () => this.clearTransient(),
      goto: (ply) => this.goto(ply),
      noteExaminedExplanation: (ply) => this.noteExaminedExplanation(ply),
      branchEval: (fen) => this.explore.branchEval(fen),
      toast: (msg) => this.toast(msg),
    });
    this.stopCloudPreview = store.subscribe(() => {
      void this.cloud.previewCloudPosition();
      this.cloud.maybeGradeCloudOpening();
      void this.cloud.loadTrickySamples();
      this.panels.syncActivePanels();
      this.noteGuideStop();
    });
    this.voice.onSilent = (language) => this.toast(tr('voiceSettings.silent', { language: speechLanguageName(language) }));
    this.unlive = live.on((p) => this.onProgress(p));
    if (typeof source.onAnalysisQueue === 'function') {
      void source.onAnalysisQueue((snapshot) => this.onQueue(snapshot)).then((off) => {
        if (this.stopCloudPreview) this.unqueue = off;
        else off();
      });
    }
    if (typeof source.onAnalysisPartial === 'function') {
      const sub = source.onAnalysisPartial((ev) => this.onAnalysisPartial(ev)) as unknown;
      if (typeof sub === 'function') {
        this.unpartial = sub as () => void;
      } else if (sub && typeof (sub as Promise<unknown>).then === 'function') {
        void (sub as Promise<() => void>).then((off) => {
          if (this.stopCloudPreview) this.unpartial = off;
          else off();
        });
      }
    }
    void this.refreshAnalysisQueue();
  }

  /** Only the visible Tricky card needs historical replies. Explorer can also supply fresh results. */
  loadTrickySamples(loaded?: { fen: string; data: ArchiveExplorer }): Promise<void> {
    return this.cloud.loadTrickySamples(loaded);
  }

  firstUncoveredPosition(): Promise<void> {
    return this.cloud.firstUncoveredPosition();
  }

  showPreviewLine(): void {
    this.cloud.showPreviewLine();
  }

  stepPreviewLine(delta: number): void {
    this.cloud.stepPreviewLine(delta);
  }

  closePreviewLine(): void {
    this.cloud.closePreviewLine();
  }

  startGuess(): void {
    this.cloud.startGuess();
  }

  guessMove(uci: string): void {
    this.cloud.guessMove(uci);
  }

  endGuess(): void {
    this.cloud.endGuess();
  }

  analyseReviewPosition(afterGuess = false): Promise<void> {
    return this.cloud.analyseReviewPosition(afterGuess);
  }

  private onQueue(snapshot: QueueSnapshot): void {
    this.store.set({ analysisQueue: snapshot });
  }

  private async refreshAnalysisQueue(): Promise<void> {
    if (typeof this.source.analysisQueue !== 'function') return;
    try {
      this.onQueue(await this.source.analysisQueue());
    } catch (e) {
      if (this.stopCloudPreview) this.toast(tr('reviewAction.couldNotReadQueue', { error: errorText(e) }));
    }
  }

  dispose(): void {
    this.stopCloudPreview?.();
    this.stopCloudPreview = null;
    this.unlive?.();
    this.unqueue?.();
    this.unpartial?.();
    this.unpartial = null;
    this.cloud.clearFocusTimer();
    if (this.toastTimer != null) globalThis.clearTimeout(this.toastTimer);
    for (const timer of this.rewriteTimers) globalThis.clearTimeout(timer);
    this.rewriteTimers.clear();
    this.stopAll();
  }

  get s() {
    return this.store.state;
  }

  /* ------------------------------------------------------------------ loading */

  /** Settings are loaded once at startup, before any screen needs them. */
  async initSettings(): Promise<void> {
    try {
      this.store.set({ settings: await this.source.getSettings() });
      if (this.s.settings.voice) void this.voice.refreshModels().then(() => this.voice.warm(this.s.settings.voice_options));
    } catch (e) {
      this.toast(tr('reviewAction.couldNotReadSettings', { error: errorText(e) }));
    }
  }

  /**
   * Open a game in the review. A game with an analysis shows its summary at once (and keeps
   * refining when the stored pass is only the fast one); a game without one is queued and the
   * summary opens as soon as the first pass lands. With `spoilerFree` the game opens as a replay
   * without spoilers: hidden from the first frame, and the summary is never shown.
   */
  async loadGame(id: string, ply: number | null = null, spoilerFree = false): Promise<void> {
    this.stopAll();
    this.openPly = ply;
    this.refreshAgain = false;
    this.cloud.resetForGame();
    this.panels.resetPositionLookup();
    const token = ++this.loadToken;
    this.tools.bumpCoachChatToken();
    this.store.set({
      gameId: id,
      bundle: null,
      trickySamples: {},
      cloudPreview: {},
      cloudPreviewSources: {},
      cloudGrades: {},
      positionPreviews: {},
      checkingCoverage: false,
      searchingPosition: false,
      guess: null,
      loadError: null,
      pending: { id, game: null, phase: 'loading', message: null, progress: null },
      analysis: null,
      changed: { plies: [], stamp: 0 },
      screen: 'summary',
      filter: null,
      guide: null,
      variation: null,
      retry: null,
      explore: null,
      promotion: null,
      retried: [],
      hover: null,
      compare: null,
      threat: null,
      whyNot: null,
      coachChat: resetCoachChatMessages(this.s.coachChat),
      playout: null,
      spoilerFree: spoilerFree ? { side: 'both', revealed: false, choices: {} } : null,
      tablebase: { open: false, loading: false, fen: '', report: null, error: null },
      positionMatches: { open: false, loading: false, fen: '', result: null, error: null },
      gradeExplainOpen: false,
      gradeChanges: {},
      pinnedBoard: null,
      exportOpen: false,
      sessionOwnerOverride: null,
      savingRepertoireReply: false,
      decisionJournal: null,
      reviewProgress: null,
    });
    this.cloud.requestReviewSeed(id, token);
    try {
      const [bundle, storedProgress] = await Promise.all([
        this.source.getBundle(id),
        this.source.getReviewProgress
          ? this.source.getReviewProgress(id).catch(() => readReviewProgress(id))
          : Promise.resolve(readReviewProgress(id)),
      ]);
      if (token !== this.loadToken) return;
      this.showBundle(id, bundle, storedProgress ?? readReviewProgress(id));
      if (needsContinuing(bundle.analysis, this.chosenDepth())) await this.ensureRefining(id, token);
    } catch (e) {
      if (token !== this.loadToken) return;
      if (isNotAnalysed(e)) await this.startAnalysis(id, token);
      else this.store.set({ pending: null, loadError: errorText(e) });
    }
  }

  /**
   * Close the open game: the review forgets it and the Review tab disappears. Analysis already
   * queued for the game carries on in the background; only the review's own work stops.
   */
  closeGame(): void {
    this.stopAll();
    this.loadToken++;
    this.refreshAgain = false;
    this.cloud.resetForGame();
    this.panels.resetPositionLookup();
    this.openPly = null;
    this.tools.bumpCoachChatToken();
    this.store.set({
      gameId: '',
      bundle: null,
      cloudPreview: {},
      cloudPreviewSources: {},
      cloudGrades: {},
      positionPreviews: {},
      checkingCoverage: false,
      searchingPosition: false,
      guess: null,
      loadError: null,
      pending: null,
      analysis: null,
      changed: { plies: [], stamp: 0 },
      screen: 'summary',
      filter: null,
      guide: null,
      variation: null,
      retry: null,
      explore: null,
      promotion: null,
      retried: [],
      hover: null,
      compare: null,
      threat: null,
      whyNot: null,
      coachChat: resetCoachChatMessages(this.s.coachChat),
      playout: null,
      spoilerFree: null,
      pinnedBoard: null,
      exportOpen: false,
      sessionOwnerOverride: null,
      savingRepertoireReply: false,
      decisionJournal: null,
      reviewProgress: null,
      ply: 0,
    });
  }

  /** A replay opened before its game was read takes the owner's side once that is known. */
  private replayFor(game: ReviewBundle['game']): AppState['spoilerFree'] {
    const sf = this.s.spoilerFree;
    return sf && { ...sf, side: game.user_color ?? 'both' };
  }

  private showBundle(id: string, bundle: ReviewBundle, progress: ReviewProgress | null = null): void {
    this.cloud.clearPendingSeed();
    const replay = isReplayHidden(this.s);
    this.store.set({
      gameId: id,
      bundle,
      loadError: null,
      pending: null,
      screen: replay ? 'review' : 'summary',
      ply: replay ? 0 : bundle.analysis.plies.length,
      spoilerFree: this.replayFor(bundle.game),
      flipped: false,
      coachCollapsed: false,
      deeperOpen: this.s.deeperPinned,
      changed: { plies: [], stamp: 0 },
      reviewProgress: progress,
    });
    void this.loadPersonal(id, bundle);
    // A link to a move (a principle violation, a key move) opens the step-through on that ply.
    if (this.openPly != null) {
      this.openAt(this.openPly);
    } else if (!replay && progress?.status === 'in_review' && hasEngineAnalysis(bundle)) {
      this.resumeReview();
    }
  }

  /** Resume an in-progress review at the first unexamined critical moment. */
  resumeReview(): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    const summary = reviewProgressSummary(bundle.analysis, this.s.reviewProgress);
    const target = resumePlyForReview(bundle.analysis, this.s.reviewProgress);
    this.startReview(null, target);
    if (summary.totalKeyMoments > 0 && summary.nextUnexaminedPly != null) {
      this.toast(tr('reviewAction.resumedAtPly', { ply: target, examined: summary.examinedKeyMoments, total: summary.totalKeyMoments }));
    }
  }

  /** Mark the current game as fully reviewed. */
  markReviewed(): void {
    const { bundle, gameId, reviewProgress } = this.s;
    if (!bundle || !gameId || !hasEngineAnalysis(bundle)) return;
    const next = markReviewComplete(reviewProgress, gameId, bundle.analysis);
    this.store.set({ reviewProgress: next });
    writeReviewProgress(next);
    this.toast(tr('reviewAction.markedReviewed'));
  }

  /** Reset persisted review progress for the current game back to unreviewed. */
  resetReviewProgress(): void {
    const { gameId } = this.s;
    if (!gameId) return;
    this.store.set({ reviewProgress: null });
    clearReviewProgress(gameId);
    this.toast(tr('reviewAction.progressReset'));
  }

  private noteExaminedPosition(ply: number): void {
    const { bundle, gameId, reviewProgress, coachCollapsed } = this.s;
    if (!bundle || !gameId || !hasEngineAnalysis(bundle) || isSpoilerHidden(this.s)) return;
    const next = recordExaminedPosition(reviewProgress, gameId, bundle.analysis, ply, {
      explanationVisible: !coachCollapsed,
    });
    if (!next) return;
    this.store.set({ reviewProgress: next });
    writeReviewProgress(next);
  }

  private noteExaminedVariation(ply: number, variationId: string): void {
    const { bundle, gameId, reviewProgress } = this.s;
    if (!bundle || !gameId || !hasEngineAnalysis(bundle) || isSpoilerHidden(this.s)) return;
    const next = recordExaminedVariation(reviewProgress, gameId, bundle.analysis, ply, variationId);
    if (!next) return;
    this.store.set({ reviewProgress: next });
    writeReviewProgress(next);
  }

  noteExaminedExplanation(ply = this.s.ply): void {
    const { bundle, gameId, reviewProgress } = this.s;
    if (!bundle || !gameId || !hasEngineAnalysis(bundle) || isSpoilerHidden(this.s)) return;
    const next = recordExaminedExplanation(reviewProgress, gameId, bundle.analysis, ply);
    if (!next) return;
    this.store.set({ reviewProgress: next });
    writeReviewProgress(next);
  }

  /* ------------------------------------------------- review across games */

  toggleSessionSetup(): void {
    const setup = this.s.sessionSetup;
    this.store.set({ sessionSetup: { ...setup, open: !setup.open, error: null } });
  }

  setSessionSpec(patch: Partial<SessionSpec>): void {
    const setup = this.s.sessionSetup;
    this.store.set({ sessionSetup: { ...setup, spec: { ...setup.spec, ...patch }, error: null } });
  }

  /**
   * Collect the stops for the chosen kind of move in the owner's recent analysed games and start
   * the session. Resolves with the first stop to open, or null (with the reason in the panel).
   */
  async startSession(): Promise<SessionStop | null> {
    const bundle = this.s.bundle;
    const setup = this.s.sessionSetup;
    if (!bundle || setup.loading) return null;
    const spec = setup.spec;
    this.store.set({ sessionSetup: { ...setup, loading: true, error: null } });
    try {
      const rows = await this.source.listLibrary(sessionQuery(spec, bundle.game));
      const games = await Promise.all(
        rows.map(async (row) => {
          const analysis = await this.source.getAnalysis(row.id).catch(() => null);
          if (!analysis) return null;
          // Older shells fill the owner side lazily; ask the game when the row lacks it.
          const owner = row.user_color !== undefined ? row.user_color : (await this.source.getGame(row.id)).user_color;
          return { row: { ...row, user_color: owner }, analysis };
        }),
      );
      const usable = games.filter((g): g is NonNullable<typeof g> => g !== null);
      const stops = collectStops(usable, spec.kind);
      if (stops.length === 0) {
        const what = KIND_LABEL[spec.kind].toLowerCase();
        this.store.set({
          sessionSetup: { ...this.s.sessionSetup, loading: false, error: tn('reviewAction.noSessionStops', usable.length, { what }) },
        });
        return null;
      }
      const session: ReviewSession = { spec, title: sessionTitle(spec, bundle.game), stops, index: 0, games: usable.length };
      this.store.set({ session, sessionSetup: { ...this.s.sessionSetup, open: false, loading: false } });
      return stops[0]!;
    } catch (e) {
      this.store.set({ sessionSetup: { ...this.s.sessionSetup, loading: false, error: errorText(e) } });
      return null;
    }
  }

  /** The next (or previous) stop, now current; null at either end. */
  sessionStep(delta: number): SessionStop | null {
    const session = this.s.session;
    if (!session) return null;
    const next = stepSession(session, delta);
    if (!next) return null;
    this.store.set({ session: next });
    return next.stops[next.index]!;
  }

  endSession(): void {
    this.store.set({ session: null });
  }

  async addRepertoireReply(choice?: string): Promise<void> {
    const s = this.s;
    const d = s.bundle?.repertoire_deviation;
    const pos = plyPosition(s);
    if (!pos || !s.bundle?.game.user_color || d?.deviation_by !== 'opponent' || s.ply !== d.deviation_ply
      || s.savingRepertoireReply || isSpoilerHidden(s)) return;
    const token = this.loadToken;
    this.stopAutoplay();
    this.store.set({ savingRepertoireReply: true });
    try {
      const replies = repertoireReplies(s);
      let uci = choice ?? replies[0]?.uci;
      if (!uci && this.source.analysePosition) {
        const evaluation = await this.source.analysePosition(pos.fen_after, 12);
        if (token !== this.loadToken || this.s.bundle?.repertoire_deviation !== d) return;
        uci = evaluation.lines[0]?.uci;
      }
      const reply = uci && playUci(pos.fen_after, uci);
      if (!uci || !reply) throw new Error(tr('reviewAction.noLegalReply'));
      await this.source.practiceAddRepertoireReply({
        repertoire_id: d.repertoire_id, fen_before: pos.fen_before, deviation_ply: d.deviation_ply,
        played_uci: d.played_uci, reply_uci: uci,
      });
      if (token !== this.loadToken) return;
      this.toast(tr('reviewAction.addedRepertoireReply', { san: reply.move.san, name: d.repertoire_name }));
      await this.refresh();
    } catch (e) {
      if (token === this.loadToken) this.toast(tr('reviewAction.couldNotAddReply', { error: errorText(e) }));
    } finally {
      // Another game may be saving its own reply by now; opening it cleared this one's flag.
      if (token === this.loadToken) this.store.set({ savingRepertoireReply: false });
    }
  }

  /** "Train this position": a reviewed move (by default the current one) becomes a puzzle in Train. */
  async addToTraining(ply = this.s.ply): Promise<void> {
    const { bundle, gameId } = this.s;
    const add = this.source.addTrainingPuzzle?.bind(this.source);
    if (!bundle || !gameId || !add || ply < 1) return;
    const key = trainingKey(gameId, ply);
    const prev = this.s.training[key];
    if (prev === 'busy' || prev?.puzzle_id) return;
    this.store.set({ training: { ...this.s.training, [key]: 'busy' } });
    try {
      const result = await add(gameId, ply);
      this.store.set({ training: { ...this.s.training, [key]: result } });
      this.toast(trainingMessage(result.status, result.solver_moves));
    } catch (e) {
      const { [key]: _drop, ...rest } = this.s.training;
      void _drop;
      this.store.set({ training: rest });
      this.toast(tr('reviewAction.couldNotAddTraining', { error: errorText(e) }));
    }
  }

  /**
   * Load the owner's own history for the personal context (habits, usual level). Only for a game
   * with exactly one owner side, and silently skipped when insights are unavailable: the review
   * never depends on it.
   */
  private async loadPersonal(id: string, bundle: ReviewBundle): Promise<void> {
    const run = ++this.personalRun;
    if (this.s.personal && (this.s.personal.gameId !== id || !bundle.game.user_color)) this.store.set({ personal: null });
    if (!bundle.game.user_color || typeof this.source.getInsights !== 'function') return;
    const speed = bundle.game.time_control.speed ?? null;
    const key = speed ?? 'any';
    let pending = this.personalReports.get(key);
    if (!pending) {
      const asked = this.source.getInsights({ speed, ...localClock(Date.now()) });
      pending = asked;
      this.personalReports.set(key, asked);
      asked.catch(() => {
        if (this.personalReports.get(key) === asked) this.personalReports.delete(key);
      });
    }
    try {
      const report = await pending;
      if (run === this.personalRun && this.s.gameId === id) this.store.set({ personal: { gameId: id, report, loadedAt: Date.now() } });
    } catch {
      /* no personal context: the review is complete without it */
    }
  }

  /** Open the real game immediately, with SAN/FEN navigation but no invented analysis. */
  private showUnanalysed(id: string, game: Parameters<typeof unanalysedBundle>[0]): void {
    const bundle = unanalysedBundle(game);
    const ply = Math.max(0, Math.min(this.openPly ?? 0, game.moves.length));
    this.openPly = null;
    this.store.set({
      gameId: id,
      bundle,
      cloudPreview: {},
      cloudPreviewSources: {},
      cloudGrades: {},
      loadError: null,
      screen: 'review',
      ply,
      spoilerFree: this.replayFor(game),
      flipped: false,
      coachCollapsed: false,
      deeperOpen: this.s.deeperPinned,
      changed: { plies: [], stamp: 0 },
    });
    this.cloud.applyPendingSeedIfReady(id);
    this.cloud.requestReviewSeed(id, this.loadToken);
    if (!this.cloud.isPlySeeded(ply)) this.cloud.scheduleFocusPrioritise(ply);
  }

  onAnalysisPartial(ev: AnalysisPartialEvent): void {
    this.cloud.onAnalysisPartial(ev);
  }

  gradeCloudOpening(id: string, token: number): Promise<void> {
    return this.cloud.gradeCloudOpening(id, token);
  }

  /**
   * Open the step-through on `ply`. Before the game has loaded the ply is remembered and applied
   * when the summary appears; a plain open never sets one, so "Start review" still starts at the
   * start position.
   */
  openAt(ply: number): void {
    if (!this.s.bundle) {
      this.openPly = ply;
      return;
    }
    this.openPly = null;
    this.startReview(null, ply);
  }

  /** Queue a game that has no analysis and wait for the first pass. */
  private async startAnalysis(id: string, token: number): Promise<void> {
    const patch = (change: Partial<PendingGame>) => {
      const cur = this.pendingOf(id);
      if (cur && token === this.loadToken) this.store.set({ pending: { ...cur, ...change } });
    };
    patch({ phase: 'requesting' });
    try {
      const game = await this.source.getGame(id);
      patch({ game });
      if (token === this.loadToken) this.showUnanalysed(id, game);
    } catch (e) {
      if (token === this.loadToken) this.store.set({ pending: null, loadError: errorText(e) });
      return;
    }
    try {
      const engine = await this.source.engineStatus();
      if (token !== this.loadToken) return;
      if (!engine.path && engine.candidates.length === 0) {
        patch({ phase: 'noengine', message: tr('reviewAction.noEngineFound') });
        return;
      }
      await this.source.requestAnalysis(id);
      await this.prioritiseOpen(id);
      // The queue answers with events; `queued` or `running` may already have arrived.
      if (this.pendingOf(id)?.phase === 'requesting') patch({ phase: 'queued' });
      if (token === this.loadToken && !this.cloud.isPlySeeded(this.s.ply)) {
        this.cloud.scheduleFocusPrioritise(this.s.ply);
      }
    } catch (e) {
      patch({ phase: 'failed', message: errorText(e) });
    }
  }

  private pendingOf(id: string): PendingGame | null {
    const p = this.s.pending;
    return p && p.id === id ? p : null;
  }

  /** Opening a review makes it the next pending game, without interrupting the active one. */
  private async prioritiseOpen(id: string): Promise<void> {
    if (typeof this.source.prioritiseAnalysis === 'function') {
      try {
        await this.source.prioritiseAnalysis(id);
      } catch (e) {
        // The request itself succeeded: the game still runs, only not next.
        if (this.s.gameId === id) this.toast(tr('reviewAction.couldNotPrioritise', { error: errorText(e) }));
      }
    }
    await this.refreshAnalysisQueue();
  }

  /** The depth the user's analysis setting asks for (what a plain request goes to). */
  private chosenDepth(): number {
    return targetDepth(this.s.settings.analysis_depth, this.s.settings.engine_depths);
  }

  /** The configured maximum depth: what Deepen goes to. */
  maximumDepth(): number {
    return targetDepth('maximum', this.s.settings.engine_depths);
  }

  /**
   * An analysis that stopped short of the depth the user chose: carry it on to that depth, no
   * further (the call is idempotent, and does nothing for a game that is queued or running).
   */
  private async ensureRefining(id: string, token: number): Promise<void> {
    try {
      await this.source.requestAnalysis(id);
      await this.prioritiseOpen(id);
    } catch (e) {
      if (token === this.loadToken) this.toast(tr('reviewAction.couldNotContinueAnalysis', { error: errorText(e) }));
    }
  }

  /** Run the analysis again for the open game (the settings' Recompute), to the chosen depth. */
  async recompute(): Promise<void> {
    const id = this.s.gameId;
    if (!id) return;
    try {
      await this.source.requestAnalysis(id);
      this.toast(tr('reviewAction.analysisQueued'));
    } catch (e) {
      this.toast(tr('reviewAction.couldNotStartAnalysis', { error: errorText(e) }));
    }
  }

  /** The Deepen button: take the open game's analysis down to the configured maximum depth. */
  async deepen(): Promise<void> {
    const id = this.s.gameId;
    if (!id) return;
    try {
      const outcome = await this.source.requestAnalysis(id, 'maximum');
      this.toast(outcome === 'queued' ? tr('reviewAction.deepeningToDepth', { depth: this.maximumDepth() }) : tr('reviewAction.alreadyInQueue'));
    } catch (e) {
      this.toast(tr('reviewAction.couldNotDeepen', { error: errorText(e) }));
    }
  }

  /** Try the analysis of a game that failed or was cancelled before it had a first pass. */
  retryAnalysis(): void {
    void this.loadGame(this.s.gameId, null, isReplayHidden(this.s));
  }

  async prioritiseAnalysis(): Promise<void> {
    const id = this.s.gameId;
    if (!id) return;
    try {
      const effect = heldByPause(this.s.analysisQueue, id) ? this.s.settings.queue_prioritise_paused ?? 'run' : null;
      const changed = await this.source.prioritiseAnalysis(id, true);
      this.toast(!changed ? tr('reviewAction.alreadyRunning')
        : effect === 'run' ? tr('boardView.analysisPending.toastRunNow')
          : effect === 'resume' ? tr('boardView.analysisPending.toastResumed')
            : effect === 'wait' ? tr('boardView.analysisPending.toastFrontPaused')
              : tr('reviewAction.prioritisedNext'));
      await this.refreshAnalysisQueue();
    } catch (e) {
      this.toast(tr('reviewAction.couldNotPrioritise', { error: errorText(e) }));
    }
  }

  async cancelAnalysis(): Promise<void> {
    const id = this.s.gameId;
    if (!id) return;
    try {
      await this.source.cancelAnalysis(id);
    } catch (e) {
      this.toast(tr('reviewAction.couldNotCancel', { error: errorText(e) }));
    }
  }

  /** `analysis-progress` for any game; only the open one matters here. */
  onProgress(p: AnalysisProgress): void {
    const s = this.s;
    if (p.gameId !== s.gameId) return;
    const live = { status: p.status, pass: p.pass, index: p.index ?? null, total: p.total, depth: p.depth, target: p.target };
    if (!s.bundle || !hasEngineAnalysis(s.bundle)) {
      const cur = this.pendingOf(p.gameId);
      if (!cur) return;
      const phase =
        p.status === 'queued' ? 'queued' : p.status === 'running' ? 'running' : p.status === 'failed' ? 'failed' : p.status === 'cancelled' ? 'cancelled' : cur.phase;
      this.store.set({
        pending: {
          ...cur,
          phase,
          progress: p,
          message: p.status === 'failed' ? (cur.message ?? tr('reviewAction.engineStoppedFirstPass')) : null,
        },
        analysis: live,
      });
      if (isPassDone(p)) void this.refresh();
      return;
    }
    this.store.set({ analysis: live });
    if (isPassDone(p)) void this.refresh();
  }

  /** Re-read the bundle after a stored pass or a repertoire edit and swap it in place. */
  async refresh(): Promise<void> {
    if (this.refreshing) {
      this.refreshAgain = true;
      return;
    }
    this.refreshing = true;
    do {
      // A pass may have finished for a different game while the last read was pending.
      this.refreshAgain = false;
      const id = this.s.gameId;
      const token = this.loadToken;
      try {
        const override = this.s.sessionOwnerOverride;
        const next = await this.source.getBundle(id, override ? { ownerOverride: override } : undefined);
        if (token !== this.loadToken) continue;
        const prev = this.s.bundle;
        if (!prev) {
          this.showBundle(id, next);
          continue;
        }
        // The habits belong to the side that is the reader's own.
        if (next.game.user_color !== prev.game.user_color) void this.loadPersonal(id, next);
        if (next.analysis.plies.length !== prev.analysis.plies.length) {
          this.store.set({
            bundle: next,
            pending: !hasEngineAnalysis(prev) && hasEngineAnalysis(next) ? null : this.s.pending,
          });
          continue;
        }
        const changed = changedPlies(prev.analysis, next.analysis);
        const gradeChanges = { ...this.s.gradeChanges };
        for (const ply of changed) {
          const prevPly = prev.analysis.plies[ply - 1];
          const nextPly = next.analysis.plies[ply - 1];
          if (prevPly && nextPly && prevPly.class !== nextPly.class) {
            const existing = gradeChanges[ply];
            gradeChanges[ply] = {
              ply,
              fromClass: existing ? existing.fromClass : prevPly.class,
              toClass: nextPly.class,
              fromDepth: existing ? existing.fromDepth : prev.analysis.depth,
              toDepth: next.analysis.depth,
              fromEpLoss: existing ? existing.fromEpLoss : prevPly.ep_loss,
              toEpLoss: nextPly.ep_loss,
            };
          }
        }
        this.store.set({ bundle: next, gradeChanges, changed: { plies: changed, stamp: Date.now() } });
      } catch (e) {
        if (token === this.loadToken) this.toast(tr('reviewAction.couldNotRefresh', { error: errorText(e) }));
      }
    } while (this.refreshAgain);
    this.refreshing = false;
  }

  /**
   * Mark `color` as yourself for the open game, or clear your side when clicking the side that
   * is already marked. Honours `settings.game_owner_scope` ('archive' saves to the archive;
   * 'session' keeps the override for this review only).
   */
  async toggleSelfColor(color: Color): Promise<void> {
    const bundle = this.s.bundle;
    const id = this.s.gameId;
    if (!bundle || !id) return;
    const current = bundle.game.user_color;
    const clearing = current === color;
    const targetSide: OwnerSide = clearing ? 'neither' : color === 'w' ? 'white' : 'black';
    const sideLabel = color === 'w' ? tr('summary.white') : tr('summary.black');
    const scope = this.s.settings.game_owner_scope ?? 'archive';

    if (scope === 'archive' && typeof this.source.setGameOwnerOverride === 'function') {
      const token = this.loadToken;
      try {
        await this.source.setGameOwnerOverride(id, targetSide);
        this.personalReports.clear();
        // Another game may be open by now: its own side stays as it is.
        if (token === this.loadToken) {
          this.store.set({
            sessionOwnerOverride: null,
            ...(clearing ? {} : { flipped: false }),
          });
          await this.refresh();
        }
        this.onOwnershipChanged?.();
        this.toast(clearing ? tr('reviewAction.clearedYourSide') : tr('reviewAction.markedSideAsYou', { side: sideLabel }));
      } catch (e) {
        this.toast(tr('reviewAction.couldNotUpdateSide', { error: errorText(e) }));
      }
      return;
    }

    this.store.set({
      sessionOwnerOverride: targetSide,
      ...(clearing ? {} : { flipped: false }),
    });
    await this.refresh();
    this.toast(
      clearing ? tr('reviewAction.clearedYourSideSession') : tr('reviewAction.markedSideAsYouSession', { side: sideLabel }),
    );
  }

  /* --------------------------------------------------------------- navigation */

  private clearTransient(): Partial<ReturnType<() => typeof this.store.state>> {
    this.explore.cancelBranchAnalysis();
    this.explore.clearVariationTimer();
    this.tools.cancelTransient();
    this.playout.cancelTransient();
    return {
      variation: null,
      retry: null,
      explore: null,
      promotion: null,
      hover: null,
      guess: null,
      compare: null,
      threat: null,
      whyNot: null,
      playout: null,
    };
  }

  startReview(filter: NavFilter | null = null, ply?: number, guide: GuideState | null = null): void {
    this.cancelPendingNavigation();
    // A plain "Start review" opens on the start position, like chess.com; only a class tour
    // ("show me my blunders") jumps straight to its first match.
    const first = ply ?? (filter ? this.firstTarget(filter) : 0);
    const target = clampPly(first, totalPlies(this.s));
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      filter,
      guide,
      ply: target,
      deeperOpen: this.s.deeperPinned,
    });
    this.noteExaminedPosition(target);
    this.speakCard();
    if (this.s.gameId && (!this.s.bundle || !hasEngineAnalysis(this.s.bundle))) {
      this.cloud.requestReviewSeed(this.s.gameId, this.loadToken);
      if (!this.cloud.isPlySeeded(target)) this.cloud.scheduleFocusPrioritise(target);
    }
  }

  private firstTarget(filter: NavFilter | null): number {
    const targets = reviewTargets(this.s, filter);
    return targets[0] ?? 0;
  }

  /** The side the settings highlight, as a colour; null for both or while the owner is unknown. */
  private settingsSide(): Color | null {
    const owner = this.s.bundle?.game.user_color;
    const who = this.s.settings.highlight_key_moves_for;
    if (!owner || who === 'both') return null;
    return who === 'me' ? owner : owner === 'w' ? 'b' : 'w';
  }

  /** Step through the key moments with the guide open, from the first one (of `side`, if given). */
  startTour(side: Color | null = this.settingsSide()): void {
    this.startReview(null, guideTargets(this.s, side)[0] ?? 0, { side, seen: [] });
  }

  /** Open the guide where the review stands; the board does not move. */
  openGuide(): void {
    if (!this.s.bundle || this.s.guide || isSpoilerHidden(this.s)) return;
    this.store.set({ guide: { side: this.settingsSide(), seen: [] }, filter: null });
  }

  closeGuide(): void {
    if (this.s.guide) this.store.set({ guide: null });
  }

  setGuideSide(side: Color | null): void {
    const guide = this.s.guide;
    if (!guide || guide.side === side) return;
    this.store.set({ guide: { ...guide, side } });
  }

  /**
   * Remember the stop on the board as seen. Runs on every state change, so a move that becomes a
   * stop while it is shown (a deeper pass, other stop types, the other side) counts as well.
   */
  private noteGuideStop(): void {
    const { guide, ply } = this.s;
    if (!guide || guide.seen.includes(ply) || !guideTargets(this.s, guide.side).includes(ply)) return;
    this.store.set({ guide: { ...guide, seen: [...guide.seen, ply] } });
  }

  backToSummary(): void {
    this.stopAll();
    this.store.set({ ...this.clearTransient(), screen: 'summary', ply: totalPlies(this.s), filter: null, guide: null });
  }

  goto(ply: number, opts: { keepAutoplay?: boolean; onApplied?: () => void } = {}): void {
    if (!this.s.bundle) return;
    if (!opts.keepAutoplay) this.stopAutoplay();
    const next = clampPly(ply, totalPlies(this.s));
    if (
      next === this.navigationPly() &&
      this.s.screen === 'review' &&
      !this.s.variation &&
      !this.s.guess &&
      !this.s.retry &&
      !this.s.explore &&
      !this.s.promotion &&
      !this.s.hover &&
      (!this.s.deeperOpen || this.s.deeperPinned)
    ) {
      opts.onApplied?.();
      return;
    }
    this.pendingPly = next;
    if (opts.onApplied) this.pendingNavCallbacks.push(opts.onApplied);
    if (this.navFrame != null) return;
    const generation = this.navGeneration;
    this.navFrame = requestFrame(() => {
      if (generation !== this.navGeneration) return;
      this.navFrame = null;
      const target = this.pendingPly;
      this.pendingPly = null;
      const callbacks = this.pendingNavCallbacks;
      this.pendingNavCallbacks = [];
      if (target == null || !this.s.bundle) return;
      this.store.set({ ...this.clearTransient(), screen: 'review', ply: target, deeperOpen: this.s.deeperPinned });
      this.noteExaminedPosition(target);
      this.speakCard();
      if (!this.cloud.isPlySeeded(target)) this.cloud.scheduleFocusPrioritise(target);
      for (const cb of callbacks) cb();
    });
  }

  private cancelPendingNavigation(): void {
    this.navGeneration++;
    if (this.navFrame != null) cancelFrame(this.navFrame);
    this.navFrame = null;
    this.pendingPly = null;
    this.pendingNavCallbacks = [];
  }

  private navigationPly(): number {
    return this.pendingPly ?? this.s.ply;
  }

  next(): void {
    if (this.s.variation?.kind === 'preview') this.stepPreviewLine(1);
    else this.goto(this.navigationPly() + 1);
  }
  prev(): void {
    if (this.s.variation?.kind === 'preview') this.stepPreviewLine(-1);
    else this.goto(this.navigationPly() - 1);
  }
  first(): void {
    this.goto(0);
  }
  last(): void {
    this.goto(totalPlies(this.s));
  }

  nextKey(): void {
    const tgt = nextTarget(reviewTargets(this.s), this.navigationPly());
    if (tgt != null) this.goto(tgt);
    else this.toast(this.s.filter ? tr('reviewAction.lastFilteredMove') : tr('reviewAction.noMoreKeyMoves'));
  }

  prevKey(): void {
    const tgt = prevTarget(reviewTargets(this.s), this.navigationPly());
    if (tgt != null) this.goto(tgt);
    else this.toast(tr('reviewAction.noEarlierKeyMove'));
  }

  clearFilter(): void {
    this.store.set({ filter: null });
  }

  flip(): void {
    this.store.set({ flipped: !this.s.flipped });
  }

  /* ----------------------------------------------------------------- autoplay */

  toggleAutoplay(): void {
    if (this.s.autoplay) this.stopAutoplay();
    else this.startAutoplay();
  }

  private startAutoplay(): void {
    if (this.s.screen !== 'review') this.store.set({ screen: 'review' });
    if (this.navigationPly() >= totalPlies(this.s)) this.goto(0, { keepAutoplay: true });
    this.store.set({ autoplay: true });
    this.scheduleAutoplay();
  }

  private scheduleAutoplay(): void {
    this.clearAutoplayTimer();
    if (!this.s.autoplay) return;
    const narrated = this.s.settings.voice && this.voice.canSpeak(this.s.settings.voice_options);
    const step = () => {
      if (!this.s.autoplay) return;
      if (this.navigationPly() >= totalPlies(this.s)) {
        this.stopAutoplay();
        return;
      }
      this.goto(this.navigationPly() + 1, {
        keepAutoplay: true,
        // Wait for the board and narration to reach this ply before arming another step.
        onApplied: () => {
          if (!this.s.autoplay) return;
          if (this.s.ply >= totalPlies(this.s) || reviewTargets(this.s).includes(this.s.ply)) {
            // Let the landing card finish speaking. Manual stop also cancels speech.
            this.store.set({ autoplay: false });
          } else {
            this.scheduleAutoplay();
          }
        },
      });
    };
    const arm = () => {
      if (this.s.autoplay) this.autoplayTimer = window.setTimeout(step, narrated ? 350 : AUTOPLAY_MS);
    };
    if (narrated) this.voice.onIdle(arm);
    else arm();
  }

  stopAutoplay(): void {
    this.clearAutoplayTimer();
    if (this.s.autoplay) this.store.set({ autoplay: false });
    this.voice.cancel();
  }

  private clearAutoplayTimer(): void {
    if (this.autoplayTimer != null) window.clearTimeout(this.autoplayTimer);
    this.autoplayTimer = null;
  }

  stopAll(): void {
    this.cloud.stopCoverage();
    this.cancelPendingNavigation();
    this.explore.cancelBranchAnalysis();
    this.stopAutoplay();
    this.explore.clearVariationTimer();
  }

  /* ------------------------------------------ variations, retry, explore, trees */

  toggleShow(): void { this.explore.toggleShow(); }
  show(): void { this.explore.show(); }
  best(): void { this.explore.best(); }
  visual(button: VisualButton): void { this.explore.visual(button); }
  practiceMove(ply: number): void { this.explore.practiceMove(ply); }
  startRetry(): void { this.explore.startRetry(); }
  retryMove(uci: string): void { this.explore.retryMove(uci); }
  retryHint(): void { this.explore.retryHint(); }
  retryReveal(): void { this.explore.retryReveal(); }
  endRetry(): void { this.explore.endRetry(); }
  startExplore(): void { this.explore.startExplore(); }
  exploreMove(uci: string): void { this.explore.exploreMove(uci); }
  exploreUndo(): void { this.explore.exploreUndo(); }
  exitExplore(): void { this.explore.exitExplore(); }
  startSpoilerFree(side?: Color | 'both'): void { this.explore.startSpoilerFree(side); }
  spoilerMove(uci: string): void { this.explore.spoilerMove(uci); }
  revealSpoilerFree(): void { this.explore.revealSpoilerFree(); }
  exitSpoilerFree(): void { this.explore.exitSpoilerFree(); }
  attachBranchToBookmark(ply: number, branch: NamedBranch): ReviewBookmark[] { return this.explore.attachBranchToBookmark(ply, branch); }
  loadSavedBranch(bookmark: ReviewBookmark, branch: NamedBranch, targetNodeId?: string): void { this.explore.loadSavedBranch(bookmark, branch, targetNodeId); }

  /* ---------------------------------------------------------------- promotion */

  requestPromotion(from: string, to: string, color: 'w' | 'b', context: 'retry' | 'explore' | 'guess' | 'playout' | 'spoiler' | 'journal' | 'whynot'): void {
    this.store.set({ promotion: { from, to, color, context } });
  }

  choosePromotion(piece: 'q' | 'r' | 'b' | 'n'): void {
    const pr = this.s.promotion;
    if (!pr) return;
    const uci = `${pr.from}${pr.to}${piece}`;
    if (pr.context === 'retry') this.retryMove(uci);
    else if (pr.context === 'guess') this.guessMove(uci);
    else if (pr.context === 'playout') void this.playoutMove(uci);
    else if (pr.context === 'spoiler') this.spoilerMove(uci);
    else if (pr.context === 'journal') this.journalPickMove(uci);
    else if (pr.context === 'whynot') void this.whyNotMove(uci);
    else this.exploreMove(uci);
  }

  cancelPromotion(): void {
    this.store.set({ promotion: null });
  }

  /* --------------------------------------------- compare, threat, why not, chat */

  openCompare(): void { this.tools.openCompare(); }
  closeCompare(): void { this.tools.closeCompare(); }
  selectCompareCandidate(id: string): void { this.tools.selectCompareCandidate(id); }
  stepCompareCandidate(id: string, delta: number): void { this.tools.stepCompareCandidate(id, delta); }
  jumpCompareCandidate(id: string, idx: number): void { this.tools.jumpCompareCandidate(id, idx); }
  exploreFromCompare(id: string): void { this.tools.exploreFromCompare(id); }
  openThreat(): Promise<void> { return this.tools.openThreat(); }
  closeThreat(): void { this.tools.closeThreat(); }
  selectThreatTab(tab: ThreatTab): void { this.tools.selectThreatTab(tab); }
  stepThreat(delta: number): void { this.tools.stepThreat(delta); }
  jumpThreat(idx: number): void { this.tools.jumpThreat(idx); }
  openWhyNot(): void { this.tools.openWhyNot(); }
  closeWhyNot(): void { this.tools.closeWhyNot(); }
  whyNotMove(uci: string): Promise<void> { return this.tools.whyNotMove(uci); }
  askWhyNot(input: string): Promise<void> { return this.tools.askWhyNot(input); }
  whyNotAgain(): void { this.tools.whyNotAgain(); }
  stepWhyNot(delta: number): void { this.tools.stepWhyNot(delta); }
  jumpWhyNot(idx: number): void { this.tools.jumpWhyNot(idx); }
  showWhyNotRefutation(): void { this.tools.showWhyNotRefutation(); }
  toggleCoachChat(open?: boolean): void { this.tools.toggleCoachChat(open); }
  setCoachChatDraft(draft: string): void { this.tools.setCoachChatDraft(draft); }
  clearCoachChat(): void { this.tools.clearCoachChat(); }
  tellCoach(reply: BuiltInReply): void { this.tools.tellCoach(reply); }
  askCoach(question: string, model: string | null = null): Promise<void> { return this.tools.askCoach(question, model); }
  goToCoachTopic(about: CoachAbout): void { this.tools.goToCoachTopic(about); }
  playCoachLine(fen: string, ucis: string[], label: string): void { this.tools.playCoachLine(fen, ucis, label); }

  /* ----------------------------------------------------------- playout vs SF */

  startPlayout(opts: { rating?: number | null; userColor?: Color } = {}): Promise<void> { return this.playout.startPlayout(opts); }
  playoutMove(uci: string): Promise<void> { return this.playout.playoutMove(uci); }
  playoutTakeback(): void { this.playout.playoutTakeback(); }
  playoutHint(): Promise<void> { return this.playout.playoutHint(); }
  finishPlayout(): Promise<void> { return this.playout.finishPlayout(); }
  inspectPlayout(side: 'original' | 'practice', offset: number): void { this.playout.inspectPlayout(side, offset); }
  savePlayoutAsBranch(name: string): boolean { return this.playout.savePlayoutAsBranch(name); }
  closePlayout(): void { this.playout.closePlayout(); }

  /* ------------------------------------ journal, tablebase, find games, pin/pgn */

  toggleDecisionJournal(tab?: 'entry' | 'calibration' | 'history'): void { this.panels.toggleDecisionJournal(tab); }
  closeDecisionJournal(): void { this.panels.closeDecisionJournal(); }
  setDecisionJournalTab(tab: 'entry' | 'calibration' | 'history'): void { this.panels.setDecisionJournalTab(tab); }
  startNewDecisionAssessment(): void { this.panels.startNewDecisionAssessment(); }
  updateDecisionDraft(patch: Partial<Pick<DecisionDraft, 'userEval' | 'confidence' | 'reasoning' | 'tags'>>): void { this.panels.updateDecisionDraft(patch); }
  setDecisionEval(userEval: EvalAssessment): void { this.panels.setDecisionEval(userEval); }
  setDecisionConfidence(confidence: ConfidenceLevel): void { this.panels.setDecisionConfidence(confidence); }
  toggleDecisionTag(tag: string): void { this.panels.toggleDecisionTag(tag); }
  journalPickMove(uci: string): void { this.panels.journalPickMove(uci); }
  journalPickMoveInput(input: string): boolean { return this.panels.journalPickMoveInput(input); }
  submitDecisionJournal(): void { this.panels.submitDecisionJournal(); }
  deleteDecisionJournalEntry(id: string): void { this.panels.deleteDecisionJournalEntry(id); }
  toggleTablebase(): void { this.panels.toggleTablebase(); }
  loadTablebaseForActiveFen(): Promise<void> { return this.panels.loadTablebaseForActiveFen(); }
  setTablebaseNetwork(enabled: boolean): Promise<void> { return this.panels.setTablebaseNetwork(enabled); }
  toggleFindInGames(): void { this.panels.toggleFindInGames(); }
  morePositionMatches(): void { this.panels.morePositionMatches(); }
  loadPositionMatchesForActiveFen(resetLimit = true): Promise<void> { return this.panels.loadPositionMatchesForActiveFen(resetLimit); }
  toggleDeeper(): void { this.panels.toggleDeeper(); }
  toggleDeeperPin(): void { this.panels.toggleDeeperPin(); }
  toggleGradeExplain(): void { this.panels.toggleGradeExplain(); }
  pinCurrentBoard(): void { this.panels.pinCurrentBoard(); }
  unpinBoard(): void { this.panels.unpinBoard(); }
  jumpToPinnedBoard(): void { this.panels.jumpToPinnedBoard(); }
  openExportPgn(open: boolean): void { this.panels.openExportPgn(open); }

  /* ----------------------------------------------------------------- settings */

  /** Why the last `updateSettings` failed, for screens that want to say more than the toast. */
  lastSettingsError: string | null = null;

  /** The tail of the settings-write queue: backend writes run one at a time, in the order asked. */
  private settingsWrites: Promise<unknown> = Promise.resolve();
  /** Bumped by every settings change, so an answer can tell whether a newer change followed it. */
  private settingsSeq = 0;

  /** Run `write` after every earlier settings write has settled, whatever their outcome. */
  private queueSettingsWrite<T>(write: () => Promise<T>): Promise<T> {
    const run = this.settingsWrites.then(write, write);
    this.settingsWrites = run.catch(() => undefined);
    return run;
  }

  /**
   * Save a settings change. Resolves false (and reverts the change) when the backend refused it.
   *
   * The change shows at once; the backend writes are queued so two quick changes can never reach
   * the backend out of order. Each write sends the settings as they are when its turn comes (every
   * change made so far), and a refused write undoes only the keys of its own patch.
   */
  async updateSettings(patch: Partial<ReviewSettings>): Promise<boolean> {
    this.lastSettingsError = null;
    const before = this.s.settings;
    const settings = { ...before, ...patch };
    const seq = ++this.settingsSeq;
    this.store.set({ settings });
    if (!settings.voice) this.voice.cancel();
    // Load a neural voice in the background as soon as read-aloud will need it.
    else if (patch.voice || patch.voice_options) void this.voice.warm(settings.voice_options);
    try {
      let sent = settings;
      const saved = await this.queueSettingsWrite(() => {
        sent = this.s.settings;
        return this.source.setSettings(sent);
      });
      // The backend answers with what it stored (it can normalise, e.g. the engine path). A newer
      // change is still on its way, so its own answer carries the stored state instead.
      if (saved && seq === this.settingsSeq && JSON.stringify(saved) !== JSON.stringify(sent)) {
        this.store.set({ settings: { ...sent, ...saved } });
      }
      if (
        (['coach_addressing', 'coach_persona', 'coach_detail'] as const)
          .some((key) => patch[key] !== undefined && patch[key] !== before[key]) &&
        this.s.bundle &&
        this.s.gameId
      ) {
        void this.refresh();
      }
      return true;
    } catch (e) {
      // Undo only this patch, and only where no newer change has replaced its value since.
      const current = this.s.settings;
      const reverted: Record<string, unknown> = { ...current };
      for (const key of Object.keys(patch) as (keyof ReviewSettings)[]) {
        if (JSON.stringify(current[key]) === JSON.stringify(settings[key])) reverted[key] = before[key];
      }
      this.store.set({ settings: reverted as unknown as ReviewSettings });
      this.lastSettingsError = errorText(e);
      this.toast(tr('reviewAction.couldNotSaveSetting', { error: errorText(e) }));
      return false;
    }
  }

  /**
   * The page has another language: the coach says everything on the screen again, from the stored
   * analysis. Nothing is searched. The threat and "why not" panels close, as only a search could
   * fill them again.
   */
  async languageChanged(): Promise<void> {
    this.voice.cancel();
    this.closeThreat();
    this.closeWhyNot();
    const { bundle, gameId } = this.s;
    if (!bundle || !gameId) return;
    if (hasEngineAnalysis(bundle)) await this.refresh();
    else await this.cloud.regradeCloudOpening(gameId);
    if (this.s.gameId !== gameId) return;
    this.store.set({ coachChat: retoldTalk(this.s) });
    await this.explore.regradeExplored();
  }

  /**
   * Turn the during-game analysis on or off. Turning it on needs the user's explicit
   * acknowledgement of the policy warning (the backend refuses without it). It rejects with the
   * backend's message so the dialog can show it.
   */
  async setSealedLive(enabled: boolean, acknowledged: boolean): Promise<void> {
    const seq = ++this.settingsSeq;
    // Queued behind any pending settings write, and built from the settings as they are then.
    let next = { ...this.s.settings, sealed_live: enabled };
    const saved = await this.queueSettingsWrite(() => {
      next = { ...this.s.settings, sealed_live: enabled };
      return this.source.setSettings(next, enabled ? { acknowledgedWarning: acknowledged } : {});
    });
    const sealed = saved?.sealed_live ?? enabled;
    // A newer change is still on its way: keep it, and take only this switch from the answer.
    if (seq === this.settingsSeq) this.store.set({ settings: { ...next, ...saved, sealed_live: sealed } });
    else this.store.set({ settings: { ...this.s.settings, sealed_live: sealed } });
  }

  async setClassLabel(cls: keyof ReviewSettings['class_labels'], label: string): Promise<void> {
    const labels = { ...this.s.settings.class_labels };
    if (label.trim()) labels[cls] = label;
    else delete labels[cls];
    await this.updateSettings({ class_labels: labels });
  }

  openSettings(open: boolean): void {
    this.store.set({ settingsOpen: open });
  }

  toggleExpanded(key: string): void {
    this.store.set({ expanded: { ...this.s.expanded, [key]: !this.s.expanded[key] } });
  }

  /* -------------------------------------------------------------------- voice */

  speakCard(): void {
    if (!this.s.settings.voice || this.s.screen !== 'review' || isReplayHidden(this.s)) return;
    const note = effectivePlyNote(this.s);
    if (!note) return;
    this.voice.speakNote(note, this.s.settings, this.noteRewrite());
  }

  /** The words that stand in for the note on the card, or will once the model has answered. */
  private noteRewrite(): string | null | Promise<NoteInFull | undefined> {
    const text = (note: RichNote) => note.segments.map((seg) => (seg.kind === 'move' ? seg.san ?? seg.text : seg.text)).join('');
    const expected = () => {
      const key = this.s.richNotesHidden ? null : richNoteKey(this.s);
      return key ? this.expectRewrite?.(key) ?? null : null;
    };
    const first = expected();
    if (!(first instanceof Promise)) return first && text(first);
    const { gameId, ply } = this.s;
    const here = () => this.s.screen === 'review' && this.s.gameId === gameId && this.s.ply === ply;
    const words = async () => {
      let note = await first;
      // A deeper search or another setting asks for the same move again.
      while (note === undefined) {
        if (!here()) return null;
        note = await expected();
      }
      return note && text(note);
    };
    // A model that takes too long must not leave the coach silent or hold up autoplay.
    let timer: ReturnType<typeof setTimeout>;
    const late = new Promise<null>((done) => {
      timer = globalThis.setTimeout(() => done(null), REWRITE_SPEECH_WAIT_MS);
      this.rewriteTimers.add(timer);
    });
    return Promise.race([words(), late]).catch(() => null).then((rewrite) => {
      globalThis.clearTimeout(timer);
      this.rewriteTimers.delete(timer);
      const note = here() && !isReplayHidden(this.s) ? effectivePlyNote(this.s) : null;
      return note ? { note, rewrite } : undefined;
    });
  }

  toast(msg: string): void {
    if (this.toastTimer != null) globalThis.clearTimeout(this.toastTimer);
    this.store.set({ toast: msg });
    this.toastTimer = globalThis.setTimeout(() => this.store.set({ toast: null }), 2600) as unknown as number;
  }

  /* ----------------------------------------------------------------- keyboard */

  handleKey(a: KeyAction): void {
    const s = this.s;
    if (a === 'escape') {
      if (s.promotion) this.cancelPromotion();
      else if (s.settingsOpen) this.openSettings(false);
      else if (s.exportOpen) this.openExportPgn(false);
      else if (s.decisionJournal?.open) this.closeDecisionJournal();
      else if (s.playout) this.closePlayout();
      else if (s.compare) this.closeCompare();
      else if (s.threat) this.closeThreat();
      else if (s.whyNot) this.closeWhyNot();
      else if (s.guess) this.endGuess();
      else if (s.explore) this.exitExplore();
      else if (s.retry) this.endRetry();
      else if (s.variation) this.explore.setVariation(null);
      else if (s.autoplay) this.stopAutoplay();
      return;
    }
    if (s.settingsOpen || s.promotion || s.guess || s.exportOpen) return;
    if (s.screen === 'summary') {
      if (a === 'flip') this.flip();
      else if (a === 'nextKey') this.startTour();
      else if (a === 'next') this.startReview();
      return;
    }
    // The replay's own controls leave these out: each would give away the engine's view or the ending.
    if (isReplayHidden(s) && ['last', 'best', 'retry', 'toggleShow', 'nextKey', 'prevKey'].includes(a)) return;
    if (s.compare && (a === 'prev' || a === 'next')) {
      this.stepCompareCandidate(s.compare.activeId, a === 'next' ? 1 : -1);
      return;
    }
    if (s.threat && (a === 'prev' || a === 'next')) {
      this.stepThreat(a === 'next' ? 1 : -1);
      return;
    }
    if (s.whyNot && (a === 'prev' || a === 'next')) {
      this.stepWhyNot(a === 'next' ? 1 : -1);
      return;
    }
    switch (a) {
      case 'prev':
        return this.prev();
      case 'next':
        return this.next();
      case 'prevKey':
        return this.prevKey();
      case 'nextKey':
        return this.nextKey();
      case 'first':
        return this.first();
      case 'last':
        return this.last();
      case 'flip':
        return this.flip();
      case 'best':
        return this.best();
      case 'retry':
        return this.startRetry();
      case 'toggleShow':
        return this.toggleShow();
      case 'explore':
        return s.explore ? this.exitExplore() : this.startExplore();
    }
  }
}

function errorText(e: unknown): string {
  return localizeError(e);
}

export { retryEligible };
