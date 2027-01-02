import { localClock } from '../logic/insightsTime';
import { writeDeeperPinned } from '../data/coachPrefs';
import { Chess } from 'chess.js';
import type { AnalysisPartialEvent, AnalysisProgress, AppSource, ArchiveExplorer, ContinuousStatus, QueueSnapshot, ReviewSeed } from '../data/appTypes';
import { formatSeconds, isTimeMode, targetTimeMs } from '../logic/timedAnalysis';
import { enrichBranchGrade } from '../data/coachGen';
import { playUci } from '../data/chessutil';
import { readReviewBookmarks, writeReviewBookmarks, type NamedBranch, type ReviewBookmark } from '../data/reviewBookmarks';
import { readDecisionEntries, removeDecisionEntry, writeDecisionEntry } from '../data/decisionJournal';
import {
  compareDecisionWithCoach,
  createDraftForPly,
  parseCandidateMove,
  type ConfidenceLevel,
  type DecisionDraft,
  type EvalAssessment,
} from '../logic/decisionJournal';
import { clearReviewProgress, readReviewProgress, writeReviewProgress } from '../data/reviewProgress';
import { nextPositionSearchLimit, POSITION_SEARCH_STEP } from '../ui/positionMatches';
import {
  markReviewComplete,
  recordExaminedExplanation,
  recordExaminedPosition,
  recordExaminedVariation,
  resumePlyForReview,
  reviewProgressSummary,
  type ReviewProgress,
} from '../logic/reviewProgress';
import { retryEligible, type AnalysisDepth, type Arrow, type Color, type EvaluationSource, type OwnerSide, type PositionEvaluation, type ReviewBundle, type ReviewSettings, type Span, type VisualButton } from '../data/types';
import { exploreAt, exploreIndex, exploreSteps, hasExploreLine } from '../logic/exploreLine';
import { writeVariationLines } from '../data/reviewPrefs';
import { makeBranchFeedback, positionEvaluationAfterLine, positionEvaluationAt, terminalScore, type BranchFeedback, type BranchFeedbackInput } from '../logic/branch';
import { buildCompareState, jumpCandidate, selectCandidate, stepCandidate } from '../logic/compare';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { replySamples } from '../logic/risky';
import type { KeyAction } from '../logic/keyboard';
import { clampPly, nextTarget, prevTarget, type NavFilter } from '../logic/nav';
import { isPassDone } from '../logic/library';
import { buildPlayoutComparison } from '../logic/playout';
import { PracticeSession } from '../logic/practice';
import { heldByPause, targetDepth } from '../logic/queue';
import { changedPlies, isNotAnalysed, needsContinuing } from '../logic/refine';
import { isSpoilerHidden as isReplayHidden, recordSpoilerChoice } from '../logic/spoilerFree';
import { applyThreatTab, defaultThreatTab, fallbackThreatReport, jumpThreatState, stepThreatState, type ThreatTab } from '../logic/threat';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import { evaluateRetry } from '../logic/retry';
import { createBranchFromUcis, flattenBranchPath } from '../logic/variationTree';
import { Voice, type NoteInFull } from '../ui/voice';
import { richNoteKey, type NoteRewriter, type RichNote } from './noteRewriter';
import {
  START_FEN,
  activeFen,
  canRetry,
  cloudGradeAt,
  displayedScore,
  effectivePlyAnalysis,
  effectivePlyNote,
  effectivePlyPosition,
  isCloudOnlySource,
  isHiddenCloud,
  isSpoilerHidden,
  previewAt,
  visiblePreview,
  fenAtPly,
  guideTargets,
  plyAnalysis,
  plyPosition,
  repertoireReplies,
  totalPlies,
  trainingKey,
  turnOf,
  reviewTargets,
  trickyAt,
  gradeExplainShown,
} from './selectors';
import type { InsightsReport } from '../data/insightsTypes';
import {
  applyExplanation,
  chooseCandidate,
  failWhyNot,
  fallbackCandidateExplanation,
  jumpWhyNotState,
  resetWhyNot,
  showRefutation,
  startWhyNot,
  stepWhyNotState,
} from '../logic/whyNot';
import {
  chatHistory,
  applyCoachProgress,
  coachAiConfigured,
  failCoachTurn,
  pushAssistantTurn,
  pushUserTurn,
  resetCoachChatMessages,
  tellBuiltIn,
  type BuiltInReply,
  type CoachAbout,
} from '../logic/coachChat';
import { speechLanguageName } from '../logic/speechLanguage';
import { t as tr, tn } from '../i18n';
import { localizeError } from '../i18n/errors';
import { spansToPlain } from '../ui/format';
import { coachMayAnswer, coachTarget, currentTalk, plyFrom, retoldTalk, reviewCoachView } from './coachContext';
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
import type { AppState, ExploreState, PendingGame, Store, Variation } from './store';

const AUTOPLAY_MS = 1250;
const VARIATION_MS = 850;
/** How far into the game the cloud walk looks; the cloud rarely knows positions past this. */
const CLOUD_OPENING_PLIES = 40;
const BRANCH_DEPTH = 10;
/** Depth of the search behind the two engine lines: choosing between moves needs a closer look. */
const VARIATION_LINES_DEPTH = 16;
const FOCUS_DEBOUNCE_MS = 120;

function requestFrame(fn: () => void): number {
  if (typeof globalThis.requestAnimationFrame === 'function') return globalThis.requestAnimationFrame(fn);
  return globalThis.setTimeout(fn, 16) as unknown as number;
}

function cancelFrame(id: number): void {
  if (typeof globalThis.cancelAnimationFrame === 'function') globalThis.cancelAnimationFrame(id);
  else globalThis.clearTimeout(id);
}

/** FEN identity for "is this the same position", ignoring halfmove and move counters. */
function positionKey(fen: string): string {
  return fen.split(/\s+/).slice(0, 4).join(' ');
}

const t = (text: string): Span => ({ kind: 'text', text });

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
  private variationTimer: number | null = null;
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
  private coverageRun = 0;
  private cloudInFlight: Promise<void> | null = null;
  /** The load token the cloud opening walk last ran for (one walk per opened game). */
  private cloudSweep = -1;
  private cloudReads: { token: number; reads: Map<number, Promise<void>> } = { token: -1, reads: new Map() };
  private refreshing = false;
  private refreshAgain = false;
  private unlive: (() => void) | null = null;
  private unqueue: (() => void) | null = null;
  private unpartial: (() => void) | null = null;
  private uncontinuous: (() => void) | null = null;
  private reviewActive = false;
  private lastReviewGameSent: string | null | undefined = undefined;
  private seedInFlight: { gameId: string; token: number } | null = null;
  private seedQueued: { gameId: string; token: number } | null = null;
  private pendingSeed: { token: number; gameId: string; seed: ReviewSeed } | null = null;
  private focusTimer: ReturnType<typeof setTimeout> | null = null;
  private lastFocusSent: { token: number; gameId: string; ply: number } | null = null;
  private navFrame: number | null = null;
  private pendingPly: number | null = null;
  private pendingNavCallbacks: (() => void)[] = [];
  private navGeneration = 0;
  private branchGeneration = 0;
  private branchInFlight = false;
  private branchQueue: { fen: string; generation: number }[] = [];
  private branchCache = new Map<string, PositionEvaluation>();
  private linesCache = new Map<string, PositionEvaluation>();
  private linesInFlight = false;
  private threatToken = 0;
  private whyNotToken = 0;
  private coachChatToken = 0;
  private tablebaseToken = 0;
  private positionLookupToken = 0;
  private positionLookupLimit: number = POSITION_SEARCH_STEP[0];
  private positionPollTimer: ReturnType<typeof setTimeout> | null = null;
  private playoutSession: PracticeSession | null = null;
  private playoutToken = 0;

  constructor(
    readonly store: Store,
    private readonly source: AppSource,
    live: LiveModel,
    private readonly onOwnershipChanged?: () => void,
  ) {
    this.stopCloudPreview = store.subscribe(() => {
      void this.previewCloudPosition();
      this.maybeGradeCloudOpening();
      void this.loadTrickySamples();
      this.syncActivePanels();
      void this.loadVariationLines();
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
    if (typeof source.onContinuousAnalysis === 'function') {
      void source.onContinuousAnalysis((status) => this.onContinuous(status)).then((off) => {
        if (this.stopCloudPreview) this.uncontinuous = off;
        else off();
      });
    }
    if (typeof source.continuousStatus === 'function') {
      void source.continuousStatus().then((status) => {
        if (this.stopCloudPreview) this.store.set({ continuous: status });
      }).catch(() => {});
    }
    void this.refreshAnalysisQueue();
  }

  /** Only the visible Tricky card needs historical replies. Explorer can also supply fresh results. */
  async loadTrickySamples(loaded?: { fen: string; data: ArchiveExplorer }): Promise<void> {
    const s = this.s;
    if (s.screen !== 'review' || !s.settings.risky_layer || !s.bundle ||
        s.explore || s.variation || s.retry || s.guess) return;
    const p = plyAnalysis(s);
    const tricky = p && trickyAt(s, p);
    if (!tricky) return;
    const fen = fenAtPly(s, s.ply);
    const key = `${fen}|${tricky.refutationUci}`;
    const gameId = s.bundle.game.id;
    const save = (data: ArchiveExplorer) => {
      const samples = replySamples(data, gameId, tricky.refutationUci);
      this.store.set({ trickySamples: { ...this.s.trickySamples, [key]: samples } });
    };
    if (loaded) {
      if (loaded.fen === fen) save(loaded.data);
      return;
    }
    if (!this.source.archiveOpeningExplorer || Object.hasOwn(s.trickySamples, key)) return;
    const token = this.loadToken;
    // Null reserves this lookup until a response arrives. A newer Explorer result takes priority.
    this.store.set({ trickySamples: { ...s.trickySamples, [key]: null } });
    try {
      const data = await this.source.archiveOpeningExplorer(fen);
      if (this.stopCloudPreview && token === this.loadToken && this.s.trickySamples[key] === null) save(data);
    } catch {
      // The engine explanation stands on its own if the archive is unavailable.
    }
  }

  private async previewCloudPosition(): Promise<void> {
    const { bundle, gameId, ply, settings, cloudPreview, screen, explore, variation, checkingCoverage } = this.s;
    if (!this.stopCloudPreview || this.cloudInFlight || !this.source.reviewCloudEval ||
        !settings.cloud_evals || !bundle || hasEngineAnalysis(bundle) || screen !== 'review' ||
        explore || variation || checkingCoverage || Object.hasOwn(cloudPreview, ply)) return;
    const request = this.readCloudPosition(gameId, ply, this.loadToken);
    this.cloudInFlight = request;
    await request;
    this.cloudInFlight = null;
    if (gameId !== this.s.gameId || ply !== this.s.ply) void this.previewCloudPosition();
  }

  /** One cloud request per position and opened game, however many callers want it at once. */
  private readCloudPosition(gameId: string, ply: number, token: number): Promise<void> {
    if (this.cloudReads.token !== token) this.cloudReads = { token, reads: new Map() };
    const reads = this.cloudReads.reads;
    const hit = reads.get(ply);
    if (hit) return hit;
    const read = this.fetchCloudPosition(gameId, ply, token).finally(() => reads.delete(ply));
    reads.set(ply, read);
    return read;
  }

  private async fetchCloudPosition(gameId: string, ply: number, token: number): Promise<void> {
    const lookup = this.source.reviewCloudEval;
    if (!lookup) return;
    let evaluation: PositionEvaluation | null = null;
    try {
      evaluation = await lookup.call(this.source, gameId, ply);
    } catch {
      // The placement of missing scores in the review never depends on a successful lookup.
    }
    if (this.stopCloudPreview && token === this.loadToken && this.s.settings.cloud_evals) {
      // The review seed may have filled this position, with its source, while the lookup ran.
      if (this.s.cloudPreview[ply]?.lines.length) return;
      const cloudPreviewSources = { ...(this.s.cloudPreviewSources ?? {}) };
      delete cloudPreviewSources[ply];
      this.store.set({ cloudPreview: { ...this.s.cloudPreview, [ply]: evaluation }, cloudPreviewSources });
    }
  }

  async firstUncoveredPosition(): Promise<void> {
    const { bundle, gameId, checkingCoverage, settings } = this.s;
    if (!bundle || hasEngineAnalysis(bundle) || checkingCoverage || !settings.cloud_evals ||
        !this.source.reviewCloudEval) return;
    const token = this.loadToken;
    const run = ++this.coverageRun;
    const isCurrent = () => this.stopCloudPreview && run === this.coverageRun && token === this.loadToken &&
      this.s.settings.cloud_evals && this.s.bundle && !hasEngineAnalysis(this.s.bundle) &&
      this.s.screen === 'review';
    this.stopAutoplay();
    this.store.set({ checkingCoverage: true });
    try {
      await this.cloudInFlight;
      for (let ply = 0; ply <= totalPlies(this.s) && isCurrent(); ply++) {
        if (this.s.positionPreviews[ply]?.lines.length) continue;
        if (!Object.hasOwn(this.s.cloudPreview, ply)) await this.readCloudPosition(gameId, ply, token);
        if (!isCurrent()) return;
        if (!previewAt(this.s, ply)?.evaluation.lines.length) {
          this.goto(ply);
          return;
        }
      }
      if (isCurrent()) this.toast(tr('reviewAction.everyPositionEvaluated'));
    } finally {
      if (run === this.coverageRun) this.store.set({ checkingCoverage: false });
    }
  }

  showPreviewLine(): void {
    const preview = visiblePreview(this.s);
    const pv = preview?.evaluation.lines[0]?.pv;
    if (!preview || !pv?.length) return;
    this.stopAutoplay();
    const variation = this.buildVariation('preview', preview.evaluation.fen, pv, preview.label, [], []);
    if (variation) this.setVariation(variation, false);
    else this.toast(tr('reviewAction.continuationUnavailable'));
  }

  stepPreviewLine(delta: number): void {
    const variation = this.s.variation;
    if (variation?.kind !== 'preview') return;
    const idx = clampPly(variation.idx + delta, variation.ucis.length);
    this.store.set({ variation: { ...variation, idx } });
  }

  closePreviewLine(): void {
    if (this.s.variation?.kind === 'preview') this.setVariation(null);
  }

  startGuess(): void {
    const bundle = this.s.bundle;
    if (!bundle || hasEngineAnalysis(bundle) || !new Chess(fenAtPly(this.s, this.s.ply)).moves().length) return;
    this.stopAll();
    this.store.set({ ...this.clearTransient(), guess: { uci: null, after: null } });
  }

  guessMove(uci: string): void {
    if (!this.s.guess || this.s.guess.uci || !playUci(fenAtPly(this.s, this.s.ply), uci)) return;
    this.store.set({ guess: { uci, after: null }, promotion: null });
  }

  endGuess(): void {
    this.store.set({ guess: null, promotion: null });
  }

  async analyseReviewPosition(afterGuess = false): Promise<void> {
    const analyse = this.source.analysePosition;
    const { bundle, ply, guess, searchingPosition } = this.s;
    if (!bundle || searchingPosition || !analyse) return;
    const root = fenAtPly(this.s, ply);
    const move = afterGuess && guess?.uci ? playUci(root, guess.uci) : null;
    if (afterGuess && !move) return;
    const token = this.loadToken;
    this.store.set({ searchingPosition: true });
    try {
      const evaluation = await analyse.call(this.source, move?.chess.fen() ?? root, BRANCH_DEPTH);
      if (token !== this.loadToken || !this.stopCloudPreview) return;
      if (!afterGuess) {
        this.store.set({ positionPreviews: { ...this.s.positionPreviews, [ply]: evaluation } });
      } else if (guess && guess === this.s.guess) {
        this.store.set({ guess: { ...guess, after: evaluation } });
      }
    } catch (e) {
      if (this.stopCloudPreview && token === this.loadToken && this.s.ply === ply) this.toast(tr('reviewAction.couldNotAnalysePosition', { error: errorText(e) }));
    } finally {
      if (this.stopCloudPreview && token === this.loadToken) this.store.set({ searchingPosition: false });
    }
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
    this.uncontinuous?.();
    this.uncontinuous = null;
    this.reviewActive = false;
    this.syncReviewGame();
    this.clearFocusTimer();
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
    this.pendingSeed = null;
    this.seedQueued = null;
    this.lastFocusSent = null;
    this.clearFocusTimer();
    this.clearPositionPoll();
    this.positionLookupToken++;
    this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    const token = ++this.loadToken;
    this.coachChatToken++;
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
      // Closed by the reader stays closed in the next game.
      gradeExplainOpen: this.s.gradeExplainOpen === false ? false : null,
      gradeChanges: {},
      pinnedBoard: null,
      exportOpen: false,
      sessionOwnerOverride: null,
      savingRepertoireReply: false,
      decisionJournal: null,
      reviewProgress: null,
    });
    this.syncReviewGame();
    this.requestReviewSeed(id, token);
    try {
      const [bundle, storedProgress] = await Promise.all([
        this.source.getBundle(id),
        this.source.getReviewProgress
          ? this.source.getReviewProgress(id).catch(() => readReviewProgress(id))
          : Promise.resolve(readReviewProgress(id)),
      ]);
      if (token !== this.loadToken) return;
      this.showBundle(id, bundle, storedProgress ?? readReviewProgress(id));
      this.syncReviewGame();
      if (needsContinuing(bundle.analysis, this.chosenDepth(), this.s.settings, this.s.settings.analysis_depth)) await this.ensureRefining(id, token);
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
    this.pendingSeed = null;
    this.seedQueued = null;
    this.lastFocusSent = null;
    this.clearFocusTimer();
    this.clearPositionPoll();
    this.positionLookupToken++;
    this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    this.openPly = null;
    this.coachChatToken++;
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
    this.syncReviewGame();
  }

  /** A replay opened before its game was read takes the owner's side once that is known. */
  private replayFor(game: ReviewBundle['game']): AppState['spoilerFree'] {
    const sf = this.s.spoilerFree;
    return sf && { ...sf, side: game.user_color ?? 'both' };
  }

  private showBundle(id: string, bundle: ReviewBundle, progress: ReviewProgress | null = null): void {
    this.pendingSeed = null;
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
    this.syncReviewGame();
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
    this.syncReviewGame();
    if (this.pendingSeed && this.pendingSeed.token === this.loadToken && this.pendingSeed.gameId === id) {
      const pending = this.pendingSeed;
      this.pendingSeed = null;
      this.applyReviewSeed(id, this.loadToken, pending.seed);
    }
    this.requestReviewSeed(id, this.loadToken);
    if (!this.isPlySeeded(ply)) this.scheduleFocusPrioritise(ply);
  }

  private requestReviewSeed(id: string, token: number): void {
    const getSeed = this.source.getReviewSeed;
    if (typeof getSeed !== 'function' || !this.stopCloudPreview || !id) return;
    if (token !== this.loadToken || this.s.gameId !== id) return;
    if (this.s.bundle && hasEngineAnalysis(this.s.bundle)) return;

    if (this.seedInFlight && this.seedInFlight.gameId === id && this.seedInFlight.token === token) {
      this.seedQueued = { gameId: id, token };
      return;
    }

    const override = this.s.sessionOwnerOverride;
    const req = { gameId: id, token };
    this.seedInFlight = req;
    void (async () => {
      try {
        const seed = await getSeed.call(this.source, id, override ? { ownerOverride: override } : undefined);
        this.applyReviewSeed(id, token, seed);
      } catch {
        // Seed hydration is opportunistic; Pass 0 completion loads the authoritative bundle.
      } finally {
        if (this.seedInFlight === req) this.seedInFlight = null;
        const queued = this.seedQueued;
        if (queued && queued.gameId === id && queued.token === token) {
          this.seedQueued = null;
          this.requestReviewSeed(id, token);
        }
      }
    })();
  }

  private applyReviewSeed(id: string, token: number, seed: ReviewSeed): void {
    if (!this.stopCloudPreview || token !== this.loadToken || this.s.gameId !== id) return;
    const bundle = this.s.bundle;
    if (!bundle) {
      this.pendingSeed = { token, gameId: id, seed };
      return;
    }
    if (hasEngineAnalysis(bundle)) return;

    const hidden = (src?: EvaluationSource | null) => isHiddenCloud(this.s, src);

    const nextCloudPreview: AppState['cloudPreview'] = { ...this.s.cloudPreview };
    const nextCloudPreviewSources: Record<number, EvaluationSource> = { ...(this.s.cloudPreviewSources ?? {}) };
    for (const [key, ev] of Object.entries(seed.positions)) {
      const idx = Number(key);
      if (!Number.isInteger(idx) || idx < 0) continue;
      const existing = nextCloudPreview[idx];
      const existingHidden = hidden(nextCloudPreviewSources[idx]);
      const incomingHidden = hidden(seed.sources?.[idx]);
      if (existing?.lines.length && !existingHidden && incomingHidden) continue;
      const forceVisibleReplace = !!existing?.lines.length && existingHidden && !!ev?.lines.length && !incomingHidden;
      if (!forceVisibleReplace && existing?.lines.length && (!ev?.lines.length || ev.depth < existing.depth)) continue;
      if (ev) {
        nextCloudPreview[idx] = ev;
        const src = seed.sources?.[idx];
        if (src != null) nextCloudPreviewSources[idx] = src;
        else delete nextCloudPreviewSources[idx];
      }
    }

    const nextCloudGrades: AppState['cloudGrades'] = { ...this.s.cloudGrades };
    const addressing = this.s.settings.coach_addressing ?? 'you';
    const startFen = bundle.game.initial_fen || START_FEN;
    for (const [key, rawGrade] of Object.entries(seed.grades)) {
      const ply = Number(key);
      if (!Number.isInteger(ply) || ply < 1 || !rawGrade?.analysis) continue;
      const move = bundle.game.moves[ply - 1];
      const fenBefore = bundle.positions[ply - 1]?.fen_before
        ?? (ply === 1 ? startFen : bundle.game.moves[ply - 2]?.fen_after);
      const before = nextCloudPreview[ply - 1] ?? null;
      const after = nextCloudPreview[ply] ?? (move ? { fen: move.fen_after, depth: 0, lines: [] } : null);
      const enriched = fenBefore && after
        ? enrichBranchGrade(
            rawGrade,
            {
              game: bundle.game,
              ply,
              uci: rawGrade.analysis.uci,
              san: rawGrade.analysis.san,
              fenBefore,
              before,
              after,
            },
            addressing,
          )
        : rawGrade;

      const existing = nextCloudGrades[ply];
      const prevDepth = this.s.cloudPreview[ply - 1]?.depth ?? 0;
      const incomingDepth = seed.positions[ply - 1]?.depth ?? nextCloudPreview[ply - 1]?.depth ?? 0;
      const srcBefore = seed.sources?.[ply - 1] ?? nextCloudPreviewSources[ply - 1];
      const srcAfter = seed.sources?.[ply] ?? nextCloudPreviewSources[ply];
      const source = isCloudOnlySource(srcBefore)
        ? srcBefore
        : isCloudOnlySource(srcAfter)
          ? srcAfter
          : srcBefore ?? srcAfter ?? existing?.source;
      if (existing && !hidden(existing.source) && hidden(source)) continue;
      const forceVisibleGradeReplace = !!existing?.confirmed && hidden(existing.source) && !hidden(source);
      if (existing?.confirmed && !forceVisibleGradeReplace) {
        if (incomingDepth < prevDepth) continue;
        if (existing.note && !enriched.note && incomingDepth <= prevDepth) continue;
      }
      nextCloudGrades[ply] = {
        analysis: enriched.analysis,
        note: enriched.note ?? (forceVisibleGradeReplace ? null : existing?.note ?? null),
        confirmed: true,
        ...(source != null ? { source } : {}),
      };
    }

    const openingsChanged = !bundle.openings
      || bundle.openings.length !== seed.openings.length
      || seed.openings.some((op, idx) => {
        const cur = bundle.openings?.[idx] ?? null;
        return cur?.eco !== op?.eco || cur?.name !== op?.name || cur?.book_plies !== op?.book_plies;
      });

    this.store.set({
      ...(openingsChanged ? { bundle: { ...bundle, openings: seed.openings } } : {}),
      cloudPreview: nextCloudPreview,
      cloudPreviewSources: nextCloudPreviewSources,
      cloudGrades: nextCloudGrades,
    });
  }

  onAnalysisPartial(ev: AnalysisPartialEvent): void {
    if (ev.game_id !== this.s.gameId) return;
    if (this.s.bundle && hasEngineAnalysis(this.s.bundle)) return;
    this.requestReviewSeed(ev.game_id, this.loadToken);
  }

  private isPass0Active(id: string): boolean {
    if (!id) return false;
    if (this.s.bundle && hasEngineAnalysis(this.s.bundle)) return false;
    const p = this.s.pending;
    if (p?.id === id && (p.phase === 'requesting' || p.phase === 'queued' || p.phase === 'running')) return true;
    if (p?.id === id && (p.phase === 'noengine' || p.phase === 'failed' || p.phase === 'cancelled')) return false;
    const a = this.s.analysis;
    if (a && (a.status === 'queued' || a.status === 'running') && a.pass === 0) return true;
    const q = this.s.analysisQueue;
    if (q && (q.active?.id === id || q.activeGames?.some((g) => g.id === id) || q.queued.some((entry) => entry.id === id))) {
      return true;
    }
    return false;
  }

  private isDesktopPass0Active(id: string): boolean {
    return this.source.kind === 'tauri' && this.isPass0Active(id);
  }

  private isPlySeeded(ply: number): boolean {
    if (ply <= 0) return !!previewAt(this.s, 0);
    return !!cloudGradeAt(this.s, ply);
  }

  private clearFocusTimer(): void {
    if (this.focusTimer != null) globalThis.clearTimeout(this.focusTimer);
    this.focusTimer = null;
  }

  private scheduleFocusPrioritise(ply: number): void {
    if (typeof this.source.prioritiseAnalysis !== 'function') return;
    const gameId = this.s.gameId;
    if (!gameId || !this.isPass0Active(gameId)) return;
    const token = this.loadToken;
    if (this.lastFocusSent?.token === token && this.lastFocusSent.gameId === gameId && this.lastFocusSent.ply === ply) {
      return;
    }
    this.clearFocusTimer();
    this.focusTimer = globalThis.setTimeout(() => {
      this.focusTimer = null;
      if (!this.stopCloudPreview || token !== this.loadToken || this.s.gameId !== gameId) return;
      if (!this.isPass0Active(gameId)) return;
      this.lastFocusSent = { token, gameId, ply };
      void this.source.prioritiseAnalysis?.(gameId, false, ply).catch(() => undefined);
    }, FOCUS_DEBOUNCE_MS);
  }

  /**
   * Grade the opening moves the Lichess cloud covers while the local engine is still busy: walk
   * the mainline from the start, read the cloud evaluation of each position, and grade every move
   * whose positions on both sides have one. The walk stops at the first position the cloud does
   * not know (its coverage is the popular opening tree), or when the first local pass lands.
   */
  /** Start the cloud walk once per opened game, including when cloud evaluations are turned on later. */
  private maybeGradeCloudOpening(): void {
    const { bundle, gameId, settings } = this.s;
    if (this.cloudSweep === this.loadToken || !settings.cloud_evals || !bundle || hasEngineAnalysis(bundle)) return;
    if (this.isDesktopPass0Active(gameId)) return;
    void this.gradeCloudOpening(gameId, this.loadToken);
  }

  async gradeCloudOpening(id: string, token: number): Promise<void> {
    const isCurrent = () =>
      !!this.stopCloudPreview && token === this.loadToken && this.s.gameId === id &&
      !!this.s.settings.cloud_evals && !!this.s.bundle && !hasEngineAnalysis(this.s.bundle);
    if (!this.source.reviewCloudEval || !isCurrent() || this.cloudSweep === token) return;
    this.cloudSweep = token;
    try {
      await this.walkCloudOpening(id, token, isCurrent);
    } finally {
      // Turning cloud evaluations off (or yielding to desktop Pass 0) allows a fresh walk later.
      if ((!this.s.settings.cloud_evals || this.isDesktopPass0Active(id)) && this.cloudSweep === token) {
        this.cloudSweep = -1;
      }
    }
  }

  private async walkCloudOpening(id: string, token: number, isCurrent: () => boolean): Promise<void> {
    const bundle = this.s.bundle!;
    const game = bundle.game;
    const last = Math.min(game.moves.length, CLOUD_OPENING_PLIES);
    for (let ply = 1; ply <= last; ply++) {
      if (this.isDesktopPass0Active(id)) return;
      if (this.s.cloudGrades[ply]) continue;
      if (!Object.hasOwn(this.s.cloudPreview, ply - 1)) await this.readCloudPosition(id, ply - 1, token);
      if (!isCurrent() || this.isDesktopPass0Active(id)) return;
      const before = this.s.cloudPreview[ply - 1] ?? null;
      if (!before?.lines.length) return;
      if (!Object.hasOwn(this.s.cloudPreview, ply)) await this.readCloudPosition(id, ply, token);
      if (!isCurrent() || this.isDesktopPass0Active(id)) return;
      const after = this.s.cloudPreview[ply];
      if (!after?.lines.length) return;
      // The review seed may have graded this move while the lookups ran.
      if (this.s.cloudGrades[ply]) continue;
      const move = game.moves[ply - 1];
      const position = bundle.positions[ply - 1];
      if (!move || !position) return;
      const input = { game, ply, uci: move.uci, san: move.san, fenBefore: position.fen_before, before, after };
      const think = move.think_ms ?? null;
      const grade = this.source.gradeBranchMove;
      if (!grade) {
        const local = makeBranchFeedback(input);
        if (!local.analysis) continue;
        this.store.set({
          cloudGrades: { ...this.s.cloudGrades, [ply]: { analysis: { ...local.analysis, think_ms: think }, note: local.note, confirmed: false } },
        });
        continue;
      }
      try {
        const result = await grade.call(this.source, input);
        if (!isCurrent()) return;
        if (this.s.cloudGrades[ply]?.confirmed) continue;
        const analysis = { ...result.analysis, ply, color: turnOf(position.fen_before), san: move.san, uci: move.uci, think_ms: result.analysis.think_ms ?? think };
        this.store.set({ cloudGrades: { ...this.s.cloudGrades, [ply]: { analysis, note: result.note, confirmed: true } } });
      } catch {
        // No grade rather than a guess; the first local pass brings one.
      }
    }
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
      if (token === this.loadToken && !this.isPlySeeded(this.s.ply)) {
        this.scheduleFocusPrioritise(this.s.ply);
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

  /** The Deepen button: take the open game's analysis to the chosen rung. */
  async deepen(target: AnalysisDepth): Promise<void> {
    const id = this.s.gameId;
    if (!id) return;
    try {
      const outcome = await this.source.requestAnalysis(id, target);
      const queuedMsg = isTimeMode(this.s.settings)
        ? tr('timedAnalysis.deepeningToTime', { time: formatSeconds(targetTimeMs(target, this.s.settings.engine_time_limits)) })
        : tr('reviewAction.deepeningToDepth', { depth: targetDepth(target, this.s.settings.engine_depths) });
      this.toast(outcome === 'queued' ? queuedMsg : tr('reviewAction.alreadyInQueue'));
    } catch (e) {
      this.toast(tr('reviewAction.couldNotDeepen', { error: errorText(e) }));
    }
  }

  /** Toggle continuous open-game deepening silently (no toast or modal). */
  toggleContinuousReview(): void {
    void this.updateSettings({ infinite_review: !this.s.settings.infinite_review });
  }

  /** Tell the backend whether Review is currently active on screen. */
  setReviewActive(active: boolean): void {
    this.reviewActive = active;
    this.syncReviewGame();
  }

  private syncReviewGame(): void {
    if (typeof this.source.setReviewGame !== 'function') return;
    const bundle = this.s.bundle;
    const id =
      this.reviewActive && this.s.gameId && bundle && hasEngineAnalysis(bundle) && !isReplayHidden(this.s)
        ? this.s.gameId
        : null;
    if (id === this.lastReviewGameSent) return;
    this.lastReviewGameSent = id;
    void this.source.setReviewGame(id).catch(() => {});
  }

  private onContinuous(status: ContinuousStatus): void {
    this.store.set({ continuous: status });
    if (status.passCompleted && status.gameId && status.gameId === this.s.gameId && this.s.bundle) {
      void this.refresh();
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
    const live = {
      status: p.status,
      pass: p.pass,
      index: p.index ?? null,
      total: p.total,
      depth: p.depth,
      searchMs: p.searchMs ?? null,
      target: p.target,
    };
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
          this.syncReviewGame();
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
        this.syncReviewGame();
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
    this.cancelBranchAnalysis();
    this.clearVariationTimer();
    this.threatToken++;
    this.whyNotToken++;
    this.playoutToken++;
    this.playoutSession = null;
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
      this.requestReviewSeed(this.s.gameId, this.loadToken);
      if (!this.isPlySeeded(target)) this.scheduleFocusPrioritise(target);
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
      if (!this.isPlySeeded(target)) this.scheduleFocusPrioritise(target);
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
    if (this.stepExplore(1)) return;
    if (this.s.variation?.kind === 'preview') this.stepPreviewLine(1);
    else this.goto(this.navigationPly() + 1);
  }
  prev(): void {
    if (this.stepExplore(-1)) return;
    if (this.s.variation?.kind === 'preview') this.stepPreviewLine(-1);
    else this.goto(this.navigationPly() - 1);
  }
  first(): void {
    if (this.stepExplore(-Infinity)) return;
    this.goto(0);
  }
  last(): void {
    if (this.stepExplore(Infinity)) return;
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

  private clearVariationTimer(): void {
    if (this.variationTimer != null) window.clearInterval(this.variationTimer);
    this.variationTimer = null;
  }

  stopAll(): void {
    this.coverageRun++;
    if (this.s.checkingCoverage) this.store.set({ checkingCoverage: false });
    this.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.stopAutoplay();
    this.clearVariationTimer();
  }

  /* ---------------------------------------------------------- coach variations */

  private setVariation(v: Variation | null, animate = true): void {
    this.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.clearVariationTimer();
    this.store.set({ variation: v, retry: null, explore: null, promotion: null, guess: null });
    if (v && animate && v.ucis.length > 0) {
      this.variationTimer = window.setInterval(() => {
        const cur = this.s.variation;
        if (!cur || cur.idx >= cur.ucis.length) {
          this.clearVariationTimer();
          return;
        }
        this.store.set({ variation: { ...cur, idx: cur.idx + 1 } });
      }, VARIATION_MS);
    }
  }

  private buildVariation(
    kind: Variation['kind'],
    startFen: string,
    ucis: string[],
    label: string,
    note: Span[],
    arrows: Arrow[],
  ): Variation | null {
    const fens = [startFen];
    const played: string[] = [];
    const sans: string[] = [];
    let chess = new Chess(startFen);
    for (const u of ucis) {
      const r = playUci(chess.fen(), u);
      if (!r) break;
      chess = r.chess;
      fens.push(chess.fen());
      played.push(u);
      sans.push(r.move.san);
    }
    if (fens.length === 1 && ucis.length > 0) return null;
    return { kind, fens, ucis: played, sans, idx: 0, label, note, arrows };
  }

  /** Space: play / hide the continuation after the move on the board. */
  toggleShow(): void {
    if (this.s.variation) {
      this.setVariation(null);
      return;
    }
    this.show();
  }

  show(): void {
    const pos = effectivePlyPosition(this.s);
    const next = effectivePlyPosition(this.s, this.s.ply + 1);
    const line = next?.lines[0];
    if (!pos || !next || !line) {
      this.toast(tr('reviewAction.noContinuation'));
      return;
    }
    const ucis = line.pv.slice(0, 6);
    const note: Span[] = [t(tr('reviewAction.likelyContinuation'))];
    line.pv_san.slice(0, 6).forEach((san, i) => {
      note.push({ kind: 'move', san, uci: line.pv[i] ?? '' }, t(' '));
    });
    const v = this.buildVariation('show', pos.fen_after, ucis, tr('reviewAction.continuation'), note, []);
    this.setVariation(v);
    if (v) this.noteExaminedVariation(this.s.ply, 'show');
  }

  best(): void {
    const p = effectivePlyAnalysis(this.s);
    const pos = effectivePlyPosition(this.s);
    if (!p || !pos || !p.best_uci) return;
    if (p.best_uci === p.uci) {
      this.toast(tr('reviewAction.playedBestMove'));
      return;
    }
    const line = pos.lines[0];
    const ucis = (line?.pv ?? (p.best_pv?.length ? p.best_pv : [p.best_uci])).slice(0, 3);
    const sans = (line?.pv_san ?? []).slice(0, 3);
    const white = line ? toWhitePov(line.score, p.color) : null;
    const note: Span[] = [
      t(tr('reviewAction.bestNote')),
      { kind: 'move', san: sans[0] ?? p.best_uci, uci: p.best_uci },
      ...(white ? [t(tr('reviewAction.bestScoreWouldBe')), { kind: 'eval' as const, text: formatScore(white) }, t('.')] : [t('.')]),
    ];
    const v = this.buildVariation('best', pos.fen_before, ucis, tr('reviewAction.bestMove'), note, [
      { from: p.best_uci.slice(0, 2), to: p.best_uci.slice(2, 4), color: 'green' },
    ]);
    this.setVariation(v);
    if (v) this.noteExaminedVariation(this.s.ply, 'best');
  }

  visual(button: VisualButton): void {
    const pos = effectivePlyPosition(this.s);
    if (!pos) return;
    if (this.s.variation?.label === button.label) {
      this.setVariation(null);
      return;
    }
    const start = button.from_before ? pos.fen_before : pos.fen_after;
    const v = this.buildVariation('visual', start, button.line, button.label, [t(`${button.label}.`)], button.arrows);
    this.setVariation(v);
    if (v) this.noteExaminedVariation(this.s.ply, `visual:${button.label}`);
  }

  /* -------------------------------------------------------------------- retry */

  /** Enter a summary drill without briefly rendering or speaking the solution. */
  practiceMove(ply: number): void {
    const target = { ...this.s, ply };
    if (!canRetry(target) || !effectivePlyPosition(target)) return;
    this.stopAutoplay();
    this.cancelPendingNavigation();
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      filter: null,
      ply,
      coachCollapsed: false,
      deeperOpen: this.s.deeperPinned,
      retry: this.newRetry(ply),
    });
  }

  private newRetry(ply: number) {
    return { ply, status: 'try' as const, attempts: 0, hintShown: false, lastWrong: null, solvedWith: null };
  }

  startRetry(): void {
    if (!canRetry(this.s)) {
      this.toast(tr('reviewAction.retryEligibleOnly'));
      return;
    }
    this.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.clearVariationTimer();
    this.store.set({
      variation: null,
      explore: null,
      promotion: null,
      retry: this.newRetry(this.s.ply),
    });
  }

  /** The user played `uci` (full UCI incl. promotion piece) in the retry drill. */
  retryMove(uci: string): void {
    const r = this.s.retry;
    const p = r ? effectivePlyAnalysis(this.s, r.ply) : null;
    const pos = r ? effectivePlyPosition(this.s, r.ply) : null;
    if (!r || !p || !pos) return;
    const verdict = evaluateRetry(uci, p.best_uci, pos.lines);
    if (verdict === 'wrong') {
      this.store.set({
        promotion: null,
        retry: { ...r, status: 'wrong', attempts: r.attempts + 1, lastWrong: uci },
      });
      return;
    }
    this.store.set({
      promotion: null,
      retry: { ...r, status: 'solved', solvedWith: uci },
      retried: this.s.retried.includes(r.ply) ? this.s.retried : [...this.s.retried, r.ply],
    });
  }

  retryHint(): void {
    const r = this.s.retry;
    if (r) this.store.set({ retry: { ...r, hintShown: true } });
  }

  retryReveal(): void {
    const r = this.s.retry;
    if (r) this.store.set({ retry: { ...r, status: 'revealed', hintShown: true } });
  }

  endRetry(): void {
    this.store.set({ retry: null, promotion: null });
  }

  /* ------------------------------------------------------------------ explore */

  startExplore(): void {
    const shown = this.s.variation;
    const at = effectivePlyPosition(this.s);
    if (shown && shown.idx > 0 && at && (shown.fens[0] === at.fen_before || shown.fens[0] === at.fen_after)) {
      // Go on from the line on the board, with its moves, instead of dropping it.
      const from = shown.fens[0] === at.fen_after ? this.s.ply : this.s.ply - 1;
      this.stopAll();
      this.store.set({ variation: null, retry: null, promotion: null });
      this.replayUcisInExplore(from, shown.fens[0]!, shown.ucis.slice(0, shown.idx));
      this.noteExaminedVariation(this.s.ply, 'explore');
      return;
    }
    this.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.clearVariationTimer();
    this.stopAutoplay();
    const fen = this.s.retry && this.s.retry.status !== 'solved'
      ? (effectivePlyPosition(this.s, this.s.retry.ply)?.fen_before ?? fenAtPly(this.s, this.s.ply))
      : fenAtPly(this.s, this.s.ply);
    const p = effectivePlyAnalysis(this.s);
    const last: [string, string] | null = p ? [p.uci.slice(0, 2), p.uci.slice(2, 4)] : null;
    const evaluation = this.s.bundle ? positionEvaluationAt(this.s.bundle, fen) : null;
    this.store.set({
      variation: null,
      retry: null,
      promotion: null,
      explore: {
        fen,
        lastMove: last,
        history: [{ fen, lastMove: last, evaluation, feedback: null }],
        from: this.s.ply,
        evaluation,
        feedback: null,
      },
    });
    this.noteExaminedVariation(this.s.ply, 'explore');
  }

  private mainlineBranch(ex: ExploreState, uci: string): { feedback: BranchFeedback; evaluation: PositionEvaluation } | null {
    const bundle = this.s.bundle;
    if (!bundle || ex.history.length !== 1 || ex.from !== this.s.ply) return null;
    const p = bundle.analysis.plies[ex.from];
    const pos = bundle.positions[ex.from];
    const note = bundle.coach[ex.from];
    if (!p || !pos || !note || p.uci !== uci || pos.fen_before !== ex.fen) return null;
    const line = ex.evaluation?.lines.find((candidate) => candidate.uci === uci);
    const evaluation = positionEvaluationAt(bundle, pos.fen_after)
      ?? (line && ex.evaluation ? positionEvaluationAfterLine(pos.fen_after, line, ex.evaluation.depth) : null);
    if (!evaluation) return null;
    return {
      evaluation,
      feedback: {
        uci,
        san: p.san,
        fenBefore: pos.fen_before,
        status: 'ready',
        analysis: { ...p, think_ms: null, pressure: null },
        note: { ...note, time: [] },
        message: null,
        graded: true,
      },
    };
  }

  exploreMove(uci: string): void {
    this.cancelPendingNavigation();
    if (!this.s.explore) this.startExplore();
    const ex = this.s.explore;
    if (!ex) return;
    const r = playUci(ex.fen, uci);
    if (!r) return;
    if (ex.future?.[0]?.feedback?.uci === uci) {
      this.exploreStep(ex.history.length);
      return;
    }
    this.cancelBranchAnalysis();
    const fenBefore = ex.fen;
    const lastMove: [string, string] = [uci.slice(0, 2), uci.slice(2, 4)];
    const fen = r.chess.fen();
    const beforeEval = ex.evaluation ?? this.cachedBranchEval(fenBefore);
    const mainline = this.mainlineBranch(ex, uci);
    const cachedLine = beforeEval?.lines.find((line) => line.uci.toLowerCase() === uci.toLowerCase());
    const evaluation = mainline?.evaluation
      ?? (cachedLine && beforeEval ? positionEvaluationAfterLine(fen, cachedLine, beforeEval.depth) : null)
      ?? this.cachedBranchEval(fen)
      ?? (terminalScore(fen) ? { fen, depth: 0, lines: [] } : null);
    const feedback: BranchFeedback = mainline?.feedback ?? (beforeEval && evaluation
      ? this.branchFeedback({
          game: this.s.bundle!.game,
          ply: ex.from + ex.history.length,
          uci,
          san: r.move.san,
          fenBefore,
          before: beforeEval,
          after: evaluation,
        })
      : {
          uci,
          san: r.move.san,
          fenBefore,
          status: 'analysing',
          analysis: null,
          note: null,
          message: tr('reviewAction.analysingBranch', { depth: BRANCH_DEPTH }),
        });
    const prevHistory = beforeEval && !ex.evaluation && ex.history.length > 0
      ? [...ex.history.slice(0, -1), { ...ex.history.at(-1)!, evaluation: beforeEval }]
      : ex.history;
    const history = [...prevHistory, { fen, lastMove, evaluation: evaluation ?? null, feedback }];
    this.store.set({
      promotion: null,
      explore: { ...ex, fen, lastMove, history, future: [], evaluation: evaluation ?? null, feedback },
    });
    if (evaluation) this.branchCache.set(fen, evaluation);
    const missing: string[] = [];
    if (!beforeEval) missing.push(fenBefore);
    if (!evaluation) missing.push(fen);
    if (missing.length) this.queueBranchAnalysis(...missing);
    // With both evaluations at hand the backend can grade the move at once, like a mainline move
    // (brilliants included).
    if (beforeEval && evaluation && !mainline) {
      void this.refineBranchFeedback(fen, uci, r.move.san, fenBefore, beforeEval, evaluation, ex.from + ex.history.length);
    }
  }

  /** Put the board on one position of the explored line; the moves after it stay. */
  exploreStep(index: number): void {
    const ex = this.s.explore;
    if (!ex) return;
    const next = exploreAt(ex, index);
    if (exploreIndex(next) === exploreIndex(ex)) return;
    this.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.store.set({ promotion: null, explore: next });
    this.finishExploredStep(next);
  }

  /** Arrow keys while a variation is on the board. False when they belong to the game. */
  private stepExplore(by: number): boolean {
    const ex = this.s.explore;
    if (!ex || !hasExploreLine(ex)) return false;
    if (isSpoilerHidden(this.s) && by > 0 && !ex.future?.length) {
      this.exitExplore();
      return true;
    }
    this.exploreStep(exploreIndex(ex) + by);
    return true;
  }

  /** A move left before its search or its grade was done gets them when the board is back on it. */
  private finishExploredStep(ex: ExploreState): void {
    const step = ex.history.at(-1);
    const feedback = step?.feedback;
    if (!step || !feedback || feedback.graded) return;
    const prev = ex.history.at(-2);
    const before = prev ? (prev.evaluation ?? this.cachedBranchEval(prev.fen)) : null;
    const after = step.evaluation ?? this.cachedBranchEval(step.fen)
      ?? (terminalScore(step.fen) ? { fen: step.fen, depth: 0, lines: [] } : null);
    let current = ex;
    if (prev && before && !prev.evaluation) {
      const history = [...ex.history.slice(0, -2), { ...prev, evaluation: before }, step];
      current = { ...ex, history };
      this.store.set({ explore: current });
    }
    const missing: string[] = [];
    if (prev && !before) missing.push(prev.fen);
    if (!after) missing.push(step.fen);
    if (missing.length) {
      if (feedback.status !== 'analysing') {
        const analysing: BranchFeedback = {
          ...feedback,
          status: 'analysing',
          analysis: null,
          note: null,
          message: tr('reviewAction.analysingBranch', { depth: BRANCH_DEPTH }),
        };
        const last = current.history.at(-1)!;
        this.store.set({
          explore: {
            ...current,
            feedback: analysing,
            history: [...current.history.slice(0, -1), { ...last, feedback: analysing }],
          },
        });
      }
      this.queueBranchAnalysis(...missing);
    } else if (after) {
      this.completeBranchAnalysis(step.fen, after);
    }
  }

  /** Play the moves of an engine line from the position on the board. */
  exploreLine(ucis: readonly string[]): void {
    for (const uci of ucis) this.exploreMove(uci);
  }

  toggleVariationLines(): void {
    const on = !this.s.variationLines.on;
    writeVariationLines(on);
    this.store.set({ variationLines: { on, evaluation: null } });
  }

  /** Search the explored position for its two best lines, one at a time and after the move's grade. */
  private async loadVariationLines(): Promise<void> {
    const ex = this.s.explore;
    if (!this.s.variationLines.on || !ex || this.linesInFlight || this.s.variationLines.evaluation?.fen === ex.fen) return;
    if (ex.feedback?.status === 'analysing') return;
    const fen = ex.fen;
    const known = ex.evaluation && ex.evaluation.depth >= VARIATION_LINES_DEPTH ? ex.evaluation : this.linesCache.get(fen);
    if (known) {
      this.store.set({ variationLines: { on: true, evaluation: known } });
      return;
    }
    const analyse = this.source.analysePosition;
    if (!analyse) return;
    this.linesInFlight = true;
    let evaluation: PositionEvaluation;
    try {
      evaluation = await analyse.call(this.source, fen, VARIATION_LINES_DEPTH);
    } catch {
      // The lines of the move's own search stay. Trying again needs another visit.
      evaluation = ex.evaluation ?? { fen, depth: 0, lines: [] };
    }
    this.linesInFlight = false;
    if (evaluation.depth > 0) this.linesCache.set(fen, evaluation);
    if (!this.s.variationLines.on || !this.s.explore) return;
    if (this.s.explore.fen === fen) this.store.set({ variationLines: { on: true, evaluation: { ...evaluation, fen } } });
    else void this.loadVariationLines();
  }

  exploreUndo(): void {
    const ex = this.s.explore;
    if (!ex || ex.history.length <= 1) return;
    this.exploreStep(exploreIndex(ex) - 1);
  }

  exitExplore(): void {
    this.cancelBranchAnalysis();
    this.store.set({ explore: null, promotion: null });
  }

  private cachedBranchEval(fen: string): PositionEvaluation | null {
    const lines = this.s.variationLines.evaluation;
    if (lines?.fen === fen && lines.depth > 0) return lines;
    return this.branchCache.get(fen)
      ?? this.linesCache.get(fen)
      ?? (this.s.bundle ? positionEvaluationAt(this.s.bundle, fen) : null);
  }

  private cancelBranchAnalysis(): void {
    this.branchGeneration++;
    this.branchQueue = [];
  }

  /** One request in flight; at most the parent and current FEN queued so fast play builds no backlog. */
  private queueBranchAnalysis(...fens: string[]): void {
    const generation = this.branchGeneration;
    const seen = new Set<string>();
    this.branchQueue = fens
      .filter((fen) => {
        if (!fen || seen.has(fen)) return false;
        seen.add(fen);
        return true;
      })
      .map((fen) => ({ fen, generation }));
    void this.pumpBranchAnalysis();
  }

  private async pumpBranchAnalysis(): Promise<void> {
    if (this.branchInFlight) return;
    const job = this.branchQueue.shift();
    if (!job) return;
    if (job.generation !== this.branchGeneration) {
      if (this.branchQueue.length) void this.pumpBranchAnalysis();
      return;
    }
    this.branchInFlight = true;
    try {
      let evaluation = this.branchCache.get(job.fen);
      if (!evaluation) {
        const analyse = this.source.analysePosition;
        if (!analyse) throw new Error(tr('reviewAction.noBackendPositionAnalysis'));
        evaluation = await analyse.call(this.source, job.fen, BRANCH_DEPTH);
        this.branchCache.set(job.fen, evaluation);
      }
      if (job.generation === this.branchGeneration) this.applyBranchEvaluation(job.fen, evaluation);
    } catch (e) {
      if (job.generation === this.branchGeneration) this.failBranchAnalysis(job.fen, errorText(e));
    } finally {
      this.branchInFlight = false;
      if (this.branchQueue.length) void this.pumpBranchAnalysis();
    }
  }

  private applyBranchEvaluation(fen: string, evaluation: PositionEvaluation): void {
    const ex = this.s.explore;
    const last = ex?.history.at(-1);
    const previous = ex?.history.at(-2);
    if (!ex || !last) return;
    if (ex.fen === fen && last.fen === fen) {
      this.completeBranchAnalysis(fen, evaluation);
      return;
    }
    if (previous && previous.fen === fen) {
      const history = [...ex.history.slice(0, -2), { ...previous, evaluation }, last];
      this.store.set({ explore: { ...ex, history } });
      const lastEval = last.evaluation ?? this.cachedBranchEval(last.fen);
      if (lastEval && last.feedback && !last.feedback.graded) {
        this.completeBranchAnalysis(last.fen, lastEval);
      }
    }
  }

  private completeBranchAnalysis(fen: string, evaluation: PositionEvaluation): void {
    const ex = this.s.explore;
    const last = ex?.history.at(-1);
    const previous = ex?.history.at(-2);
    if (!ex || !last || ex.fen !== fen || last.fen !== fen || !last.feedback || !this.s.bundle) return;
    const feedback = this.branchFeedback({
      game: this.s.bundle.game,
      ply: ex.from + ex.history.length - 1,
      uci: last.feedback.uci,
      san: last.feedback.san,
      fenBefore: last.feedback.fenBefore,
      before: previous?.evaluation ?? null,
      after: evaluation,
    });
    this.store.set({
      explore: {
        ...ex,
        evaluation,
        feedback,
        history: [...ex.history.slice(0, -1), { ...last, evaluation, feedback }],
      },
    });
    void this.refineBranchFeedback(
      fen,
      last.feedback.uci,
      last.feedback.san,
      last.feedback.fenBefore,
      previous?.evaluation ?? null,
      evaluation,
      ex.from + ex.history.length - 1,
    );
  }

  /** The backend grades branch moves, so its answer is waited for. Without one a local estimate stands. */
  private branchFeedback(input: BranchFeedbackInput): BranchFeedback {
    const local = makeBranchFeedback(input);
    if (!this.source.gradeBranchMove || !local.analysis) return local;
    return {
      ...local,
      status: 'analysing',
      analysis: null,
      note: null,
      message: tr('reviewAction.analysingBranch', { depth: BRANCH_DEPTH }),
    };
  }

  /** Give branch feedback the backend's mainline grade, if available. */
  private async refineBranchFeedback(
    fen: string,
    uci: string,
    san: string,
    fenBefore: string,
    before: PositionEvaluation | null,
    after: PositionEvaluation,
    ply: number,
  ): Promise<void> {
    const grade = this.source.gradeBranchMove;
    const game = this.s.bundle?.game;
    if (!grade || !game) return;
    const token = this.loadToken;
    try {
      const result = await grade.call(this.source, {
        game,
        ply,
        uci,
        san,
        fenBefore,
        before,
        after,
      });
      const ex = this.s.explore;
      const last = ex?.history.at(-1);
      // The same position can be on the board again in another game or after another move.
      if (token !== this.loadToken || !ex || ex.fen !== fen || !last?.feedback
        || last.feedback.uci !== uci || last.feedback.fenBefore !== fenBefore || ex.from + ex.history.length - 1 !== ply) return;
      // The note speaks to the game's owner, who can have changed meanwhile.
      if (this.s.bundle && this.s.bundle.game.user_color !== game.user_color) {
        return this.refineBranchFeedback(fen, uci, san, fenBefore, before, after, ply);
      }
      const feedback: BranchFeedback = {
        ...last.feedback,
        status: 'ready',
        analysis: result.analysis,
        note: result.note,
        message: null,
        graded: true,
      };
      this.store.set({
        explore: { ...ex, feedback, history: [...ex.history.slice(0, -1), { ...last, feedback }] },
      });
    } catch (e) {
      const last = this.s.explore?.history.at(-1);
      if (token === this.loadToken && last?.feedback?.status === 'analysing'
        && last.feedback.uci === uci && last.feedback.fenBefore === fenBefore) this.failBranchAnalysis(fen, errorText(e));
    }
  }

  private failBranchAnalysis(fen: string, message: string): void {
    const ex = this.s.explore;
    const last = ex?.history.at(-1);
    const previous = ex?.history.at(-2);
    if (!ex || !last?.feedback) return;
    if (previous?.fen === fen) {
      if (last.evaluation) {
        this.completeBranchAnalysis(last.fen, last.evaluation);
        return;
      }
      if (this.branchQueue.some((j) => j.fen === last.fen && j.generation === this.branchGeneration)) return;
    } else if (ex.fen !== fen || last.fen !== fen) {
      return;
    }
    const feedback: BranchFeedback = {
      ...last.feedback,
      status: 'unavailable',
      message: tr('reviewAction.branchUnavailable', { error: message }),
    };
    this.store.set({
      explore: { ...ex, feedback, history: [...ex.history.slice(0, -1), { ...last, feedback }] },
    });
  }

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

  /* -------------------------------------------------------- compare candidates */

  openCompare(): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.compare) {
      this.closeCompare();
      return;
    }
    this.stopAll();
    const targetPly = this.s.ply >= 1 ? Math.min(this.s.ply, bundle.positions.length) : 1;
    const effPos = effectivePlyPosition(this.s, targetPly);
    const effAn = effectivePlyAnalysis(this.s, targetPly);
    const preview = this.s.positionPreviews[this.s.ply] ?? this.s.cloudPreview[targetPly - 1] ?? this.s.cloudPreview[this.s.ply] ?? null;
    const compareBundle = hasEngineAnalysis(bundle) || (!effPos && !effAn)
      ? bundle
      : {
          ...bundle,
          analysis: effAn
            ? { ...bundle.analysis, plies: Object.assign([], bundle.analysis.plies, { [targetPly - 1]: effAn }) }
            : bundle.analysis,
          positions: effPos
            ? Object.assign([], bundle.positions, { [targetPly - 1]: effPos })
            : bundle.positions,
        };
    const compare = buildCompareState(compareBundle, this.s.ply, preview);
    if (!compare) {
      this.toast(tr('reviewAction.noCandidates'));
      return;
    }
    this.store.set({ ...this.clearTransient(), screen: 'review', compare });
    this.noteExaminedVariation(this.s.ply, 'compare');
  }

  closeCompare(): void {
    if (this.s.compare) this.store.set({ compare: null });
  }

  selectCompareCandidate(id: string): void {
    if (!this.s.compare) return;
    this.store.set({ compare: selectCandidate(this.s.compare, id) });
  }

  stepCompareCandidate(id: string, delta: number): void {
    if (!this.s.compare) return;
    this.store.set({ compare: stepCandidate(this.s.compare, id, delta) });
  }

  jumpCompareCandidate(id: string, idx: number): void {
    if (!this.s.compare) return;
    this.store.set({ compare: jumpCandidate(this.s.compare, id, idx) });
  }

  exploreFromCompare(id: string): void {
    const cmp = this.s.compare;
    const cand = cmp?.candidates.find((c) => c.id === id);
    if (!cmp || !cand) return;
    const steps = Math.min(cand.idx, cand.ucis.length);
    const rootFen = cand.fens[0]!;
    this.store.set({ ...this.clearTransient(), screen: 'review' });
    this.replayUcisInExplore(cmp.ply > 0 ? cmp.ply - 1 : 0, rootFen, cand.ucis.slice(0, steps));
  }

  /* ----------------------------------------------------------- opponent threat */

  async openThreat(): Promise<void> {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.threat) {
      this.closeThreat();
      return;
    }
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    const pos = effectivePlyPosition(this.s, targetPly);
    const an = effectivePlyAnalysis(this.s, targetPly);
    if (!pos) {
      this.toast(tr('reviewAction.noMoveForThreats'));
      return;
    }
    this.stopAll();
    this.noteExaminedVariation(targetPly, 'threat');
    const token = ++this.threatToken;
    const initial = {
      ply: targetPly,
      loading: true,
      error: null,
      report: null,
      tab: 'threat' as ThreatTab,
      idx: 0,
      fens: [pos.fen_after],
      ucis: [],
      sans: [],
      arrows: [],
    };
    this.store.set({ ...this.clearTransient(), screen: 'review', threat: initial });
    this.threatToken = token;

    try {
      const report = this.source.reviewThreat
        ? await this.source.reviewThreat({
            gameId: bundle.game.id,
            ply: targetPly,
            fenBefore: pos.fen_before,
            fenAfter: pos.fen_after,
            playedUci: an?.uci ?? null,
          })
        : fallbackThreatReport(bundle, targetPly);
      if (token !== this.threatToken || this.store.state.threat?.ply !== targetPly) return;
      if (!report) {
        this.store.set({ threat: { ...initial, loading: false, error: tr('reviewAction.threatUnavailable') } });
        return;
      }
      const tab = defaultThreatTab(report);
      this.store.set({ threat: applyThreatTab({ ...initial, loading: false, report }, tab) });
    } catch (e) {
      if (token !== this.threatToken || this.store.state.threat?.ply !== targetPly) return;
      const fallback = fallbackThreatReport(bundle, targetPly);
      if (fallback) {
        const tab = defaultThreatTab(fallback);
        this.store.set({ threat: applyThreatTab({ ...initial, loading: false, report: fallback }, tab) });
      } else {
        this.store.set({ threat: { ...initial, loading: false, error: errorText(e) } });
      }
    }
  }

  closeThreat(): void {
    this.threatToken++;
    if (this.s.threat) this.store.set({ threat: null });
  }

  selectThreatTab(tab: ThreatTab): void {
    if (!this.s.threat) return;
    this.store.set({ threat: applyThreatTab(this.s.threat, tab) });
  }

  stepThreat(delta: number): void {
    if (!this.s.threat) return;
    this.store.set({ threat: stepThreatState(this.s.threat, delta) });
  }

  jumpThreat(idx: number): void {
    if (!this.s.threat) return;
    this.store.set({ threat: jumpThreatState(this.s.threat, idx) });
  }

  /* ----------------------------------------------------------- "Ask why not…" */

  /** Open (or close) the "why not" picker for the current move. Never edits the game. */
  openWhyNot(): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.whyNot) {
      this.closeWhyNot();
      return;
    }
    const state = startWhyNot(bundle, this.s.ply);
    if (!state) {
      this.toast(tr('reviewAction.noMoveToAskAbout'));
      return;
    }
    this.stopAll();
    this.noteExaminedVariation(state.ply, 'whynot');
    this.store.set({ ...this.clearTransient(), screen: 'review', whyNot: state });
  }

  closeWhyNot(): void {
    this.whyNotToken++;
    if (this.s.whyNot) this.store.set({ whyNot: null, promotion: null });
  }

  /** A move played on the board while picking. */
  async whyNotMove(uci: string): Promise<void> {
    this.store.set({ promotion: null });
    await this.askWhyNot(uci);
  }

  /** Ask about a typed SAN or UCI move (or a board move). */
  async askWhyNot(input: string): Promise<void> {
    const current = this.s.whyNot;
    const bundle = this.s.bundle;
    if (!current || !bundle) return;
    const chosen = chooseCandidate(current, input);
    this.store.set({ whyNot: chosen });
    if (chosen.phase !== 'loading' || !chosen.candidateUci) return;
    const token = ++this.whyNotToken;
    const candidateUci = chosen.candidateUci;
    const stale = () => token !== this.whyNotToken || this.s.whyNot?.candidateUci !== candidateUci;
    try {
      const report = this.source.explainCandidateMove
        ? await this.source.explainCandidateMove({
            fen: chosen.fen,
            playedUci: chosen.playedUci,
            candidateUci,
            gameId: bundle.game.id,
            ply: chosen.ply,
          })
        : fallbackCandidateExplanation(bundle, chosen.ply, candidateUci);
      if (stale() || !this.s.whyNot) return;
      this.store.set({
        whyNot: report
          ? applyExplanation(this.s.whyNot, report)
          : failWhyNot(this.s.whyNot, tr('reviewAction.whyNotNoEngine')),
      });
    } catch (e) {
      if (stale() || !this.s.whyNot) return;
      const fallback = fallbackCandidateExplanation(bundle, chosen.ply, candidateUci);
      this.store.set({
        whyNot: fallback ? applyExplanation(this.s.whyNot, fallback) : failWhyNot(this.s.whyNot, errorText(e)),
      });
    }
  }

  /** Ask about another move in the same position. */
  whyNotAgain(): void {
    this.whyNotToken++;
    if (this.s.whyNot) this.store.set({ whyNot: resetWhyNot(this.s.whyNot) });
  }

  stepWhyNot(delta: number): void {
    if (this.s.whyNot) this.store.set({ whyNot: stepWhyNotState(this.s.whyNot, delta) });
  }

  jumpWhyNot(idx: number): void {
    if (this.s.whyNot) this.store.set({ whyNot: jumpWhyNotState(this.s.whyNot, idx) });
  }

  showWhyNotRefutation(): void {
    if (this.s.whyNot) this.store.set({ whyNot: showRefutation(this.s.whyNot) });
  }

  /* ----------------------------------------------------------- "Ask Coach" (opt-in) */

  toggleCoachChat(open?: boolean): void {
    const chat = this.s.coachChat;
    this.store.set({ coachChat: { ...chat, open: open ?? !chat.open } });
  }

  setCoachChatDraft(draft: string): void {
    this.store.set({ coachChat: { ...this.s.coachChat, draft } });
  }

  clearCoachChat(): void {
    this.coachChatToken++;
    this.store.set({ coachChat: resetCoachChatMessages(this.s.coachChat) });
  }

  /** Put an offered question and its stored answer into the conversation. Contacts nothing. */
  tellCoach(reply: BuiltInReply): void {
    const view = reviewCoachView(this.s, false);
    if (!view.about || !view.builtIn) return;
    const { cls } = view.builtIn;
    const best = view.about.ply ? effectivePlyAnalysis(this.s, view.about.ply)?.best_uci : undefined;
    this.store.set({ coachChat: tellBuiltIn(this.s.coachChat, reply, spansToPlain(reply.answer, cls, this.s.settings), cls, view.about, best) });
  }

  /**
   * Ask the configured model about the move or position on screen, or the whole game on its
   * summary. The question, the history and which game/ply/FEN it is about go to the desktop shell,
   * which gathers the verified facts itself.
   */
  async askCoach(question: string, model: string | null = null): Promise<void> {
    const text = question.trim();
    const chat = this.s.coachChat;
    if (!text || chat.busy) return;
    if (!this.source.coachChat || !coachAiConfigured(this.s.settings)) {
      this.store.set({ coachChat: { ...chat, error: tr('reviewAction.coachAiOff') } });
      return;
    }
    if (!coachMayAnswer(this.s)) return;
    const { request, about } = coachTarget(this.s);
    const history = chatHistory(currentTalk(this.s), about);
    const token = ++this.coachChatToken;
    this.store.set({ coachChat: pushUserTurn(chat, text, about) });
    try {
      const reply = await this.source.coachChat({ ...request, history, question: text, model }, (event) => {
        if (token === this.coachChatToken) this.store.set({ coachChat: applyCoachProgress(this.s.coachChat, event) });
      });
      if (token !== this.coachChatToken) return;
      this.store.set({ coachChat: pushAssistantTurn(this.s.coachChat, reply) });
    } catch (e) {
      if (token !== this.coachChatToken) return;
      this.store.set({ coachChat: failCoachTurn(this.s.coachChat, errorText(e)) });
    }
  }

  /** Go to what an answer was about: its move, or the game's summary. */
  goToCoachTopic(about: CoachAbout): void {
    if (about.key === 'game') this.backToSummary();
    else if (about.ply) this.goto(about.ply);
  }

  /** Play a verified chip's line on the board, from the position it was checked in. */
  playCoachLine(fen: string, ucis: string[], label: string): void {
    if (!this.s.bundle || ucis.length === 0) return;
    const fens = [fen];
    const sans: string[] = [];
    const played: string[] = [];
    let current = fen;
    for (const uci of ucis) {
      const r = playUci(current, uci);
      if (!r) break;
      current = r.chess.fen();
      fens.push(current);
      sans.push(r.move.san);
      played.push(uci);
    }
    if (played.length === 0) return;
    this.stopAll();
    // From the summary the board has no move yet: show the line where the game reached it.
    const ply = this.s.screen === 'summary' ? plyFrom(this.s, fen) ?? this.s.ply : this.s.ply;
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      ply,
      variation: {
        kind: 'preview',
        fens,
        ucis: played,
        sans,
        idx: 1,
        label,
        note: [{ kind: 'text', text: tr('coachChat.lineNote', { line: sans.join(' ') }) }],
        arrows: [],
      },
    });
  }

  /* ----------------------------------------------------------- playout vs SF */

  async startPlayout(opts: { rating?: number | null; userColor?: Color } = {}): Promise<void> {
    const bundle = this.s.bundle;
    if (!bundle) return;
    const fromPly = this.s.explore ? this.s.explore.from : this.s.ply;
    const startFen = activeFen(this.s);
    const chess = new Chess(startFen);
    if (chess.isGameOver()) {
      this.toast(tr('reviewAction.gameAlreadyOver'));
      return;
    }
    this.stopAll();
    const color = opts.userColor ?? (turnOf(startFen) === 'b' ? 'b' : 'w');
    const rating = opts.rating === undefined ? 1200 : opts.rating;
    const token = ++this.playoutToken;
    // Only claim an origin when the play-out really starts from the source game's position at
    // that ply; a branch or a compared candidate would otherwise link to the wrong move.
    const sourceFen =
      fromPly <= 0 ? bundle.game.initial_fen : bundle.game.moves[fromPly - 1]?.fen_after;
    const origin =
      sourceFen != null && positionKey(sourceFen) === positionKey(startFen)
        ? {
            game_id: bundle.game.id,
            ply: fromPly,
            label: `${bundle.game.white.name} vs ${bundle.game.black.name}`,
            short_label:
              bundle.game.user_color === 'w'
                ? bundle.game.black.name
                : bundle.game.user_color === 'b'
                  ? bundle.game.white.name
                  : null,
          }
        : null;
    const session = new PracticeSession(this.source, { fen: startFen, userColor: color, rating, origin });
    await session.start();
    if (token !== this.playoutToken) return;
    this.playoutSession = session;
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      playout: {
        fromPly,
        startFen,
        userColor: color,
        rating,
        fen: session.fen,
        moves: [],
        lastMove: null,
        hintArrow: null,
        busy: session.awaitingOpponent,
        finished: false,
        result: session.result,
        feedback: session.awaitingOpponent ? tr('reviewAction.waitingStockfish') : tr('reviewAction.playAgainstStockfish'),
        comparison: null,
        inspect: null,
      },
    });
    this.playoutToken = token;
    this.playoutSession = session;
    if (session.awaitingOpponent) await this.respondPlayout(token);
  }

  private async respondPlayout(token: number): Promise<void> {
    const session = this.playoutSession;
    const po = this.s.playout;
    if (!session || !po || token !== this.playoutToken) return;
    try {
      await session.respond();
      if (token !== this.playoutToken || !this.s.playout) return;
      const last = session.lastMove;
      this.store.set({
        playout: {
          ...this.s.playout,
          fen: session.fen,
          moves: [...session.moves],
          lastMove: last && last.length >= 4 ? [last.slice(0, 2), last.slice(2, 4)] : null,
          hintArrow: null,
          busy: false,
          result: session.result,
          feedback: session.feedback,
        },
      });
      if (session.isGameOver) await this.finishPlayout();
    } catch (e) {
      if (token !== this.playoutToken || !this.s.playout) return;
      this.store.set({
        playout: { ...this.s.playout, busy: false, feedback: tr('reviewAction.engineReplyUnavailable', { error: errorText(e) }) },
      });
    }
  }

  async playoutMove(uci: string): Promise<void> {
    const session = this.playoutSession;
    const po = this.s.playout;
    if (!session || !po || po.busy || po.finished) return;
    const token = this.playoutToken;
    this.store.set({ promotion: null, playout: { ...po, busy: true, hintArrow: null } });
    try {
      await session.play(uci);
      if (token !== this.playoutToken || !this.s.playout) return;
      const last = session.lastMove;
      this.store.set({
        playout: {
          ...this.s.playout,
          fen: session.fen,
          moves: [...session.moves],
          lastMove: last && last.length >= 4 ? [last.slice(0, 2), last.slice(2, 4)] : null,
          hintArrow: null,
          busy: session.awaitingOpponent,
          result: session.result,
          feedback: session.awaitingOpponent ? tr('reviewAction.stockfishThinking') : session.feedback,
        },
      });
      if (session.isGameOver) {
        await this.finishPlayout();
      } else if (session.awaitingOpponent) {
        await this.respondPlayout(token);
      }
    } catch (e) {
      if (token !== this.playoutToken || !this.s.playout) return;
      this.store.set({
        playout: { ...this.s.playout, busy: false, feedback: errorText(e) },
      });
    }
  }

  playoutTakeback(): void {
    const session = this.playoutSession;
    const po = this.s.playout;
    if (!session || !po || po.busy || session.moves.length === 0) return;
    session.takeback();
    const last = session.lastMove;
    this.store.set({
      playout: {
        ...po,
        fen: session.fen,
        moves: [...session.moves],
        lastMove: last && last.length >= 4 ? [last.slice(0, 2), last.slice(2, 4)] : null,
        hintArrow: null,
        finished: false,
        comparison: null,
        inspect: null,
        result: session.result,
        feedback: session.feedback,
      },
    });
  }

  async playoutHint(): Promise<void> {
    const session = this.playoutSession;
    const po = this.s.playout;
    if (!session || !po || po.busy || po.finished) return;
    const token = this.playoutToken;
    try {
      await session.hint();
      if (token !== this.playoutToken || !this.s.playout) return;
      this.store.set({
        playout: {
          ...this.s.playout,
          hintArrow: session.hintArrow ? { from: session.hintArrow.orig, to: session.hintArrow.dest, color: 'green' } : null,
          feedback: session.feedback,
        },
      });
    } catch (e) {
      this.toast(tr('reviewAction.hintUnavailable', { error: errorText(e) }));
    }
  }

  async finishPlayout(): Promise<void> {
    const session = this.playoutSession;
    const po = this.s.playout;
    const bundle = this.s.bundle;
    if (!session || !po || !bundle) return;
    if (session.moves.length === 0) {
      this.toast(tr('reviewAction.playAtLeastOneMove'));
      return;
    }
    const token = this.playoutToken;
    this.store.set({ playout: { ...po, busy: true, feedback: tr('reviewAction.comparingOriginal') } });
    let miniReview = null;
    try {
      miniReview = await session.finish();
    } catch {
      // Comparison still shows move-by-move divergence even when grading is offline.
    }
    if (token !== this.playoutToken || !this.s.playout) return;
    const comparison = buildPlayoutComparison(
      bundle,
      po.fromPly,
      po.startFen,
      po.userColor,
      session.moves,
      session.result,
      miniReview,
    );
    this.store.set({
      playout: {
        ...this.s.playout,
        busy: false,
        finished: true,
        comparison,
        inspect: comparison.rows.length > 0 ? { side: 'practice', offset: comparison.rows.length - 1 } : null,
        feedback: miniReview
          ? tr('reviewAction.playoutComplete')
          : tr('reviewAction.comparisonReady'),
      },
    });
  }

  inspectPlayout(side: 'original' | 'practice', offset: number): void {
    const po = this.s.playout;
    if (!po?.comparison) return;
    this.store.set({ playout: { ...po, inspect: { side, offset } } });
  }

  savePlayoutAsBranch(name: string): boolean {
    const po = this.s.playout;
    const bundle = this.s.bundle;
    if (!po || !bundle || po.moves.length === 0) return false;
    const branch = createBranchFromUcis(
      name.trim() || tr('reviewAction.playoutDefaultName', { ply: po.fromPly }),
      po.startFen,
      po.moves.map((m) => m.uci),
    );
    if (!branch) return false;
    this.attachBranchToBookmark(po.fromPly, branch);
    this.toast(tr('reviewAction.savedBranchToast', { name: branch.name }));
    return true;
  }

  closePlayout(): void {
    this.playoutToken++;
    this.playoutSession = null;
    if (this.s.playout) this.store.set({ playout: null, promotion: null });
  }

  /* ------------------------------------------------------- spoiler-free mode */

  startSpoilerFree(side?: Color | 'both'): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    this.cancelPendingNavigation();
    this.stopAll();
    const defaultSide = side ?? bundle.game.user_color ?? 'both';
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      ply: 0,
      filter: null,
      guide: null,
      deeperOpen: this.s.deeperPinned,
      spoilerFree: { side: defaultSide, revealed: false, choices: {} },
    });
    this.syncReviewGame();
  }

  spoilerMove(uci: string): void {
    const bundle = this.s.bundle;
    const sf = this.s.spoilerFree;
    if (!bundle || !sf || sf.revealed) return;
    const nextPly = this.s.ply + 1;
    const choice = recordSpoilerChoice(bundle, nextPly, uci);
    if (!choice) return;
    this.store.set({
      promotion: null,
      ply: nextPly,
      spoilerFree: {
        ...sf,
        choices: { ...sf.choices, [nextPly]: choice },
      },
    });
  }

  revealSpoilerFree(): void {
    const sf = this.s.spoilerFree;
    if (!sf) return;
    this.store.set({ spoilerFree: { ...sf, revealed: true } });
    this.syncReviewGame();
  }

  exitSpoilerFree(): void {
    if (this.s.spoilerFree) this.store.set({ spoilerFree: null, promotion: null });
    this.syncReviewGame();
  }

  /* --------------------------------------------------- saved variation trees */

  attachBranchToBookmark(ply: number, branch: NamedBranch): ReviewBookmark[] {
    const bundle = this.s.bundle;
    if (!bundle) return [];
    const items = readReviewBookmarks();
    const gameLabel = `${bundle.game.white.name} – ${bundle.game.black.name}`;
    const posLabel = ply === 0 ? tr('reviewAction.startPosition') : tr('reviewAction.plyLabel', { ply, san: bundle.game.moves[ply - 1]?.san ?? '' });
    const existing = items.find((item) => item.gameId === bundle.game.id && item.ply === ply);
    const nextItem: ReviewBookmark = existing
      ? { ...existing, branches: [...(existing.branches ?? []), branch] }
      : { gameId: bundle.game.id, ply, position: posLabel, game: gameLabel, note: '', branches: [branch] };
    const updated = [nextItem, ...items.filter((item) => item !== existing)];
    writeReviewBookmarks(updated);
    return updated;
  }

  loadSavedBranch(bookmark: ReviewBookmark, branch: NamedBranch, targetNodeId?: string): void {
    if (!this.s.bundle || this.s.bundle.game.id !== bookmark.gameId) return;
    const path = flattenBranchPath(branch, targetNodeId);
    this.cancelPendingNavigation();
    this.stopAll();
    this.store.set({ ...this.clearTransient(), screen: 'review', ply: clampPly(bookmark.ply, totalPlies(this.s)) });
    this.replayUcisInExplore(bookmark.ply, branch.rootFen, path.map((n) => n.uci));
  }

  private replayUcisInExplore(fromPly: number, rootFen: string, ucis: readonly string[]): void {
    const rootEval = this.branchCache.get(rootFen)
      ?? (this.s.bundle ? positionEvaluationAt(this.s.bundle, rootFen) : null);
    const p = effectivePlyAnalysis(this.s, fromPly);
    const rootLast: [string, string] | null = p ? [p.uci.slice(0, 2), p.uci.slice(2, 4)] : null;
    this.store.set({
      explore: {
        fen: rootFen,
        lastMove: rootLast,
        history: [{ fen: rootFen, lastMove: rootLast, evaluation: rootEval, feedback: null }],
        from: fromPly,
        evaluation: rootEval,
        feedback: null,
      },
    });
    for (const uci of ucis) {
      this.exploreMove(uci);
    }
  }

  /* --------------------------------------------------- tablebase & find games */

  private syncActivePanels(): void {
    if (!this.s.bundle || this.s.screen !== 'review') return;
    const fen = activeFen(this.s);
    if (this.s.tablebase.open && !this.s.tablebase.loading && this.s.tablebase.fen !== fen) {
      void this.loadTablebaseForActiveFen();
    }
    if (this.s.positionMatches.open && !this.s.positionMatches.loading && this.s.positionMatches.fen !== fen) {
      void this.loadPositionMatchesForActiveFen();
    }
    const j = this.s.decisionJournal;
    if (j?.open) {
      const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
      const currentPly = j.activeEntry?.ply ?? j.draft?.ply ?? null;
      if (currentPly !== targetPly) {
        const existing = j.entries.find((e) => e.gameId === this.s.gameId && e.ply === targetPly) ?? null;
        this.store.set({
          decisionJournal: {
            ...j,
            blind: existing ? false : true,
            activeEntry: existing,
            draft: existing ? null : createDraftForPly(this.s.bundle, targetPly),
            error: null,
          },
        });
      }
    }
  }

  /* ---------------------------------------------- decision journal & calibration */

  toggleDecisionJournal(tab?: 'entry' | 'calibration' | 'history'): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    const cur = this.s.decisionJournal;
    if (cur?.open && (!tab || cur.tab === tab)) {
      this.closeDecisionJournal();
      return;
    }
    this.stopAll();
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    const entries = readDecisionEntries();
    const existing = entries.find((e) => e.gameId === bundle.game.id && e.ply === targetPly) ?? null;
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      ply: targetPly,
      decisionJournal: {
        open: true,
        tab: tab ?? 'entry',
        blind: existing ? false : true,
        draft: existing ? null : createDraftForPly(bundle, targetPly),
        activeEntry: existing,
        entries,
        error: null,
      },
    });
  }

  closeDecisionJournal(): void {
    if (this.s.decisionJournal) this.store.set({ decisionJournal: null, promotion: null });
  }

  setDecisionJournalTab(tab: 'entry' | 'calibration' | 'history'): void {
    const j = this.s.decisionJournal;
    if (!j) return;
    this.store.set({
      decisionJournal: { ...j, tab, entries: readDecisionEntries(), error: null },
    });
  }

  startNewDecisionAssessment(): void {
    const bundle = this.s.bundle;
    const j = this.s.decisionJournal;
    if (!bundle || !j) return;
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    this.store.set({
      decisionJournal: {
        ...j,
        tab: 'entry',
        blind: true,
        activeEntry: null,
        draft: createDraftForPly(bundle, targetPly),
        error: null,
      },
    });
  }

  updateDecisionDraft(patch: Partial<Pick<DecisionDraft, 'userEval' | 'confidence' | 'reasoning' | 'tags'>>): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    this.store.set({
      decisionJournal: {
        ...j,
        draft: { ...j.draft, ...patch },
        error: null,
      },
    });
  }

  setDecisionEval(userEval: EvalAssessment): void {
    this.updateDecisionDraft({ userEval });
  }

  setDecisionConfidence(confidence: ConfidenceLevel): void {
    this.updateDecisionDraft({ confidence });
  }

  toggleDecisionTag(tag: string): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    const has = j.draft.tags.includes(tag);
    const tags = has ? j.draft.tags.filter((t) => t !== tag) : [...j.draft.tags, tag];
    this.updateDecisionDraft({ tags });
  }

  journalPickMove(uci: string): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    const parsed = parseCandidateMove(j.draft.fen, uci);
    if (!parsed) return;
    this.store.set({
      promotion: null,
      decisionJournal: {
        ...j,
        draft: { ...j.draft, candidateUci: parsed.uci, candidateSan: parsed.san },
        error: null,
      },
    });
  }

  journalPickMoveInput(input: string): boolean {
    const j = this.s.decisionJournal;
    if (!j?.draft) return false;
    const trimmed = input.trim();
    if (!trimmed) {
      this.store.set({
        decisionJournal: { ...j, draft: { ...j.draft, candidateUci: '', candidateSan: '' }, error: null },
      });
      return true;
    }
    const parsed = parseCandidateMove(j.draft.fen, trimmed);
    if (!parsed) {
      this.store.set({
        decisionJournal: { ...j, error: tr('reviewAction.illegalCandidateMove', { move: trimmed }) },
      });
      return false;
    }
    this.store.set({
      decisionJournal: {
        ...j,
        draft: { ...j.draft, candidateUci: parsed.uci, candidateSan: parsed.san },
        error: null,
      },
    });
    return true;
  }

  submitDecisionJournal(): void {
    const bundle = this.s.bundle;
    const j = this.s.decisionJournal;
    if (!bundle || !j?.draft) return;
    if (!j.draft.candidateUci) {
      this.store.set({
        decisionJournal: {
          ...j,
          error: tr('reviewAction.journalPickCandidate'),
        },
      });
      return;
    }
    const revealed = compareDecisionWithCoach(j.draft, bundle);
    const entries = writeDecisionEntry(revealed);
    this.store.set({
      decisionJournal: {
        ...j,
        tab: 'entry',
        blind: false,
        draft: null,
        activeEntry: revealed,
        entries,
        error: null,
      },
    });
    this.toast(
      revealed.matchedBest
        ? tr('reviewAction.journalMatchedBest', { san: revealed.candidateSan })
        : revealed.missedDefense
          ? tr('reviewAction.journalMissedDefense', { san: revealed.engineBestSan ?? tr('reviewAction.journalMissedDefenseFallback') })
          : tr('reviewAction.journalSaved'),
    );
  }

  deleteDecisionJournalEntry(id: string): void {
    const j = this.s.decisionJournal;
    const entries = removeDecisionEntry(id);
    if (!j) return;
    const clearedActive = j.activeEntry?.id === id;
    this.store.set({
      decisionJournal: {
        ...j,
        entries,
        activeEntry: clearedActive ? null : j.activeEntry,
        draft: clearedActive && this.s.bundle ? createDraftForPly(this.s.bundle, this.s.ply >= 1 ? this.s.ply : 1) : j.draft,
        blind: clearedActive ? true : j.blind,
      },
    });
  }

  toggleTablebase(): void {
    const open = !this.s.tablebase.open;
    this.store.set({ tablebase: { ...this.s.tablebase, open } });
    if (open) void this.loadTablebaseForActiveFen();
  }

  async loadTablebaseForActiveFen(): Promise<void> {
    if (!this.s.bundle) return;
    const fen = activeFen(this.s);
    const lookup = this.source.reviewTablebase;
    if (!lookup) {
      this.store.set({
        tablebase: { open: true, loading: false, fen, report: null, error: tr('reviewAction.tablebaseUnavailable') },
      });
      return;
    }
    const token = ++this.tablebaseToken;
    this.store.set({ tablebase: { ...this.s.tablebase, open: true, loading: true, fen, error: null } });
    try {
      const report = await lookup.call(this.source, fen, this.s.bundle.game.id);
      if (token !== this.tablebaseToken) return;
      this.store.set({ tablebase: { open: true, loading: false, fen, report, error: null } });
    } catch (e) {
      if (token !== this.tablebaseToken) return;
      this.store.set({ tablebase: { open: true, loading: false, fen, report: null, error: errorText(e) } });
    }
  }

  async setTablebaseNetwork(enabled: boolean): Promise<void> {
    try {
      await this.source.practiceSetTablebase(enabled);
      await this.loadTablebaseForActiveFen();
    } catch (e) {
      this.toast(tr('reviewAction.couldNotUpdateTablebase', { error: errorText(e) }));
    }
  }

  private clearPositionPoll(): void {
    if (this.positionPollTimer != null) {
      clearTimeout(this.positionPollTimer);
      this.positionPollTimer = null;
    }
  }

  toggleFindInGames(): void {
    const open = !this.s.positionMatches.open;
    this.clearPositionPoll();
    if (!open) {
      this.positionLookupToken++;
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    }
    this.store.set({ positionMatches: { ...this.s.positionMatches, open } });
    if (open) {
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
      void this.loadPositionMatchesForActiveFen(true);
    }
  }

  morePositionMatches(): void {
    if (!this.s.positionMatches.open) return;
    this.positionLookupLimit = nextPositionSearchLimit(this.positionLookupLimit);
    void this.loadPositionMatchesForActiveFen(false);
  }

  async loadPositionMatchesForActiveFen(resetLimit = true): Promise<void> {
    if (!this.s.bundle) return;
    this.clearPositionPoll();
    const fen = activeFen(this.s);
    if (resetLimit && fen !== this.s.positionMatches.fen) {
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    }
    const lookup = this.source.reviewFindPosition;
    if (!lookup) {
      this.store.set({
        positionMatches: { open: true, loading: false, fen, result: null, error: tr('reviewAction.positionLookupUnavailable') },
      });
      return;
    }
    const token = ++this.positionLookupToken;
    const prevResult = fen === this.s.positionMatches.fen ? this.s.positionMatches.result : null;
    this.store.set({
      positionMatches: { open: true, loading: true, fen, result: prevResult, error: null },
    });
    try {
      const result = await lookup.call(this.source, fen, this.s.gameId, this.positionLookupLimit);
      if (token !== this.positionLookupToken || !this.s.positionMatches.open) return;
      this.store.set({ positionMatches: { open: true, loading: false, fen, result, error: null } });
      if (result.index_complete === false && this.s.screen === 'review') {
        this.positionPollTimer = setTimeout(() => {
          if (this.s.positionMatches.open && this.s.screen === 'review' && token === this.positionLookupToken) {
            void this.loadPositionMatchesForActiveFen(false);
          }
        }, 1500);
      }
    } catch (e) {
      if (token !== this.positionLookupToken || !this.s.positionMatches.open) return;
      this.store.set({ positionMatches: { open: true, loading: false, fen, result: null, error: errorText(e) } });
    }
  }

  /* --------------------------------------------------- grade explain & pin/pgn */

  /** Open or close the coach's "More" section. Closing it also releases a pin. */
  toggleDeeper(): void {
    const open = !this.s.deeperOpen;
    if (!open && this.s.deeperPinned) writeDeeperPinned(false);
    this.store.set({ deeperOpen: open, deeperPinned: open && this.s.deeperPinned });
    if (open) this.noteExaminedExplanation();
  }

  /** Pin the "More" section open between moves (pinning opens it), or release the pin. */
  toggleDeeperPin(): void {
    const pinned = !this.s.deeperPinned;
    writeDeeperPinned(pinned);
    this.store.set({ deeperPinned: pinned, deeperOpen: pinned || this.s.deeperOpen });
    if (pinned) this.noteExaminedExplanation();
  }

  toggleGradeExplain(): void {
    const open = !gradeExplainShown(this.s);
    this.store.set({ gradeExplainOpen: open });
    if (open) this.noteExaminedExplanation();
  }

  pinCurrentBoard(): void {
    if (!this.s.bundle) return;
    const fen = activeFen(this.s);
    const isBranch = Boolean(this.s.explore || this.s.compare || this.s.threat || this.s.whyNot || this.s.playout || this.s.variation);
    let label = this.s.ply === 0 ? tr('reviewAction.startPosition') : tr('reviewAction.plyLabel', { ply: this.s.ply, san: this.s.bundle.game.moves[this.s.ply - 1]?.san ?? '' });
    let lastMove: [string, string] | null = null;
    if (this.s.explore) {
      label = tr('reviewAction.branchFromPly', { ply: this.s.explore.from });
      lastMove = this.s.explore.lastMove;
    } else if (this.s.compare) {
      const cand = this.s.compare.candidates.find((c) => c.id === this.s.compare?.activeId);
      label = cand ? tr('reviewAction.candidateLabelPly', { label: cand.label, ply: this.s.compare.ply }) : label;
      const uci = cand && cand.idx > 0 ? cand.ucis[cand.idx - 1] : undefined;
      lastMove = uci && uci.length >= 4 ? [uci.slice(0, 2), uci.slice(2, 4)] : null;
    } else {
      const p = effectivePlyAnalysis(this.s);
      lastMove = p?.uci && p.uci.length >= 4 ? [p.uci.slice(0, 2), p.uci.slice(2, 4)] : null;
    }
    this.store.set({
      pinnedBoard: {
        fen,
        ply: this.s.ply,
        label,
        lastMove,
        score: displayedScore(this.s),
        fromBranch: isBranch,
      },
    });
  }

  unpinBoard(): void {
    if (this.s.pinnedBoard) this.store.set({ pinnedBoard: null });
  }

  jumpToPinnedBoard(): void {
    const pinned = this.s.pinnedBoard;
    if (!pinned || !this.s.bundle) return;
    if (!pinned.fromBranch) {
      this.goto(pinned.ply);
      return;
    }
    this.stopAll();
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      ply: clampPly(pinned.ply, totalPlies(this.s)),
      explore: {
        fen: pinned.fen,
        lastMove: pinned.lastMove,
        history: [{ fen: pinned.fen, lastMove: pinned.lastMove, evaluation: this.branchCache.get(pinned.fen) ?? null, feedback: null }],
        from: pinned.ply,
        evaluation: this.branchCache.get(pinned.fen) ?? null,
        feedback: null,
      },
    });
  }

  openExportPgn(open: boolean): void {
    this.store.set({ exportOpen: open });
  }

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
    else await this.regradeCloudOpening(gameId);
    if (this.s.gameId !== gameId) return;
    this.store.set({ coachChat: retoldTalk(this.s) });
    await this.regradeExplored();
  }

  /** The notes on the opening the cloud covers, again, from the evaluations already here. */
  private async regradeCloudOpening(id: string): Promise<void> {
    const grade = this.source.gradeBranchMove?.bind(this.source);
    const bundle = this.s.bundle;
    if (!grade || !bundle) return;
    for (const key of Object.keys(this.s.cloudGrades)) {
      const ply = Number(key);
      const known = this.s.cloudGrades[ply];
      const move = bundle.game.moves[ply - 1];
      const fenBefore = bundle.positions[ply - 1]?.fen_before;
      const before = this.s.cloudPreview[ply - 1];
      const after = this.s.cloudPreview[ply];
      if (!known || !move || !fenBefore || !before || !after) continue;
      const wordless = known.note && { ...known.note, why: [], better: [], missed: [], time: [], aside: [], replies: [], deeper: [], buttons: [] };
      // One that is still being graded arrives in the new language by itself.
      const note = known.confirmed
        ? await grade({ game: bundle.game, ply, uci: move.uci, san: move.san, fenBefore, before, after }).then((result) => result.note, () => wordless)
        : wordless;
      if (this.s.gameId !== id || this.s.cloudGrades[ply] !== known) return;
      this.store.set({ cloudGrades: { ...this.s.cloudGrades, [ply]: { ...known, note } } });
    }
  }

  /** Read the notes on the explored moves again. Their positions have been searched already. */
  private async regradeExplored(): Promise<void> {
    const start = this.s.explore;
    const game = this.s.bundle?.game;
    const grade = this.source.gradeBranchMove?.bind(this.source);
    if (!start || !game || !grade) return;
    const steps = exploreSteps(start);
    for (const [i, step] of steps.entries()) {
      const { feedback, evaluation } = step;
      if (!i || !evaluation || feedback?.status !== 'ready') continue;
      const { uci, san, fenBefore } = feedback;
      const note = await grade({ game, ply: start.from + i, uci, san, fenBefore, before: steps[i - 1]!.evaluation, after: evaluation })
        .then((result) => result.note, () => feedback.note && { ...feedback.note, why: [], better: [] });
      const ex = this.s.explore;
      // The reader may have gone on or back in the meantime.
      if (!ex || exploreSteps(ex)[i] !== step) return;
      const told = { ...step, feedback: { ...feedback, note } };
      this.store.set({
        explore: { ...ex, ...(ex.feedback === feedback ? { feedback: told.feedback } : {}), history: ex.history.map((h) => (h === step ? told : h)), future: ex.future?.map((h) => (h === step ? told : h)) },
      });
    }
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
      else if (s.variation) this.setVariation(null);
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
