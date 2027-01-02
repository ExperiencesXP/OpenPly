import { Chess } from 'chess.js';
import type {
  Account,
  AccountGameCounts,
  AccountPlatform,
  AnalysisPartialEvent,
  AnalysisProgress,
  AppSource,
  RemoveGames,
  ArchiveBackupStatus,
  ArchiveCopyFailure,
  BackupInfo,
  BackupOptions,
  BackupSaved,
  BatchReport,
  BranchGrade,
  BranchGradeInput,
  ContinuousStatus,
  DeepLinkEvent,
  EditablePgn,
  EngineInstallProgress,
  EngineStatus,
  StartChoice,
  StockfishRelease,
  PgnEditOutcome,
  GameQuery,
  ImportOutcome,
  LibraryRow,
  LinkBrowserId,
  LinkCheckReport,
  LinkHostReport,
  Platform,
  QueueEntry,
  QueueSnapshot,
  RequestOutcome,
  ReviewSeed,
  OwnerSide,
  SealedLiveWarning,
  SyncOutcome,
  SyncProgress,
  Unsubscribe,
  ArchiveExplorer,
  ExplorerDatabase,
  RemoteExplorer,
  TablebaseResponse,
  PracticeGoal,
  PracticeGameInput,
  EngineOpponent,
  RepertoireReply,
  ThreatReport,
  CandidateExplanation,
  ExplainCandidateInput,
  ReviewTablebaseReport,
  PositionLookupResult,
  ExportPgnOptions,
  AnnotatedPgnExport,
  LibraryPgnExportRequest,
  LibraryPgnExportResult,
  UpdaterStatus,
  BranchPrerequisites,
  RemoteBranch,
  UpdateCheckResult,
} from './appTypes';
import { checkTablebaseEligibility, classifyTablebaseResponse } from '../logic/tablebase';
import { markPgnLocalOnly, pgnIsLocalOnly, renderAnnotatedPgn } from '../logic/pgnExport';
import { downloadPgnFile } from '../ui/pgnEditDialog';
import { fallbackThreatReport } from '../logic/threat';
import { fallbackCandidateExplanation } from '../logic/whyNot';
import { buildCoachNotes, buildSummaryLine } from './coachGen';
import { positionEvaluationAt } from '../logic/branch';
import { libraryTagKey, matchesOpening, type LibraryFilters } from '../logic/library';
import { isLinkBrowserId, validateChromiumExtensionId } from '../logic/linkBrowsers';
import { findRepertoireDeviation } from '../logic/practiceRepertoire';
import { PracticePreviewStore } from '../logic/practicePreview';
import { FixtureSource } from './fixtureSource';
import type { BrilliantMove, InsightsFilterWire, InsightsReport, MoveClassCounts, Outcome } from './insightsTypes';
import { buildPreviewInsights, type PreviewFact, type PreviewMode, type PreviewPositionSample } from './previewInsights';
import { DEFAULT_MISS_DELAY, readMissDelay } from '../logic/missDelay';
import { PreviewPuzzleStore, puzzleFromPly } from './previewPuzzles';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration, TrainingAdd,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate, CauseTraining,
  WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet,
} from './puzzleTypes';
import type { GradingStatus, RegradeReport } from './appTypes';
import type { GetBundleOptions, SetSettingsOptions } from './source';
import { rungOf } from '../logic/queue';
import { normaliseFen, pgnTags } from '../logic/analysisTree';
import { previewOpeningAt, previewOpeningHistory } from '../logic/opening';
import {
  type AnalysisDepth,
  type Color,
  type Game,
  type GameAnalysis,
  type BlunderCause,
  type PositionEvaluation,
  type PositionReply,
  type PrincipleResult,
  retryEligible,
  type ReviewBundle,
  type ReviewSettings,
  type Speed,
  type UpdateMode,
} from './types';
import {
  buildImportedGame,
  generatePgn,
  headerMap,
  importedPositions,
  num,
  parsePgnDate,
  pgnDateTag,
  platformFromHeaders,
  positionKey,
  previewPgnResult,
  splitPgn,
} from './previewPgn';
import {
  OPENINGS,
  OPPONENTS,
  PASS_DEPTHS,
  PREVIEW_CLOUD_PLIES,
  PREVIEW_MAX_THREADS,
  TEMPLATES,
  USER,
  hash,
  matchesOwnerResult,
  mulberry32,
  previewParam,
  readStorageJson,
  seedPreviewGames,
  shallower,
  writeStorageJson,
  type Level,
  type PreviewGame,
} from './previewArchive';
import {
  buildArchiveExplorer,
  buildPreviewReviewSeed,
  findPositionMatches,
  gradePreviewBranchMove,
  previewRemoteExplorer,
} from './previewReview';
import {
  effectiveTimeLimits,
  isTimeMode,
  ladderTimeMs,
  MAX_TIME_MS,
  storedSatisfiesTarget,
  targetTimeMs,
  TIMED_SUFFICIENT_DEPTH,
} from '../logic/timedAnalysis';
import {
  PREVIEW_BACKUP_KEY,
  PREVIEW_RESTORED_WEB_KEY,
  PREVIEW_RESTORE_KEY,
  PREVIEW_RESTORE_RESULT_KEY,
  PREVIEW_UPDATER_BRANCHES,
  buildPreviewLinkReport,
  createInitialUpdaterState,
  previewEngineStatus,
  previewGradingStatus,
  previewPortableSettings,
  previewStartStatus,
  previewStockfishReleases,
  previewUpdaterCheck,
  type PreviewBackup,
  type PreviewPendingRestore,
} from './previewShellFixtures';

/** OpenPly's own Chromium extension (`extension/manifest.json`). */
const PREVIEW_LINK_EXTENSION = 'bgoidknfdhghjoalddjpgemgnloibjde';

/**
 * The browser build's backend: the three real analysed fixtures plus a deterministic synthetic
 * archive, with an in-memory queue that replays the three analysis passes. It exists so the whole
 * app (library, import, accounts, settings, live refinement) can be designed and tested without
 * the desktop shell. Nothing here is product grading, and nothing in the Tauri build uses it.
 */

/** Verbatim copy of `SEALED_LIVE_WARNING` in apps/openply/src-tauri/src/sealed_live.rs. */
export const PREVIEW_SEALED_LIVE_WARNING = `Turning this on lets OpenPly analyse games while they are still being played. Nothing from a running game is ever shown: no evaluation, no best move, no arrow, no class, no sound, no figure that moves with the position. The review opens, already analysed, once the game has ended.

chess.com's Fair Play Policy says, verbatim:

"Do not use chess engines, software of any kind, bots, plugins, browser extensions, or any tools that analyze positions during play."

"Do not perform any automated analysis or "blunder checking" of your games in progress."

Games against chess.com's bots are explicitly exempt from that rule.

Enabling this is your own decision, not OpenPly's. You are responsible for how you use it, and a platform may close an account it finds breaking its own policy. OpenPly keeps the setting off until you confirm this warning.`;

const SETTINGS_KEY = 'openply.preview.settings.v2';
const ACCOUNTS_KEY = 'openply.preview.accounts.v1';
const FAVS_KEY = 'openply.preview.favourites.v1';
const LIBRARY_TAGS_KEY = 'openply.preview.library-tags.v1';
const LIBRARY_COLLECTIONS_KEY = 'openply.preview.library-collections.v1';

/** The game being analysed right now (the preview's single worker). */
interface RunningJob extends QueueEntry {
  cancelled: boolean;
}

export class PreviewSource extends FixtureSource implements AppSource {
  private libraryTags = new Map(Object.entries(readStorageJson<Record<string, string[]>>(LIBRARY_TAGS_KEY, {})));
  private libraryCollections = new Map(Object.entries(readStorageJson<Record<string, Partial<LibraryFilters>>>(LIBRARY_COLLECTIONS_KEY, {})));
  readonly kind = 'preview' as const;

  private games: PreviewGame[] = [];
  private bundles = new Map<string, ReviewBundle>();
  private decisionEntries = new Map<string, import('../logic/decisionJournal').DecisionEntry>();
  private reviewProgressMap = new Map<string, import('../logic/reviewProgress').ReviewProgress>();
  /** Analysis progress per game id: how many passes are stored (0..3). */
  private passesDone = new Map<string, number>();
  private waiting: QueueEntry[] = [];
  private running: RunningJob | null = null;
  /** A game the pause stopped halfway, while one prioritised meanwhile runs. */
  private parked: RunningJob | null = null;
  private letThrough = new Set<string>();
  private paused = false;
  private resumeWaiters: (() => void)[] = [];
  /** Milliseconds per position the replay used at each rung, like the shell's measured pace. */
  private rungMs: (number | null)[] = [null, null, null];
  private queueHandlers = new Set<(s: QueueSnapshot) => void>();
  private progressHandlers = new Set<(p: AnalysisProgress) => void>();
  private partialHandlers = new Set<(ev: AnalysisPartialEvent) => void>();
  private liveSeedPlies = new Map<string, Set<number>>();
  private syncHandlers = new Set<(p: SyncProgress) => void>();
  /** Explicit depth overrides (e.g. from continuous deepening past depth 24). */
  private depthOverrides = new Map<string, number>();
  /** Per-game guaranteed search time (ms) in Time mode. */
  private searchMsDone = new Map<string, number>();
  /** Monotonic revision stamp bumped when a continuous pass stores deeper evals. */
  private analysisRevision = new Map<string, number>();
  private continuousHandlers = new Set<(s: ContinuousStatus) => void>();
  private continuousOpenGameId: string | null = null;
  private continuousTimer: ReturnType<typeof globalThis.setTimeout> | null = null;
  private continuousState: ContinuousStatus = {
    phase: 'off',
    gameId: null,
    currentDepth: 0,
    targetDepth: null,
    targetMs: null,
    index: null,
    total: 0,
    passCompleted: false,
  };
  private deepHandlers = new Set<(l: DeepLinkEvent) => void>();
  private updaterHandlers = new Set<(s: UpdaterStatus) => void>();
  private updaterState: UpdaterStatus = createInitialUpdaterState();
  private puzzleBackend = new PreviewPuzzleStore();
  private settingsCache: ReviewSettings | null = null;
  /** Preview Ply Link registrations: browser → the Chromium id it allows (null for Firefox). */
  private linkInstalled = new Map<LinkBrowserId, string | null>();
  private ready: Promise<void>;
  private extraSeed = 1;
  private readonly practiceBackend: PracticePreviewStore;
  private explorerCache = new Map<string, RemoteExplorer>();
  private localOnlyFens = new Set<string>();

  constructor(
    total = 240,
    private readonly latencyMs = 60,
  ) {
    super();
    this.practiceBackend = new PracticePreviewStore(
      async () => {
        await this.ready;
        return Promise.all(this.games.map((game) => this.getGame(game.id)));
      },
      async () => {
        await this.ready;
        const rows = this.games.slice(0, 24);
        return Promise.all(
          rows.map(async (row) => {
            const bundle = await this.getBundle(row.id).catch(() => null);
            return { game: bundle?.game ?? (await this.getGame(row.id)), analysis: bundle?.analysis ?? null };
          }),
        );
      },
      async (game) => {
        await this.ready;
        if (this.games.some((existing) => existing.id === game.id)) return;
        this.games.unshift({
          id: game.id,
          template: null,
          platform: 'practice',
          white: game.white,
          black: game.black,
          result: game.result,
          startedAt: game.started_at ?? Date.now(),
          opening: null,
          analysed: false,
          favourite: false,
          imported: game,
        });
      },
    );
    this.ready = this.seed(total);
  }

  private async seed(total: number): Promise<void> {
    const templates = await Promise.all(TEMPLATES.map((id) => this.templateBundle(id)));
    const favs = new Set<string>(readStorageJson<string[]>(FAVS_KEY, []));
    const { games, passesDone } = seedPreviewGames(templates, total, favs, Date.now());
    this.games = games;
    for (const [id, count] of passesDone) this.passesDone.set(id, count);
  }

  /* ---------------------------------------------------------------------- reads */

  private rowOf(g: PreviewGame): LibraryRow {
    const tpl = g.imported ?? null;
    const bundle = g.template ? this.bundles.get(g.template) : undefined;
    const game = tpl ?? bundle?.game;
    const ownerSide = this.ownerSideOf(g);
    const accSide: Color = ownerSide === 'black' ? 'b' : 'w';
    const acc = g.analysed && bundle ? (accSide === 'w' ? bundle.analysis.accuracy.white.overall : bundle.analysis.accuracy.black.overall) : null;
    const opening = g.opening ?? game?.opening ?? null;
    const pass = this.passesDone.get(g.id) ?? 3;
    return {
      id: g.id,
      title: `${g.white.name} vs ${g.black.name}`,
      subtitle: `${opening?.name ?? 'Game'} · ${g.result}`,
      platform: g.platform,
      result: g.result,
      speed: game?.time_control.speed ?? null,
      started_at: g.startedAt,
      accuracy: acc,
      analysed: g.analysed,
      white: { ...g.white },
      black: { ...g.black },
      user_color: ownerSide === 'white' ? 'w' : ownerSide === 'black' ? 'b' : null,
      owner_side: ownerSide,
      time_control_raw: game?.time_control.raw ?? null,
      opening,
      favourite: g.favourite,
      analysis_depth: g.analysed ? this.depthOf(g.id, pass) : null,
      analysis_search_ms: g.analysed ? (this.searchMsDone.get(g.id) ?? null) : null,
      ply_count: game?.moves.length ?? 0,
      review_status: this.reviewProgressMap.get(g.id)?.status ?? 'unreviewed',
      review_examined_count: this.reviewProgressMap.get(g.id)?.examinedPlies.length ?? 0,
      review_total_count: this.reviewProgressMap.get(g.id)?.keyMomentsTotal ?? 0,
    };
  }

  override async listGames(): Promise<{ id: string; title: string; subtitle: string }[]> {
    await this.ready;
    await this.listAccounts();
    return this.games.slice(0, 50).map((g) => {
      const r = this.rowOf(g);
      return { id: r.id, title: r.title, subtitle: r.subtitle };
    });
  }

  private matchingGames(q: GameQuery): PreviewGame[] {
    const needle = q.player?.trim().toLowerCase();
    const tag = q.tag && libraryTagKey(q.tag);
    const requiredTags = q.required_tags?.filter(Boolean).map(libraryTagKey) ?? [];
    const excludeTag = q.exclude_tag && libraryTagKey(q.exclude_tag);
    return this.games
      .filter((g) => !q.platform || g.platform === q.platform)
      .filter((g) => !q.result || g.result === q.result)
      .filter((g) => !q.favourite_only || g.favourite)
      .filter((g) => !q.analysed_only || g.analysed)
      .filter((g) => !q.unanalysed_only || !g.analysed)
      .filter((g) => !tag || this.tagsFor(g).some((name) => libraryTagKey(name) === tag))
      .filter((g) => requiredTags.every((key) => this.tagsFor(g).some((name) => libraryTagKey(name) === key)))
      .filter((g) => !excludeTag || !this.tagsFor(g).some((name) => libraryTagKey(name) === excludeTag))
      .filter((g) => !q.review_status || (this.reviewProgressMap.get(g.id)?.status ?? 'unreviewed') === q.review_status)
      .filter((g) => q.started_after == null || g.startedAt >= (g.startedAt % 86_400_000 === 0 ? q.date_only_from ?? q.started_after : q.started_after))
      .filter((g) => q.started_before == null || g.startedAt <= (g.startedAt % 86_400_000 === 0 ? q.date_only_to ?? q.started_before : q.started_before))
      .filter((g) => !needle || g.white.name.toLowerCase().includes(needle) || g.black.name.toLowerCase().includes(needle))
      .filter((g) => !q.opening_eco || (this.openingOf(g)?.eco ?? '').toUpperCase() === q.opening_eco.toUpperCase())
      .filter((g) => !q.opening || matchesOpening(q.opening, this.openingOf(g)))
      .filter((g) => this.opponentRated(g, q.opponent_rating_min ?? null, q.opponent_rating_max ?? null))
      .filter((g) => !q.speed || this.speedOf(g) === q.speed)
      .filter((g) => !q.user_color || this.colourOf(g) === q.user_color)
      .filter((g) => !q.owner_result || matchesOwnerResult(this.rowOf(g), q.owner_result));
  }

  async countLibrary(query: GameQuery): Promise<number> {
    await this.ready;
    await this.listAccounts();
    return this.matchingGames(query).length;
  }

  async listLibrary(q: GameQuery): Promise<LibraryRow[]> {
    await this.ready;
    await this.listAccounts();
    const mode = previewParam('library');
    if (mode === 'slow') await new Promise((resolve) => setTimeout(resolve, 1800));
    else await this.latency();
    if (mode === 'error') throw new Error('The game library could not be read (preview error state).');
    const rows = this.matchingGames(q).map((g) => ({ row: this.rowOf(g) }));
    const dateDesc = (a: LibraryRow, b: LibraryRow): number =>
      (b.started_at ?? -1) - (a.started_at ?? -1) || a.id.localeCompare(b.id);
    const descending = (a: number | null, b: number | null, ar: LibraryRow, br: LibraryRow): number =>
      Number(a == null) - Number(b == null) || (b ?? 0) - (a ?? 0) || dateDesc(ar, br);
    rows.sort((a, b) => {
      if (q.sort === 'accuracy_first') return descending(a.row.accuracy, b.row.accuracy, a.row, b.row);
      if (q.sort === 'rating_first') {
        const ar = (a.row.user_color === 'b' ? a.row.black : a.row.white)?.rating ?? null;
        const br = (b.row.user_color === 'b' ? b.row.black : b.row.white)?.rating ?? null;
        return descending(ar, br, a.row, b.row);
      }
      return q.sort === 'oldest_first'
        ? (a.row.started_at ?? Number.MAX_SAFE_INTEGER) - (b.row.started_at ?? Number.MAX_SAFE_INTEGER) || a.row.id.localeCompare(b.row.id)
        : dateDesc(a.row, b.row);
    });
    const offset = q.offset ?? 0;
    const limit = q.limit ?? rows.length;
    return rows.slice(offset, offset + limit).map(({ row }) => row);
  }

  async listDecisionJournal(gameId?: string): Promise<import('../logic/decisionJournal').DecisionEntry[]> {
    await this.ready;
    const all = [...this.decisionEntries.values()].sort((a, b) => b.createdAt - a.createdAt || a.id.localeCompare(b.id));
    return gameId ? all.filter((e) => e.gameId === gameId) : all;
  }

  async saveDecisionEntry(entry: import('../logic/decisionJournal').DecisionEntry): Promise<void> {
    await this.ready;
    this.decisionEntries.set(entry.id, { ...entry, tags: entry.tags.slice() });
  }

  async deleteDecisionEntry(id: string): Promise<void> {
    await this.ready;
    this.decisionEntries.delete(id);
  }

  async getReviewProgress(gameId: string): Promise<import('../logic/reviewProgress').ReviewProgress | null> {
    await this.ready;
    return this.reviewProgressMap.get(gameId) ?? null;
  }

  async listReviewProgress(): Promise<import('../logic/reviewProgress').ReviewProgress[]> {
    await this.ready;
    return [...this.reviewProgressMap.values()].sort((a, b) => b.updatedAt - a.updatedAt);
  }

  async saveReviewProgress(progress: import('../logic/reviewProgress').ReviewProgress): Promise<void> {
    await this.ready;
    this.reviewProgressMap.set(progress.gameId, {
      ...progress,
      examinedPlies: progress.examinedPlies.slice(),
      examinedVariations: progress.examinedVariations.slice(),
      examinedExplanations: progress.examinedExplanations.slice(),
    });
  }

  async resetReviewProgress(gameId: string): Promise<void> {
    await this.ready;
    this.reviewProgressMap.delete(gameId);
  }

  /** Either player's rating may match when no single side is the owner's, as in the archive. */
  private opponentRated(g: PreviewGame, min: number | null, max: number | null): boolean {
    if (min == null && max == null) return true;
    const side = this.ownerSideOf(g);
    const opponents = side === 'white' ? [g.black] : side === 'black' ? [g.white] : [g.white, g.black];
    return opponents.some(({ rating }) => rating != null && rating >= (min ?? 0) && rating <= (max ?? Infinity));
  }

  private openingOf(g: PreviewGame): { eco: string | null; name: string } | null {
    if (g.opening) return g.opening;
    const o = g.imported?.opening ?? this.bundles.get(g.template ?? '')?.game.opening ?? null;
    return o ? { eco: o.eco, name: o.name } : null;
  }

  private speedOf(g: PreviewGame): Speed | null {
    return (g.imported?.time_control.speed ?? this.bundles.get(g.template ?? '')?.game.time_control.speed ?? null) as Speed | null;
  }

  private ownerSideOf(g: PreviewGame): OwnerSide {
    if (g.ownerOverride) return g.ownerOverride;
    if (g.platform === 'practice' && g.imported?.user_color) return g.imported.user_color === 'w' ? 'white' : 'black';
    if (g.platform !== 'chesscom' && g.platform !== 'lichess') return 'neither';
    const matches = (name: string) => (this.accounts ?? []).some((a) => a.is_owner && a.platform === g.platform && a.username.toLowerCase() === name.toLowerCase());
    const white = matches(g.white.name);
    const black = matches(g.black.name);
    if (white && black) return 'both';
    if (white) return 'white';
    if (black) return 'black';
    return 'neither';
  }

  private colourOf(g: PreviewGame, override?: OwnerSide | null): Color | null {
    const side = override ?? this.ownerSideOf(g);
    return side === 'white' ? 'w' : side === 'black' ? 'b' : null;
  }

  async setGameOwnerOverride(id: string, side: OwnerSide | null): Promise<OwnerSide> {
    await this.ready;
    await this.listAccounts();
    const g = this.find(id);
    g.ownerOverride = side;
    return this.ownerSideOf(g);
  }

  private isLocalOnlyGame(g: PreviewGame): boolean {
    return g.localOnly === true || pgnIsLocalOnly(g.pgn ?? '');
  }

  async markLocalOnlyPositions(fens: string[]): Promise<void> {
    await this.ready;
    for (const fen of fens) this.localOnlyFens.add(positionKey(fen));
  }

  async gameIsLocalOnly(id: string): Promise<boolean> {
    await this.ready;
    const g = this.games.find((x) => x.id === id);
    return g ? this.isLocalOnlyGame(g) : false;
  }

  async positionIsLocalOnly(fen: string, gameId?: string | null): Promise<boolean> {
    await this.ready;
    const key = positionKey(fen);
    if (gameId) {
      const g = this.games.find((x) => x.id === gameId);
      if (g) {
        if (this.isLocalOnlyGame(g)) return true;
        if (g.imported && importedPositions(g.imported).some((known) => positionKey(known) === key)) return false;
      }
    }
    if (this.localOnlyFens.has(key)) return true;
    return this.games.some((g) =>
      this.isLocalOnlyGame(g) && !!g.imported && importedPositions(g.imported).some((known) => positionKey(known) === key),
    );
  }

  private latency(): Promise<void> {
    return this.latencyMs <= 0 ? Promise.resolve() : new Promise((resolve) => setTimeout(resolve, this.latencyMs));
  }

  private async templateBundle(id: string): Promise<ReviewBundle> {
    const hit = this.bundles.get(id);
    if (hit) return hit;
    const b = await FixtureSource.prototype.getBundle.call(this, id);
    this.bundles.set(id, b);
    return b;
  }

  private find(id: string): PreviewGame {
    const g = this.games.find((x) => x.id === id);
    if (!g) throw new Error(`game not found: ${id}`);
    return g;
  }

  /** What `get_bundle` returns for the passes stored so far (or the not-analysed error). */
  override async getBundle(id: string, options?: GetBundleOptions): Promise<ReviewBundle> {
    await this.ready;
    await this.listAccounts();
    const g = this.find(id);
    if (!g.analysed) throw new Error(`game ${id} has not been analysed yet`);
    if (!g.template) throw new Error(`game ${id} has not been analysed yet`);
    const tpl = await this.templateBundle(g.template);
    const done = this.passesDone.get(id) ?? 3;
    const game = {
      ...this.gameFor(g, tpl),
      user_color: this.colourOf(g, options?.ownerOverride),
    };
    const addressing = (await this.getSettings()).coach_addressing ?? 'you';
    const storedDepth = this.depthOf(id, done);
    const rev = this.analysisRevision.get(id) ?? 0;
    const searchMs = this.searchMsDone.get(id) ?? null;
    const full: GameAnalysis = {
      ...tpl.analysis,
      game_id: id,
      depth: storedDepth,
      ...(searchMs != null ? { search_ms: searchMs } : {}),
      created_at: g.startedAt + rev,
    };
    const analysis = done >= 3 ? full : {
      ...shallower(full, (3 - done) as Level, g.startedAt % 997),
      depth: storedDepth,
      ...(searchMs != null ? { search_ms: searchMs } : {}),
      created_at: g.startedAt + rev,
    };
    const coach = buildCoachNotes(game, analysis, tpl.positions, addressing);
    return {
      game,
      analysis,
      positions: tpl.positions,
      coach,
      summaryLine: buildSummaryLine(game, analysis, addressing),
      principles: tpl.principles,
      openings: previewOpeningHistory(game),
      repertoire_deviation: findRepertoireDeviation(game, await this.practiceRepertoires()),
    };
  }

  async getReviewSeed(id: string, options?: GetBundleOptions): Promise<ReviewSeed> {
    await this.ready;
    await this.listAccounts();
    const g = this.find(id);
    const tpl = g.template ? await this.templateBundle(g.template) : null;
    const game: Game = g.imported
      ? { ...g.imported, favourite: g.favourite, user_color: this.colourOf(g, options?.ownerOverride), tags: [...this.tagsFor(g)] }
      : { ...this.gameFor(g, tpl!), user_color: this.colourOf(g, options?.ownerOverride) };
    const settings = await this.getSettings();
    const cloudBundles = settings.cloud_evals ? await Promise.all(TEMPLATES.map((t) => this.templateBundle(t))) : [];
    return buildPreviewReviewSeed(game, g, tpl, cloudBundles, this.liveSeedPlies.get(id), settings);
  }

  /**
   * Browser preview of the Lichess cloud: the fixtures' own evaluations, but only for opening
   * positions (the cloud's real coverage thins out after the first moves). Never invents a score.
   */
  async cloudEvalFen(fen: string): Promise<PositionEvaluation | null> {
    await this.ready;
    if (!(await this.getSettings()).cloud_evals) return null;
    const key = fen.split(' ').slice(0, 4).join(' ');
    for (const template of TEMPLATES) {
      const bundle = await this.templateBundle(template);
      const index = bundle.positions.findIndex((p) => p.fen_before.split(' ').slice(0, 4).join(' ') === key);
      if (index < 0 || index >= PREVIEW_CLOUD_PLIES) continue;
      const hit = positionEvaluationAt(bundle, bundle.positions[index]!.fen_before);
      if (hit?.lines.length) return { ...hit, fen };
    }
    return null;
  }

  async reviewCloudEval(id: string, ply: number): Promise<PositionEvaluation | null> {
    const game = await this.getGame(id);
    let fen = game.initial_fen || 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
    if (ply > 0) fen = game.moves[ply - 1]?.fen_after ?? '';
    return fen ? this.cloudEvalFen(fen) : null;
  }

  async gradeBranchMove(input: BranchGradeInput): Promise<BranchGrade> {
    await this.ready;
    const addressing = (await this.getSettings()).coach_addressing ?? 'you';
    return gradePreviewBranchMove(input, null, addressing);
  }

  /** Browser preview: reuse real fixture evaluations only; never invent a score for a new FEN. */
  async analysePosition(fen: string, _depth: number): Promise<PositionEvaluation> {
    await this.ready;
    for (const template of TEMPLATES) {
      const hit = positionEvaluationAt(await this.templateBundle(template), fen);
      if (hit) return hit;
    }
    throw new Error('No cached engine analysis exists for this branch position in the browser preview.');
  }

  /** Browser preview: the desktop coach's own answers, recorded for the fixture games' positions. */
  async positionTalk(evaluation: PositionEvaluation, before: PositionEvaluation | null, uci: string | null): Promise<PositionReply[]> {
    const talks = (await import('../../fixtures/position-talk.json')).default as unknown as Record<string, PositionReply[]>;
    const key = `${evaluation.fen}|`;
    const known = before && uci ? talks[key + uci] : undefined;
    if (known) return known;
    const other = Object.keys(talks).find((k) => k.startsWith(key));
    return other ? talks[other]!.filter((r) => r.question !== 'tried') : [];
  }

  override async getGame(id: string): Promise<Game> {
    await this.ready;
    await this.listAccounts();
    const g = this.find(id);
    if (g.imported) return { ...g.imported, favourite: g.favourite, user_color: this.colourOf(g), tags: [...this.tagsFor(g)] };
    return this.gameFor(g, await this.templateBundle(g.template as string));
  }

  private gameFor(g: PreviewGame, tpl: ReviewBundle): Game {
    if (g.imported) return { ...g.imported, favourite: g.favourite, user_color: this.colourOf(g) };
    return {
      ...tpl.game,
      id: g.id,
      platform: g.platform,
      white: { ...g.white },
      black: { ...g.black },
      user_color: this.colourOf(g),
      started_at: g.startedAt,
      opening: g.opening ? { eco: g.opening.eco, name: g.opening.name, book_plies: tpl.game.opening?.book_plies ?? 6 } : tpl.game.opening,
      favourite: g.favourite,
      tags: [...this.tagsFor(g)],
    };
  }

  private shownPgn(row: PreviewGame, pgn: string): string {
    return this.isLocalOnlyGame(row) ? markPgnLocalOnly(pgn) : pgn;
  }

  async getEditablePgn(id: string): Promise<EditablePgn> {
    const game = await this.getGame(id);
    const row = this.find(id);
    const pgn = row.pgn ?? generatePgn(game);
    return {
      pgn: this.shownPgn(row, pgn),
      original_pgn: row.originalPgn ? this.shownPgn(row, row.originalPgn) : null,
    };
  }

  async saveGamePgn(id: string, expectedPgn: string, pgn: string): Promise<PgnEditOutcome> {
    const current = await this.getGame(id);
    const row = this.find(id);
    const previousRaw = row.pgn ?? generatePgn(current);
    const previous = this.shownPgn(row, previousRaw);
    if (previous !== expectedPgn) throw new Error('This game changed in the library. Reopen the PGN editor to load the latest version.');
    if (previous === pgn) {
      return { analysis_invalidated: false, original_pgn: row.originalPgn ? this.shownPgn(row, row.originalPgn) : null };
    }
    if (splitPgn(pgn).length !== 1) throw new Error('Enter PGN for exactly one game.');
    const { tags, rest } = pgnTags(pgn);
    const h = headerMap(tags);
    const setup = h['FEN'] ? normaliseFen(h['FEN']) : null;
    if (h['FEN'] && !setup) throw new Error('invalid FEN tag');
    const chess = new Chess();
    chess.loadPgn(setup ? `[SetUp "1"]\n[FEN "${setup}"]\n\n${rest}` : rest);
    const result = previewPgnResult(h['Result']);
    if (!chess.history().length && !h['Result']) throw new Error('Enter the movetext for exactly one game.');
    const rawDate = h['UTCDate'] && h['UTCDate'] !== '????.??.??' ? h['UTCDate'] : h['Date'];
    const when = parsePgnDate(rawDate, h['UTCTime'], row.startedAt);
    const updated = buildImportedGame(id, h, h['White'] ?? '?', h['Black'] ?? '?', result, when, chess, row.platform);
    const positionsChanged = current.initial_fen !== updated.initial_fen ||
      current.moves.length !== updated.moves.length ||
      current.moves.some((move, i) => move.uci !== updated.moves[i]?.uci);
    const invalidated = positionsChanged || current.white.rating !== updated.white.rating ||
      current.black.rating !== updated.black.rating || current.time_control.raw !== updated.time_control.raw;
    if (invalidated && (this.running?.id === id || this.parked?.id === id || this.waiting.some((job) => job.id === id))) {
      throw new Error("Wait for this game's analysis to finish or cancel it before saving these changes.");
    }
    const opening = positionsChanged
      ? previewOpeningHistory(updated).reverse().find((item) => item != null) ?? null
      : current.opening;
    row.originalPgn ??= previousRaw;
    row.pgn = this.shownPgn(row, pgn);
    row.imported = {
      ...updated,
      opening,
      moves: positionsChanged ? updated.moves : current.moves,
      time_control: current.time_control.raw === updated.time_control.raw ? current.time_control : updated.time_control,
      url: current.url,
      external_id: current.external_id,
      origin: current.origin,
    };
    row.white = updated.white;
    row.black = updated.black;
    row.result = updated.result;
    row.startedAt = when;
    row.dateTag = pgnDateTag(rawDate);
    row.opening = opening ? { eco: opening.eco ?? '', name: opening.name } : null;
    if (invalidated) {
      row.analysed = false;
      this.passesDone.delete(id);
    }
    if (positionsChanged) row.template = null;
    return { analysis_invalidated: invalidated, original_pgn: row.originalPgn ? this.shownPgn(row, row.originalPgn) : null };
  }

  override async getAnalysis(id: string): Promise<GameAnalysis> {
    return (await this.getBundle(id)).analysis;
  }

  async setFavourite(id: string, favourite: boolean): Promise<void> {
    await this.setLibraryFavourites([id], favourite);
  }

  async setLibraryFavourites(ids: readonly string[], favourite: boolean): Promise<void> {
    await this.ready;
    for (const game of ids.map((id) => this.find(id))) game.favourite = favourite;
    writeStorageJson(FAVS_KEY, this.games.filter((g) => g.favourite).map((g) => g.id));
  }

  async deleteLibraryGames(ids: readonly string[]): Promise<number> {
    await this.ready;
    const doomed = new Set(ids);
    const before = this.games.length;
    this.games = this.games.filter((g) => !doomed.has(g.id));
    for (const id of doomed) {
      this.libraryTags.delete(id);
      this.passesDone.delete(id);
    }
    writeStorageJson(FAVS_KEY, this.games.filter((g) => g.favourite).map((g) => g.id));
    writeStorageJson(LIBRARY_TAGS_KEY, Object.fromEntries(this.libraryTags));
    return before - this.games.length;
  }

  private tagsFor(game: PreviewGame): readonly string[] {
    return this.libraryTags.get(game.id) ?? game.imported?.tags ?? (game.platform === 'practice' ? ['practice'] : []);
  }

  async listLibraryTags(): Promise<string[]> {
    await this.ready;
    const names = new Map<string, string>();
    for (const game of this.games) {
      for (const name of this.tagsFor(game)) {
        const key = libraryTagKey(name);
        const existing = names.get(key);
        if (key !== 'practice' && name.trim() && (existing == null || name < existing)) names.set(key, name);
      }
    }
    return [...names.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([, name]) => name);
  }

  async editLibraryTag(ids: readonly string[], tag: string, add: boolean): Promise<void> {
    await this.ready;
    const name = add ? tag.trim() : tag;
    const key = libraryTagKey(name);
    if (!name.trim() || key === 'practice') throw new Error('Enter a non-reserved tag name.');
    if (add && ([...name].length > 80 || /\p{Cc}/u.test(name))) {
      throw new Error('A tag must have at most 80 characters and cannot contain control characters.');
    }
    for (const game of ids.map((id) => this.find(id))) {
      const tags = this.tagsFor(game);
      const exists = tags.some((existing) => libraryTagKey(existing) === key);
      if (exists !== add) this.libraryTags.set(game.id, add ? [...tags, name] : tags.filter((existing) => libraryTagKey(existing) !== key));
    }
    writeStorageJson(LIBRARY_TAGS_KEY, Object.fromEntries(this.libraryTags));
  }

  async listLibraryCollections(): Promise<Record<string, Partial<LibraryFilters>>> {
    return Object.fromEntries(this.libraryCollections);
  }

  async saveLibraryCollection(name: string, filters: LibraryFilters | null): Promise<void> {
    const key = name.trim();
    if (!key || [...key].length > 80 || /\p{Cc}/u.test(key)) throw new Error('Enter a collection name of 1–80 characters.');
    if (filters == null) this.libraryCollections.delete(key);
    else this.libraryCollections.set(key, { ...filters });
    writeStorageJson(LIBRARY_COLLECTIONS_KEY, Object.fromEntries(this.libraryCollections));
  }

  /* ------------------------------------------------------------------ settings */

  override async getSettings(): Promise<ReviewSettings> {
    if (!this.settingsCache) {
      const stored = readStorageJson<Partial<ReviewSettings>>(SETTINGS_KEY, {});
      const base = await super.getSettings();
      this.settingsCache = { ...base, sealed_live: false, engine_path: null, engine_depths: null, engine_threads: null, ...stored };
      this.settingsCache.missed_puzzle_delay = readMissDelay(stored.missed_puzzle_delay) ?? DEFAULT_MISS_DELAY;
    }
    return { ...this.settingsCache };
  }

  override async setSettings(settings: ReviewSettings, options: SetSettingsOptions = {}): Promise<ReviewSettings> {
    const current = await this.getSettings();
    const wantsLive = settings.sealed_live ?? current.sealed_live ?? false;
    if (wantsLive && !current.sealed_live && options.acknowledgedWarning !== true) {
      throw new Error('settings: sealed live analysis can only be enabled with acknowledged_warning: true');
    }
    const missDelay = settings.missed_puzzle_delay == null ? current.missed_puzzle_delay : readMissDelay(settings.missed_puzzle_delay);
    if (!missDelay) throw new Error('settings: missed puzzles come back after 1 to 365 days');
    const threads = settings.engine_threads;
    this.settingsCache = {
      ...settings,
      missed_puzzle_delay: missDelay,
      sealed_live: wantsLive,
      engine_threads: threads == null ? null : Math.max(1, Math.min(PREVIEW_MAX_THREADS, Math.round(threads))),
    };
    writeStorageJson(SETTINGS_KEY, this.settingsCache);
    this.syncContinuous();
    return { ...this.settingsCache };
  }

  async sealedLiveWarning(): Promise<SealedLiveWarning> {
    const s = await this.getSettings();
    return {
      warning: PREVIEW_SEALED_LIVE_WARNING,
      enabled: s.sealed_live === true,
      acknowledgement_required: true,
      key: 'link.sealed_live',
    };
  }

  /* ----------------------------------------------------------------- import/sync */

  async importPgn(text: string, platformHint?: Platform | null): Promise<ImportOutcome> {
    await this.ready;
    await this.latency();
    const outcome: ImportOutcome = { parsed: 0, inserted: 0, updated: 0, duplicates: 0, errors: [] };
    const chunks = splitPgn(text);
    for (const chunk of chunks) {
      outcome.parsed += 1;
      try {
        // Parse headers with our own unescaping reader because chess.js rejects `\"` in tags.
        const { tags, rest } = pgnTags(chunk);
        const h = headerMap(tags);
        const setup = h['FEN'] ? normaliseFen(h['FEN']) : null;
        if (h['FEN'] && !setup) throw new Error(`game ${outcome.parsed}: invalid FEN tag`);
        const chess = new Chess();
        chess.loadPgn(setup ? `[SetUp "1"]\n[FEN "${setup}"]\n\n${rest}` : rest);
        const moves = chess.history({ verbose: true });
        if (moves.length === 0) throw new Error(`game ${outcome.parsed}: no moves`);
        const white = h['White'] ?? '?';
        const black = h['Black'] ?? '?';
        const rawDate = h['UTCDate'] && h['UTCDate'] !== '????.??.??' ? h['UTCDate'] : h['Date'];
        const when = parsePgnDate(rawDate, h['UTCTime']);
        const dateTag = pgnDateTag(rawDate);
        const result = previewPgnResult(h['Result']);
        const initialFen = moves[0]?.before ?? chess.fen();
        const sans = moves.map((m) => m.san).join(' ');
        const localOnly = pgnIsLocalOnly(chunk);
        const dupe = this.games.find((g) => {
          if (g.white.name !== white || g.black.name !== black) return false;
          if (!g.imported) return g.startedAt === when;
          return g.dateTag === dateTag && g.result === result &&
            g.imported.initial_fen === initialFen && g.imported.moves.map((m) => m.san).join(' ') === sans;
        });
        if (dupe) {
          // An incoming screenshot mark applies to the existing game too, as in the desktop archive.
          if (localOnly && !this.isLocalOnlyGame(dupe)) {
            dupe.localOnly = true;
            if (dupe.pgn) dupe.pgn = markPgnLocalOnly(dupe.pgn);
          }
          outcome.duplicates += 1;
          outcome.game_id = dupe.id;
          continue;
        }
        const platform = platformFromHeaders(h, platformHint);
        const id = `${platform}:import-${this.extraSeed++}`;
        outcome.game_id = id;
        const game = buildImportedGame(id, h, white, black, result, when, chess, platform);
        this.games.push({
          id,
          template: null,
          platform,
          white: { name: white, rating: num(h['WhiteElo']), title: null },
          black: { name: black, rating: num(h['BlackElo']), title: null },
          result,
          startedAt: when,
          dateTag,
          localOnly,
          opening: h['Opening'] ? { eco: h['ECO'] ?? '', name: h['Opening'] } : null,
          analysed: false,
          favourite: false,
          imported: game,
          pgn: chunk,
        });
        outcome.inserted += 1;
      } catch (e) {
        outcome.errors.push(e instanceof Error ? e.message : String(e));
      }
    }
    return outcome;
  }

  private accounts: Account[] | null = null;

  async listAccounts(): Promise<Account[]> {
    if (!this.accounts) {
      const fallback: Account[] = previewParam('accounts') === '0'
        ? []
        : [{ platform: 'lichess', username: USER, synced_until: Date.now() - 2 * 86400_000, last_sync_at: Date.now() - 3 * 3600_000, enabled: true, is_owner: true }];
      this.accounts = readStorageJson<Account[]>(ACCOUNTS_KEY, fallback).map((a) => ({ ...a, is_owner: a.is_owner ?? true }));
    }
    return this.accounts.map((a) => ({ ...a }));
  }

  async addAccount(platform: AccountPlatform, username: string): Promise<Account> {
    const name = username.trim();
    if (!name) throw new Error('invalid input: a username is required');
    const list = await this.listAccounts();
    const existing = list.find((a) => a.platform === platform && a.username.toLowerCase() === name.toLowerCase());
    if (existing) return existing;
    const account: Account = { platform, username: name, synced_until: null, last_sync_at: null, enabled: true, is_owner: true };
    this.accounts = [...list, account];
    writeStorageJson(ACCOUNTS_KEY, this.accounts);
    return account;
  }

  async setAccountOwner(platform: AccountPlatform, username: string, isOwner: boolean): Promise<void> {
    const list = await this.listAccounts();
    let found = false;
    this.accounts = list.map((a) => {
      if (a.platform !== platform || a.username.toLowerCase() !== username.toLowerCase()) return a;
      found = true;
      return { ...a, is_owner: isOwner };
    });
    if (!found) throw new Error(`account not found: ${platform}:${username}`);
    writeStorageJson(ACCOUNTS_KEY, this.accounts);
  }

  async setAccountAutoSync(platform: AccountPlatform, username: string, minutes: number | null): Promise<void> {
    if (minutes != null && !(Number.isInteger(minutes) && minutes >= 5 && minutes <= 7 * 24 * 60)) {
      throw new Error('invalid input: auto-sync runs every 5 minutes to 7 days');
    }
    const list = await this.listAccounts();
    const name = username.trim().toLowerCase();
    if (!list.some((a) => a.platform === platform && a.username.toLowerCase() === name)) {
      throw new Error(`invalid input: ${username} is not a linked account`);
    }
    this.accounts = list.map((a) => (a.platform === platform && a.username.toLowerCase() === name ? { ...a, auto_sync_minutes: minutes } : a));
    writeStorageJson(ACCOUNTS_KEY, this.accounts);
  }

  private async accountGames(platform: string, username: string): Promise<{ own: string[]; shared: string[] }> {
    await this.ready;
    const user = username.toLowerCase();
    const others = new Set((await this.listAccounts()).filter((a) => a.platform === platform).map((a) => a.username.toLowerCase()).filter((name) => name !== user));
    const games: { own: string[]; shared: string[] } = { own: [], shared: [] };
    for (const g of this.games) {
      const players = [g.white.name.toLowerCase(), g.black.name.toLowerCase()];
      if (g.platform !== platform || !players.includes(user)) continue;
      games[players.some((name) => others.has(name)) ? 'shared' : 'own'].push(g.id);
    }
    return games;
  }

  async accountGameCounts(platform: string, username: string): Promise<AccountGameCounts> {
    const { own, shared } = await this.accountGames(platform, username);
    return { own: own.length, shared: shared.length };
  }

  async removeAccount(platform: string, username: string, remove: RemoveGames): Promise<string[]> {
    const games = await this.accountGames(platform, username);
    const ids = remove === 'none' ? [] : remove === 'own' ? games.own : [...games.own, ...games.shared];
    if (ids.length > 0) await this.deleteLibraryGames(ids);
    const list = await this.listAccounts();
    this.accounts = list.filter((a) => !(a.platform === platform && a.username.toLowerCase() === username.toLowerCase()));
    writeStorageJson(ACCOUNTS_KEY, this.accounts);
    return ids;
  }

  async syncAccount(platform: AccountPlatform, username: string): Promise<SyncOutcome> {
    await this.ready;
    const name = username.trim();
    this.emitSync({ platform, username: name, fetched: 0, inserted: 0 });
    if (this.latencyMs > 0) await new Promise((resolve) => setTimeout(resolve, 1800));
    if (/^nosuch|^missing/i.test(name)) {
      throw new Error(`import: ${platform === 'chesscom' ? 'chess.com' : 'Lichess'} has no player called ${name}`);
    }
    if (/^offline/i.test(name)) {
      const service = platform === 'chesscom' ? 'Chess.com' : 'Lichess';
      throw new Error(`${service} could not be reached: the connection was refused or cut off. Try again in a few minutes. If it keeps happening, check your VPN, firewall or antivirus.`);
    }
    const rand = mulberry32(hash(name.length * 977 + this.games.length));
    const now = Date.now();
    // Like the backend, a sync resumes after the newest game already imported: an account synced
    // a few minutes ago has at most a game or two to fetch.
    const known = (await this.listAccounts()).find((a) => a.platform === platform && a.username.toLowerCase() === name.toLowerCase());
    const since = known?.synced_until ?? null;
    const recent = since != null && now - since < 3_600_000;
    const fresh = recent ? Math.floor(rand() * 2) : 6 + Math.floor(rand() * 7);
    const spacing = since != null ? Math.min(1_800_000, Math.max(1, Math.floor((now - since) / (fresh + 1)))) : 1_800_000;
    for (let i = 0; i < fresh; i++) {
      const tpl = TEMPLATES[i % 3] as (typeof TEMPLATES)[number];
      const bundle = await this.templateBundle(tpl);
      const userWhite = bundle.game.user_color === 'w';
      const opp = { name: OPPONENTS[Math.floor(rand() * OPPONENTS.length)] as string, rating: 1600 + Math.floor(rand() * 300), title: null };
      const me = { name, rating: 1700 + Math.floor(rand() * 120), title: null };
      this.games.unshift({
        id: `${platform}:sync-${this.extraSeed++}`,
        template: tpl,
        platform,
        white: userWhite ? me : opp,
        black: userWhite ? opp : me,
        result: bundle.game.result,
        startedAt: now - i * spacing,
        opening: OPENINGS[Math.floor(rand() * OPENINGS.length)] as { eco: string; name: string },
        analysed: false,
        favourite: false,
      });
      this.emitSync({ platform, username: name, fetched: i + 1, inserted: i + 1 });
    }
    const list = await this.listAccounts();
    const exists = list.some((a) => a.platform === platform && a.username.toLowerCase() === name.toLowerCase());
    this.accounts = exists
      ? list.map((a) => (a.platform === platform && a.username.toLowerCase() === name.toLowerCase() ? { ...a, last_sync_at: now, synced_until: now } : a))
      : [...list, { platform, username: name, synced_until: now, last_sync_at: now, enabled: true, is_owner: false }];
    writeStorageJson(ACCOUNTS_KEY, this.accounts);
    const duplicates = recent ? 1 : 3;
    this.emitSync({ platform, username: name, fetched: fresh + duplicates, inserted: fresh });
    return { platform, username: name, fetched: fresh + duplicates, inserted: fresh, updated: 0, duplicates, synced_until: now };
  }

  /* ------------------------------------------------------------ analysis queue */

  /** Browser build only: `?insights=empty|unanalysed|few|error|slow` forces a state for design checks. */
  async getInsights(filter: InsightsFilterWire): Promise<InsightsReport> {
    await this.ready;
    await this.listAccounts();
    const mode = (new URLSearchParams(typeof location === 'undefined' ? '' : location.search).get('insights') ?? '') as PreviewMode;
    if (mode === 'slow') await new Promise((resolve) => setTimeout(resolve, 1800));
    else await this.latency();
    if (mode === 'error') throw new Error('The archive could not be read: database is locked (preview error state).');
    const scoped = this.games.filter((g) =>
      (!filter.platform || g.platform === filter.platform) &&
      (!filter.speed || this.speedOf(g) === filter.speed) &&
      (filter.since_ms == null || g.startedAt >= filter.since_ms) &&
      (filter.until_ms == null || g.startedAt <= filter.until_ms) &&
      (!filter.color || this.colourOf(g) === filter.color),
    );
    const attributed = scoped.filter((g) => this.colourOf(g) !== null);
    const unattributed = filter.color ? 0 : scoped.length - attributed.length;
    const span = Math.max(1, this.games.length);
    const owners = new Map<string, PrincipleResult[]>();
    const brilliantMoves = new Map<string, BrilliantMove[]>();
    const positionsByGame = new Map<string, PreviewPositionSample[]>();
    const moveClassesByGame = new Map<string, MoveClassCounts>();
    for (const g of attributed) {
      if (!g.template || !g.analysed) continue;
      const tpl = await this.templateBundle(g.template);
      const color = this.colourOf(g);
      const level = 3 - this.rungsStored(g);
      const analysis = shallower(tpl.analysis, level as Level, g.startedAt % 997);
      const positions: PreviewPositionSample[] = [];
      const moveClassCounts: MoveClassCounts = {};
      for (const ply of analysis.plies) {
        if (ply.color !== color) continue;
        moveClassCounts[ply.class] = (moveClassCounts[ply.class] ?? 0) + 1;
        const fen = tpl.positions[ply.ply - 1]?.fen_before;
        if (fen) {
          positions.push({ fen, uci: ply.uci, san: ply.san, ply: ply.ply, ep_loss: ply.ep_loss });
        }
      }
      positionsByGame.set(g.id, positions);
      moveClassesByGame.set(g.id, moveClassCounts);
      owners.set(g.id, color === 'b' ? tpl.principles.black : tpl.principles.white);
      brilliantMoves.set(
        g.id,
        tpl.analysis.plies
          .filter((p) => p.color === color && p.class === 'brilliant')
          .map((p) => ({
            game_id: g.id,
            ply: p.ply,
            san: p.san,
            uci: p.uci,
            class: p.class,
            fen_after: tpl.game.moves.find((m) => m.ply === p.ply)?.fen_after ?? '',
            color: color as Color,
            started_at: g.startedAt,
          })),
      );
    }
    const facts: PreviewFact[] = attributed.map((g, i) => {
      const color: Color = this.colourOf(g) ?? 'w';
      const white = g.result === '1-0';
      const black = g.result === '0-1';
      const outcome: Outcome | null = g.result === '1/2-1/2' ? 'draw' : g.result === '*' ? null : (white && color === 'w') || (black && color === 'b') ? 'win' : 'loss';
      const op = this.openingOf(g);
      const me = color === 'w' ? g.white : g.black;
      const them = color === 'w' ? g.black : g.white;
      // A steady climb with game-to-game noise, newest game last in time.
      const rating = Math.round(1660 + (1 - i / span) * 170 + ((hash(i * 13 + 5) % 41) - 20));
      void me;
      return {
        id: g.id,
        t: g.startedAt,
        color,
        outcome,
        opening: op?.name ?? null,
        eco: op?.eco ?? null,
        speed: this.speedOf(g),
        platform: g.platform,
        analysed: g.analysed,
        opponent: them.name,
        opponentRating: them.rating,
        rating,
        ...(owners.has(g.id) ? { principles: owners.get(g.id) as PrincipleResult[] } : {}),
        brilliants: brilliantMoves.get(g.id) ?? [],
        analysisDepth: PASS_DEPTHS[this.rungsStored(g) - 1],
        moveClassCounts: moveClassesByGame.get(g.id),
        positions: positionsByGame.get(g.id),
      };
    });
    const method = (await this.getSettings()).accuracy_method;
    return buildPreviewInsights(facts, filter, Date.now(), mode, this.games.length, unattributed, method);
  }

  async lookupOpenings(fens: readonly string[]): Promise<(import('./types').Opening | null)[]> {
    return fens.map((fen) => previewOpeningAt(fen));
  }

  async wikibooksOpeningDescription(
    moves: readonly string[],
  ): Promise<import('./appTypes').WikibooksExcerpt | null> {
    if (!(await this.getSettings()).opening_wikibooks || moves.length === 0) return null;
    // The browser preview never contacts live Wikibooks or bundles CC BY-SA text.
    return null;
  }

  async archiveOpeningExplorer(fen: string): Promise<ArchiveExplorer> {
    await this.ready;
    await this.listAccounts();
    await this.latency();
    const entries: { game: Game; color: Color }[] = [];
    for (const preview of this.games) {
      const color = this.colourOf(preview);
      if (!color) continue;
      entries.push({ game: await this.getGame(preview.id), color });
    }
    return buildArchiveExplorer(fen, entries, this.explorerCache.get(`lichess|${fen}`));
  }

  async openingExplorer(database: ExplorerDatabase, fen: string): Promise<RemoteExplorer> {
    await this.ready;
    await this.latency();
    const settings = await this.getSettings();
    if (database === 'lichess' && !settings.lichess_explorer_token?.trim()) {
      return { database, fen, opening: null, white: 0, draws: 0, black: 0, moves: [], requires_token: true, cached: false };
    }
    const cacheKey = `${database}|${fen}`;
    const cached = this.explorerCache.get(cacheKey);
    if (cached) return { ...cached, cached: true };
    const response = previewRemoteExplorer(database, fen);
    this.explorerCache.set(cacheKey, response);
    return response;
  }

  puzzleCounts(): Promise<PuzzleCounts> {
    return this.puzzleBackend.counts();
  }

  woodpeckerSets(): Promise<WoodpeckerSet[]> {
    return this.puzzleBackend.woodpeckerSets();
  }

  async createWoodpecker(options: WoodpeckerOptions): Promise<WoodpeckerSet> {
    let games: Puzzle[] = [];
    if (options.source === 'game') {
      await this.ready;
      const bundles = (await Promise.all(this.games.slice(0, 24).map((g) => this.getBundle(g.id).catch(() => null))))
        .filter((bundle): bundle is ReviewBundle => !!bundle);
      games = bundles.flatMap((bundle) =>
        bundle.analysis.plies
          .filter((ply) => !bundle.game.user_color || ply.color === bundle.game.user_color)
          .map((ply) => puzzleFromPly(bundle, ply))
          .filter((p): p is Puzzle => !!p),
      );
    }
    return this.puzzleBackend.createWoodpecker(options, games);
  }

  saveWoodpecker(progress: WoodpeckerProgress): Promise<WoodpeckerSet> {
    return this.puzzleBackend.saveWoodpecker(progress);
  }

  renameWoodpecker(id: number, name: string): Promise<WoodpeckerSet> {
    return this.puzzleBackend.renameWoodpecker(id, name);
  }

  deleteWoodpecker(id: number): Promise<boolean> {
    return this.puzzleBackend.deleteWoodpecker(id);
  }

  listPuzzles(query: PuzzleQuery): Promise<Puzzle[]> {
    return this.puzzleBackend.list(query);
  }

  async causeTraining(cause: BlunderCause, gameIds: readonly string[]): Promise<CauseTraining> {
    const ids = [...new Set(gameIds)];
    const bundles = (await Promise.all(ids.map((id) => this.getBundle(id).catch(() => null))))
      .filter((bundle): bundle is ReviewBundle => !!bundle?.game.user_color);
    return {
      puzzles: this.puzzleBackend.generateForCause(bundles, cause),
      games: ids.length,
      unavailable: ids.length - bundles.length,
    };
  }

  dailyPuzzle(date: string): Promise<Puzzle | null> {
    return this.puzzleBackend.daily(date);
  }

  async generatePuzzles(includeOpponent: boolean): Promise<PuzzleGeneration> {
    await this.ready;
    const bundles = await Promise.all(this.games.slice(0, 3).map((game) => this.getBundle(game.id)));
    return this.puzzleBackend.generate(bundles, includeOpponent);
  }

  /** Preview stand-in for `add_training_puzzle`: stores the drill, grades like the shell. */
  async addTrainingPuzzle(gameId: string, ply: number): Promise<TrainingAdd> {
    const bundle = await this.getBundle(gameId);
    const p = bundle.analysis.plies[ply - 1];
    if (!p || !retryEligible(p.class)) return { status: 'not_an_error', puzzle_id: null, solver_moves: 0 };
    const puzzle = puzzleFromPly(bundle, p);
    if (!puzzle) return { status: 'no_solution', puzzle_id: null, solver_moves: 0 };
    const inserted = this.puzzleBackend.importPuzzles([puzzle]);
    return { status: inserted ? 'added' : 'already_there', puzzle_id: puzzle.id, solver_moves: Math.ceil(puzzle.moves.length / 2) };
  }

  async recordPuzzleAttempt(puzzleId: string, solved: boolean, mode: string, rated: boolean): Promise<AttemptOutcome> {
    const delay = (await this.getSettings()).missed_puzzle_delay ?? undefined;
    return this.puzzleBackend.record(puzzleId, solved, mode, rated, delay);
  }

  puzzleStats(): Promise<PuzzleStats> {
    return this.puzzleBackend.stats();
  }

  puzzleHistory(limit: number, ratedOnly?: boolean): Promise<AttemptRecord[]> {
    return this.puzzleBackend.history(limit, ratedOnly);
  }

  puzzleThemeRates(): Promise<ThemeSolveRate[]> {
    return this.puzzleBackend.themeRates();
  }

  removePuzzleDatabase(): Promise<number> {
    return this.puzzleBackend.removeDownloaded();
  }

  lichessPuzzleInfo(): Promise<LichessPuzzleInfo> {
    return this.puzzleBackend.lichessInfo();
  }

  downloadPuzzleDatabase(): Promise<PuzzleImportReport> {
    return Promise.reject(new Error('The full Lichess database download is available in the desktop app, not the browser preview.'));
  }

  puzzleDownloadStatus(): Promise<PuzzleDownloadStatus> {
    return Promise.resolve({ phase: 'idle', url: 'https://database.lichess.org/lichess_db_puzzle.csv.zst', total_bytes: 309751173, downloaded_bytes: 0, imported: 0, rejected: 0, error: null });
  }

  cancelPuzzleDownload(): Promise<boolean> {
    return Promise.resolve(false);
  }

  private depthOf(id: string, passes?: number): number {
    const override = this.depthOverrides.get(id);
    if (override != null) return override;
    const pass = passes ?? this.passesDone.get(id) ?? 3;
    return PASS_DEPTHS[Math.max(0, pass - 1)] ?? 24;
  }

  /** Stored rungs of a game's analysis: 0 = none, 1 = fast, 2 = deep, 3 = maximum. */
  private rungsStored(g: PreviewGame, settings?: ReviewSettings): number {
    if (!g.analysed) return 0;
    const pass = this.passesDone.get(g.id) ?? 3;
    const depth = this.depthOf(g.id, pass);
    if (settings && isTimeMode(settings)) {
      const limits = effectiveTimeLimits(settings.engine_time_limits);
      if (depth >= Math.max(TIMED_SUFFICIENT_DEPTH, limits.min_depth)) return 3;
      if (depth < limits.min_depth) return 0;
      const spent = this.searchMsDone.get(g.id) ?? 0;
      const rungs = ladderTimeMs(limits);
      let count = 0;
      while (count < rungs.length && spent >= rungs[count]!) count++;
      return count;
    }
    return pass;
  }

  private positionsOf(g: PreviewGame): number {
    return (g.imported?.moves.length ?? 50) + 1;
  }

  /** Queue one game; no events besides its own `queued`, so a batch can send one queue event. */
  private enqueue(id: string, target: AnalysisDepth, settings?: ReviewSettings): RequestOutcome {
    const g = this.find(id);
    if (this.running?.id === id || this.parked?.id === id) return 'already_running';
    const waiting = this.waiting.find((w) => w.id === id);
    if (waiting) {
      if (rungOf(target) > rungOf(waiting.target)) waiting.target = target;
      return 'already_queued';
    }
    const last = rungOf(target);
    const stored = this.rungsStored(g, settings);
    const timeMode = Boolean(settings && isTimeMode(settings));
    const currentDepth = g.analysed ? this.depthOf(id) : 0;
    if (
      stored > last ||
      (g.analysed && timeMode && storedSatisfiesTarget(currentDepth, this.searchMsDone.get(id), target, settings))
    ) {
      // Already meets the requested target: nothing to run.
      this.emit({
        gameId: id,
        pass: last,
        total: this.positionsOf(g),
        depth: currentDepth,
        searchMs: timeMode ? (this.searchMsDone.get(id) ?? targetTimeMs(target, settings?.engine_time_limits)) : null,
        status: 'complete',
        target,
        passes: last + 1,
      });
      return 'queued';
    }
    this.waiting.push({ id, target, positions: this.positionsOf(g), firstRung: stored });
    this.emit({ gameId: id, pass: 0, total: 0, depth: 0, status: 'queued', target, passes: last + 1 });
    this.syncContinuous();
    return 'queued';
  }

  async requestAnalysis(id: string, target?: AnalysisDepth): Promise<RequestOutcome> {
    await this.ready;
    const settings = await this.getSettings();
    const outcome = this.enqueue(id, target ?? settings.analysis_depth, settings);
    this.emitQueue();
    this.pump();
    return outcome;
  }

  async prioritiseAnalysis(id: string, asked = false, focusPly?: number | null): Promise<boolean> {
    await this.ready;
    // Stepping through moves only says where to look first; it never changes the queue.
    if (!asked && focusPly != null) return false;
    const { queue_on_open: onOpen = 'front', queue_prioritise_paused: whilePaused = 'run' } = await this.getSettings();
    if (!asked && onOpen === 'keep') return false;
    const index = this.waiting.findIndex((entry) => entry.id === id);
    if (index >= 0) this.waiting.unshift(...this.waiting.splice(index, 1));
    const known = index >= 0 || this.running?.id === id || this.parked?.id === id;
    const released = known && this.held(id) && whilePaused !== 'wait' && (asked || onOpen === 'prioritise');
    if (released && whilePaused === 'resume') {
      await this.resumeAnalysis();
    } else if (released) {
      this.letThrough.add(id);
      this.wake();
    }
    this.emitQueue();
    this.pump();
    return index >= 0 || released;
  }

  private held(id: string): boolean {
    return this.paused && !this.letThrough.has(id);
  }

  /** Let every replay check again whether it may go on. */
  private wake(): void {
    this.resumeWaiters.splice(0).forEach((w) => w());
  }

  async requestAnalysisBatch(ids: string[], target?: AnalysisDepth): Promise<BatchReport> {
    await this.ready;
    await this.latency();
    const settings = await this.getSettings();
    const report: BatchReport = { queued: 0, already_queued: 0, already_running: 0, missing: [] };
    for (const id of ids) {
      if (!this.games.some((g) => g.id === id)) {
        report.missing.push(id);
        continue;
      }
      const outcome = this.enqueue(id, target ?? settings.analysis_depth, settings);
      if (outcome === 'queued') report.queued++;
      else if (outcome === 'already_queued') report.already_queued++;
      else report.already_running++;
    }
    this.emitQueue();
    this.pump();
    return report;
  }

  /** Start the next waiting game when the worker is free and the queue is not paused. */
  private pump(): void {
    const index = this.waiting.findIndex((entry) => !this.held(entry.id));
    if (index < 0) return;
    if (this.running) {
      // Only a game held by the pause makes room for a prioritised one.
      if (this.parked || !this.held(this.running.id)) return;
      this.parked = this.running;
    }
    const next = this.waiting.splice(index, 1)[0]!;
    const job: RunningJob = { ...next, cancelled: false };
    this.running = job;
    this.emitQueue();
    void this.replay(job).finally(() => {
      this.letThrough.delete(job.id);
      if (this.parked === job) {
        this.parked = null;
      } else if (this.running === job) {
        this.running = this.parked;
        this.parked = null;
        this.wake();
      }
      this.emitQueue();
      this.pump();
      this.syncContinuous();
    });
  }

  /** A pause-aware, cancel-aware wait: false when the job was cancelled meanwhile. */
  private async tick(job: RunningJob, ms: number): Promise<boolean> {
    while ((this.held(job.id) || this.parked === job) && !job.cancelled) await new Promise<void>((resolve) => this.resumeWaiters.push(resolve));
    if (job.cancelled) return false;
    await new Promise((resolve) => globalThis.setTimeout(resolve, ms));
    return !job.cancelled;
  }

  /** The three-pass replay, from the first missing rung up to the request's target and no further. */
  private async replay(job: RunningJob): Promise<void> {
    const g = this.find(job.id);
    const settings = await this.getSettings();
    const timeMode = isTimeMode(settings);
    const timeRungs = ladderTimeMs(settings.engine_time_limits);
    const minDepth = effectiveTimeLimits(settings.engine_time_limits).min_depth;
    const total = job.positions;
    const last = rungOf(job.target);
    const passes = last + 1;
    if (!(await this.tick(job, 350))) return;
    if (!g.template) {
      // Imported in the browser: there is no engine to run.
      if (!(await this.tick(job, 150))) return;
      this.emit({ gameId: job.id, pass: 0, total, depth: 0, status: 'failed', target: job.target, passes });
      return;
    }
    this.emit({ gameId: job.id, pass: job.firstRung, total, depth: 0, status: 'running', target: job.target, passes });
    for (let pass = job.firstRung; pass <= last; pass++) {
      const steps = 12;
      const stepMs = pass === 0 ? 90 : 140;
      const rungMs = timeMode ? (timeRungs[pass] ?? timeRungs[2]) : null;
      const passDepthVal = timeMode
        ? Math.max(minDepth, PASS_DEPTHS[pass] ?? minDepth)
        : (PASS_DEPTHS[pass] as number);
      for (let k = 0; k < steps; k++) {
        if (!(await this.tick(job, stepMs))) return;
        const index = Math.round(((k + 1) / steps) * (total - 1));
        if (pass === 0) {
          let set = this.liveSeedPlies.get(job.id);
          if (!set) {
            set = new Set();
            this.liveSeedPlies.set(job.id, set);
          }
          for (let i = 0; i <= index; i++) set.add(i);
          this.emitPartial({ game_id: job.id, evaluated: set.size, total });
        }
        this.emit({
          gameId: job.id,
          pass,
          index,
          total,
          depth: passDepthVal,
          searchMs: rungMs,
          status: 'running',
          target: job.target,
          passes,
        });
      }
      this.rungMs[pass] = Math.max(1, Math.round((steps * stepMs) / total));
      if (!(await this.tick(job, 80))) return;
      if (pass === 0) this.liveSeedPlies.delete(job.id);
      const prevDepth = g.analysed ? this.depthOf(job.id) : 0;
      const nextDepth = Math.max(prevDepth, passDepthVal);
      this.passesDone.set(job.id, Math.max(this.passesDone.get(job.id) ?? 0, pass + 1));
      if (nextDepth !== (PASS_DEPTHS[pass] as number)) this.depthOverrides.set(job.id, nextDepth);
      if (rungMs != null) {
        this.searchMsDone.set(job.id, Math.max(this.searchMsDone.get(job.id) ?? 0, rungMs));
      }
      this.analysisRevision.set(job.id, (this.analysisRevision.get(job.id) ?? 0) + 1);
      g.analysed = true;
      this.emit({
        gameId: job.id,
        pass,
        total,
        depth: nextDepth,
        searchMs: rungMs,
        status: pass === last ? 'complete' : 'partial',
        target: job.target,
        passes,
      });
      if (pass < last && !(await this.tick(job, 300))) return;
    }
  }

  async cancelAnalysis(id: string): Promise<boolean> {
    const stopped = this.stop(id);
    if (stopped) this.emitQueue();
    return stopped;
  }

  private stop(id: string): boolean {
    this.liveSeedPlies.delete(id);
    const job = [this.running, this.parked].find((running) => running?.id === id);
    if (job) {
      if (job.cancelled) return false;
      job.cancelled = true;
      this.wake();
      this.emit({ gameId: id, pass: 0, total: 0, depth: 0, status: 'cancelled' });
      return true;
    }
    const at = this.waiting.findIndex((w) => w.id === id);
    if (at < 0) return false;
    this.waiting.splice(at, 1);
    this.letThrough.delete(id);
    this.emit({ gameId: id, pass: 0, total: 0, depth: 0, status: 'cancelled' });
    return true;
  }

  async cancelAllAnalysis(): Promise<number> {
    const ids = [this.running, this.parked].flatMap((job) => (job ? [job.id] : [])).concat(this.waiting.map((w) => w.id));
    const stopped = ids.filter((id) => this.stop(id)).length;
    if (stopped > 0) this.emitQueue();
    return stopped;
  }

  async pauseAnalysis(): Promise<void> {
    if (!this.paused) {
      this.paused = true;
      this.letThrough.clear();
      if (this.running && (await this.getSettings()).queue_on_pause === 'finish') this.letThrough.add(this.running.id);
    }
    this.emitQueue();
    this.syncContinuous();
  }

  async resumeAnalysis(): Promise<void> {
    this.paused = false;
    this.letThrough.clear();
    this.wake();
    this.emitQueue();
    this.pump();
    this.syncContinuous();
  }

  async analysisQueue(): Promise<QueueSnapshot> {
    return this.snapshot();
  }

  private snapshot(): QueueSnapshot {
    const activeGames = [this.running, this.parked].flatMap((job) => (job ? [{ id: job.id, target: job.target, positions: job.positions, firstRung: job.firstRung }] : []));
    return {
      paused: this.paused,
      active: activeGames[0] ?? null,
      ...(activeGames.length > 1 ? { activeGames } : {}),
      ...(this.letThrough.size > 0 ? { letThrough: [...this.letThrough] } : {}),
      queued: this.waiting.map((w) => ({ ...w })),
      queuedCount: this.waiting.length,
      msPerPosition: [...this.rungMs],
    };
  }

  private emitQueue(): void {
    const snapshot = this.snapshot();
    for (const h of this.queueHandlers) h(snapshot);
  }

  private emit(p: AnalysisProgress): void {
    for (const h of this.progressHandlers) h(p);
  }

  private emitPartial(ev: AnalysisPartialEvent): void {
    for (const h of this.partialHandlers) h(ev);
  }

  private emitSync(p: SyncProgress): void {
    for (const h of this.syncHandlers) h(p);
  }

  async engineStatus(): Promise<EngineStatus> {
    return previewEngineStatus(
      await this.getSettings(),
      this.running?.id ?? null,
      this.waiting.length,
      this.continuousState.phase === 'running',
    );
  }

  async stockfishReleases(): Promise<StockfishRelease[]> {
    return previewStockfishReleases();
  }

  async installStockfish(
    version: string,
    _buildId: string,
    _progress: (event: EngineInstallProgress) => void,
  ): Promise<EngineStatus> {
    throw new Error(`Stockfish ${version} cannot be downloaded in browser preview.`);
  }

  async startStatus(): Promise<ArchiveCopyFailure | null> {
    return previewStartStatus();
  }

  async startChoose(choice: StartChoice): Promise<ArchiveCopyFailure | null> {
    if (previewParam('start') === 'open_error' && choice === 'try_again') {
      throw new Error('database disk image is malformed (preview)');
    }
    return null;
  }

  async archiveBackupStatus(): Promise<ArchiveBackupStatus> {
    const pending = readStorageJson<PreviewPendingRestore | null>(PREVIEW_RESTORE_KEY, null);
    const last = readStorageJson<ArchiveBackupStatus['last_restore']>(PREVIEW_RESTORE_RESULT_KEY, null);
    const info: BackupInfo | null = pending
      ? { schema_version: 18, games: this.games.length, has_preferences: pending.backup.include }
      : null;
    const restore_preferences = pending?.backup.include ? pending.usePreferences : null;
    if (previewParam('upgrade_notice') !== '1') {
      return { restore_pending: info, restore_preferences, last_restore: last, upgrade_copies: [], upgrade_notice: null };
    }
    const copy = {
      name: 'openply-before-v18.sqlite',
      path: 'C:\\Users\\you\\AppData\\Roaming\\OpenPly\\openply-before-v18.sqlite',
      bytes: 18_400_000,
      made_ms: Date.now() - 60_000,
      schema_version: 17,
    };
    return { restore_pending: info, restore_preferences, last_restore: last, upgrade_copies: [copy], upgrade_notice: copy };
  }

  async backupArchive(options: BackupOptions = {}): Promise<BackupSaved | null> {
    await this.latency();
    const settings = await this.getSettings();
    const include = options.includePreferences ?? true;
    const backup: PreviewBackup = {
      include,
      settings: include ? previewPortableSettings(settings) : {},
      web: include ? (options.webPreferences ?? {}) : {},
    };
    writeStorageJson(PREVIEW_BACKUP_KEY, backup);
    return { path: 'C:\\Users\\you\\Documents\\OpenPly backup.sqlite', bytes: 18_400_000 };
  }

  async stageArchiveRestore(): Promise<BackupInfo | null> {
    await this.latency();
    const saved = readStorageJson<PreviewBackup | null>(PREVIEW_BACKUP_KEY, null);
    const settings = await this.getSettings();
    const backup: PreviewBackup = saved ?? {
      include: true,
      settings: previewPortableSettings(settings),
      web: {},
    };
    writeStorageJson(PREVIEW_RESTORE_KEY, { backup, usePreferences: null } satisfies PreviewPendingRestore);
    const info: BackupInfo = { schema_version: 18, games: this.games.length, has_preferences: backup.include };
    return info;
  }

  async setArchiveRestorePreferences(usePreferences: boolean): Promise<void> {
    const pending = readStorageJson<PreviewPendingRestore | null>(PREVIEW_RESTORE_KEY, null);
    if (!pending) return;
    writeStorageJson(PREVIEW_RESTORE_KEY, { ...pending, usePreferences } satisfies PreviewPendingRestore);
  }

  async cancelArchiveRestore(): Promise<void> {
    try {
      localStorage.removeItem(PREVIEW_RESTORE_KEY);
    } catch {
      /* storage unavailable */
    }
  }

  async takeRestoredWebPreferences(): Promise<import('./webPrefs').WebPreferences | null> {
    const restored = readStorageJson<import('./webPrefs').WebPreferences | null>(PREVIEW_RESTORED_WEB_KEY, null);
    try {
      localStorage.removeItem(PREVIEW_RESTORED_WEB_KEY);
    } catch {
      /* storage unavailable */
    }
    return restored;
  }

  async dismissRestoreResult(): Promise<void> {
    try {
      localStorage.removeItem(PREVIEW_RESTORE_RESULT_KEY);
    } catch {
      /* storage unavailable */
    }
  }

  async restartApp(): Promise<void> {
    const pending = readStorageJson<PreviewPendingRestore | null>(PREVIEW_RESTORE_KEY, null);
    if (pending) {
      const use = pending.backup.include && pending.usePreferences === true;
      const settings = await this.getSettings();
      const next = use
        ? { ...settings, ...pending.backup.settings } as ReviewSettings
        : settings;
      this.settingsCache = next;
      writeStorageJson(SETTINGS_KEY, next);
      if (use) writeStorageJson(PREVIEW_RESTORED_WEB_KEY, pending.backup.web);
      const result: ArchiveBackupStatus['last_restore'] = {
        ok: true,
        at_ms: Date.now(),
        games: this.games.length,
        safety_copy: null,
        error: null,
        preferences: pending.backup.include ? use : false,
        engine_choice_needed: false,
      };
      writeStorageJson(PREVIEW_RESTORE_RESULT_KEY, result);
      try {
        localStorage.removeItem(PREVIEW_RESTORE_KEY);
      } catch {
        /* storage unavailable */
      }
    }
    if (typeof location !== 'undefined' && typeof location.reload === 'function') location.reload();
  }

  async dismissUpgradeNotice(): Promise<void> {}

  async installLinkHost(browser: LinkBrowserId = 'firefox', extensionId?: string): Promise<LinkHostReport> {
    await this.latency();
    if (!isLinkBrowserId(browser)) throw new Error(`unknown browser ${JSON.stringify(browser)} for Ply Link`);
    if (browser === 'firefox') {
      this.linkInstalled.set(browser, null);
    } else {
      // The same rule the shell applies: a second extension is one concrete 32-letter a–p id, never a wildcard.
      const checked = validateChromiumExtensionId(extensionId?.trim() || PREVIEW_LINK_EXTENSION);
      if ('error' in checked) throw new Error('a Chromium extension id is exactly 32 letters from a to p, as chrome://extensions shows it');
      this.linkInstalled.set(browser, checked.id);
    }
    return buildPreviewLinkReport(this.linkInstalled, PREVIEW_LINK_EXTENSION);
  }

  async uninstallLinkHost(browser: LinkBrowserId = 'firefox'): Promise<LinkHostReport> {
    await this.latency();
    if (!isLinkBrowserId(browser)) throw new Error(`unknown browser ${JSON.stringify(browser)} for Ply Link`);
    this.linkInstalled.delete(browser);
    return buildPreviewLinkReport(this.linkInstalled, PREVIEW_LINK_EXTENSION);
  }

  async linkHostStatus(): Promise<LinkHostReport> {
    await this.latency();
    return buildPreviewLinkReport(this.linkInstalled, PREVIEW_LINK_EXTENSION);
  }

  async checkLinkHost(browser: LinkBrowserId): Promise<LinkCheckReport> {
    await this.latency();
    const ok = this.linkInstalled.has(browser);
    return { browser, ok, code: ok ? 'ok' : 'not_installed', detail: null };
  }

  get linkHostInstalled(): boolean {
    return this.linkInstalled.has('firefox');
  }

  practiceLessons() { return this.practiceBackend.practiceLessons(); }
  practiceOverview() { return this.practiceBackend.practiceOverview(); }
  practiceTablebase(fen: string) { return this.practiceBackend.practiceTablebase(fen); }
  practiceJudge(before: TablebaseResponse, uci: string, goal: PracticeGoal) {
    return this.practiceBackend.practiceJudge(before, uci, goal);
  }
  practiceBestDefence(before: TablebaseResponse) { return this.practiceBackend.practiceBestDefence(before); }
  practiceTablebaseEnabled() { return this.practiceBackend.practiceTablebaseEnabled(); }
  practiceSetTablebase(enabled: boolean) { return this.practiceBackend.practiceSetTablebase(enabled); }
  practiceRecordLesson(lessonId: string, succeeded: boolean, plies: number) {
    return this.practiceBackend.practiceRecordLesson(lessonId, succeeded, plies);
  }
  practiceMineRepertoire(name: string, color: Color, maxPlies: number) {
    return this.practiceBackend.practiceMineRepertoire(name, color, maxPlies);
  }
  practiceImportRepertoire(name: string, color: Color, pgn: string, maxPlies: number) {
    return this.practiceBackend.practiceImportRepertoire(name, color, pgn, maxPlies);
  }
  practiceRepertoires() { return this.practiceBackend.practiceRepertoires(); }
  practiceRenameRepertoire(repertoireId: string, name: string) {
    return this.practiceBackend.practiceRenameRepertoire(repertoireId, name);
  }
  practiceDeleteRepertoire(repertoireId: string) {
    return this.practiceBackend.practiceDeleteRepertoire(repertoireId);
  }
  practiceAddRepertoireReply(input: RepertoireReply) {
    return this.practiceBackend.practiceAddRepertoireReply(input);
  }
  practiceOpeningStats(repertoireId: string, fen: string) {
    return this.practiceBackend.practiceOpeningStats(repertoireId, fen);
  }
  practiceReviewMove(repertoireId: string, fen: string, uci: string, correct: boolean) {
    return this.practiceBackend.practiceReviewMove(repertoireId, fen, uci, correct);
  }
  practiceDueReviews(repertoireId: string) { return this.practiceBackend.practiceDueReviews(repertoireId); }
  practiceChooseMove(fen: string, rating: number | null, seed: number, opponent?: EngineOpponent | null) {
    return this.practiceBackend.practiceChooseMove(fen, rating, seed, opponent);
  }
  practiceEngineStrength() { return this.practiceBackend.practiceEngineStrength(); }
  practiceFromGame(gameId: string, ply: number) { return this.practiceBackend.practiceFromGame(gameId, ply); }
  practiceFinish(input: PracticeGameInput, evaluations: PositionEvaluation[]) {
    return this.practiceBackend.practiceFinish(input, evaluations);
  }
  practicePredictHumanMoves(fen: string, targetElo: number) {
    return this.practiceBackend.practicePredictHumanMoves(fen, targetElo);
  }
  practiceCoachMove(input: Parameters<NonNullable<AppSource['practiceCoachMove']>>[0]) {
    return this.practiceBackend.practiceCoachMove(input);
  }
  practiceConversionChallenges(limit?: number) {
    return this.practiceBackend.practiceConversionChallenges(limit);
  }

  async reviewThreat(input: {
    gameId?: string | null;
    ply?: number | null;
    fenBefore: string;
    fenAfter: string;
    playedUci?: string | null;
  }): Promise<ThreatReport> {
    await this.ready;
    if (input.gameId && input.ply != null && input.ply >= 1) {
      try {
        const bundle = await this.getBundle(input.gameId);
        const fallback = fallbackThreatReport(bundle, input.ply);
        if (fallback) return fallback;
      } catch {
        // Fall through to generic offline report when the game has no analysis yet.
      }
    }
    return {
      fen_before: input.fenBefore,
      fen_after: input.fenAfter,
      threat: null,
      threat_note: 'No cached null-move threat available in browser preview.',
      punishment: null,
      punishment_note: 'No cached punishment line available in browser preview.',
      defence: null,
      defence_supported: false,
      defence_note: 'No cached engine defence available in browser preview.',
    };
  }

  /**
   * "Why not…?" in the browser preview: there is no engine here, so only candidates among the
   * game's stored multi-PV lines can be explained. Anything else is refused, never guessed.
   */
  async explainCandidateMove(input: ExplainCandidateInput): Promise<CandidateExplanation> {
    await this.ready;
    if (input.gameId && input.ply != null && input.ply >= 1) {
      const bundle = await this.getBundle(input.gameId);
      const report = fallbackCandidateExplanation(bundle, input.ply, input.candidateUci);
      if (report) return { ...report, source: 'preview' };
    }
    throw new Error('The browser preview has no engine: only moves among the stored engine lines can be explained here.');
  }

  async reviewTablebase(fen: string): Promise<ReviewTablebaseReport> {
    const el = checkTablebaseEligibility(fen);
    const networkEnabled = await this.practiceBackend.practiceTablebaseEnabled();
    if (!el.eligible) {
      return {
        fen,
        eligible: false,
        piece_count: el.pieceCount,
        halfmove_clock: el.halfmoveClock,
        plies_to_fifty: el.pliesToFifty,
        reason: el.reason,
        outcome: null,
        raw_category: null,
        fifty_move_draw: false,
        dtm: null,
        dtz: null,
        moves: [],
        network_enabled: networkEnabled,
        requires_opt_in: false,
      };
    }
    try {
      const raw = await this.practiceBackend.practiceTablebase(fen);
      return classifyTablebaseResponse(fen, raw, networkEnabled);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (/network judging is off/i.test(msg)) {
        return {
          fen,
          eligible: true,
          piece_count: el.pieceCount,
          halfmove_clock: el.halfmoveClock,
          plies_to_fifty: el.pliesToFifty,
          reason: 'Enable network tablebase lookup (sends only the current FEN to tablebase.lichess.ovh).',
          outcome: null,
          raw_category: null,
          fifty_move_draw: false,
          dtm: null,
          dtz: null,
          moves: [],
          network_enabled: false,
          requires_opt_in: true,
        };
      }
      throw err;
    }
  }

  async reviewFindPosition(fen: string, currentGameId?: string | null, limit = 100): Promise<PositionLookupResult> {
    await this.ready;
    await this.latency();
    const games: Game[] = [];
    for (const preview of this.games) {
      games.push(await this.getGame(preview.id));
    }
    return findPositionMatches(fen, games, currentGameId, limit);
  }

  async exportAnnotatedPgn(options: ExportPgnOptions): Promise<AnnotatedPgnExport> {
    await this.ready;
    const bundle = await this.getBundle(options.game_id);
    return renderAnnotatedPgn(bundle, options);
  }

  async exportLibraryPgn(
    request: LibraryPgnExportRequest,
    onProgress?: (done: number, total: number) => void,
    signal?: AbortSignal,
  ): Promise<LibraryPgnExportResult> {
    await this.ready;
    await this.listAccounts();
    const total = request.ids.length;
    const cancelled = (): LibraryPgnExportResult => ({ exported: 0, plain: 0, failed: [], cancelled: true });
    const games: string[] = [];
    let plain = 0;
    const failed: LibraryPgnExportResult['failed'] = [];
    onProgress?.(0, total);
    for (let index = 0; index < total; index++) {
      if (signal?.aborted) return cancelled();
      const id = request.ids[index]!;
      try {
        const row = this.find(id);
        if (row.analysed) {
          const bundle = await this.getBundle(id);
          const options: ExportPgnOptions = {
            game_id: id,
            ...request.options,
            variations: [],
            notes: [],
          };
          games.push(renderAnnotatedPgn(bundle, options).pgn.trim());
        } else {
          const { pgn } = await this.getEditablePgn(id);
          games.push(pgn.trim());
          plain++;
        }
      } catch (error) {
        failed.push({ game_id: id, error: error instanceof Error ? error.message : String(error) });
      }
      onProgress?.(index + 1, total);
      await new Promise<void>((resolve) => setTimeout(resolve, 0));
    }
    if (signal?.aborted) return cancelled();
    if (games.length > 0) downloadPgnFile(`${games.join('\n\n')}\n`, request.filename);
    return { exported: games.length, plain, failed, cancelled: false };
  }

  async updaterStatus(): Promise<UpdaterStatus> {
    const s = await this.getSettings();
    return {
      ...this.updaterState,
      effective_build_dir: s.update_build_dir?.trim() || this.updaterState.default_build_dir,
      job: { ...this.updaterState.job, logs: [...this.updaterState.job.logs] },
    };
  }

  async updaterCheckPrerequisites(): Promise<BranchPrerequisites> {
    return this.updaterState.prerequisites ?? { ready: true, tools: [], missing: [] };
  }

  async updaterListBranches(): Promise<RemoteBranch[]> {
    return PREVIEW_UPDATER_BRANCHES.map((branch) => ({ ...branch }));
  }

  async updaterCheck(mode?: UpdateMode, branch?: string): Promise<UpdateCheckResult> {
    const s = await this.getSettings();
    const result = previewUpdaterCheck(this.updaterState, s, mode, branch);
    this.updaterState = { ...this.updaterState, last_check: result };
    this.emitUpdaterStatus();
    return result;
  }

  async updaterStart(mode?: UpdateMode, branch?: string): Promise<UpdaterStatus> {
    const s = await this.getSettings();
    const effectiveMode = mode ?? s.update_mode ?? 'releases';
    const effectiveBranch = (branch ?? s.update_branch ?? 'main').trim() || 'main';
    if (effectiveMode === 'releases') {
      throw new Error('No releases have been published yet.');
    }
    this.updaterState = {
      ...this.updaterState,
      job: {
        phase: 'ready_to_install',
        mode: effectiveMode,
        target_label: `${effectiveBranch} @ 9f42c11`,
        step: 'Installer built in preview mode.',
        downloaded_bytes: 0,
        total_bytes: 0,
        installer_path: 'preview://OpenPly_0.1.0_x64-setup.exe',
        installer_kind: 'nsis',
        logs: [`[preview] fetched ${effectiveBranch}`, '[preview] built UI and installer'],
        error: null,
      },
    };
    this.emitUpdaterStatus();
    return this.updaterStatus();
  }

  async updaterCancel(): Promise<boolean> {
    this.updaterState = {
      ...this.updaterState,
      job: { ...this.updaterState.job, phase: 'cancelled', step: 'Cancelled.' },
    };
    this.emitUpdaterStatus();
    return true;
  }

  async updaterInstallAndRestart(): Promise<void> {
    throw new Error('Installing updates is only available in the desktop app.');
  }

  async onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe> {
    this.progressHandlers.add(handler);
    return () => this.progressHandlers.delete(handler);
  }

  onAnalysisPartial(cb: (ev: AnalysisPartialEvent) => void): () => void {
    this.partialHandlers.add(cb);
    return () => this.partialHandlers.delete(cb);
  }

  async onAnalysisQueue(handler: (snapshot: QueueSnapshot) => void): Promise<Unsubscribe> {
    this.queueHandlers.add(handler);
    return () => this.queueHandlers.delete(handler);
  }

  async setReviewGame(id: string | null): Promise<void> {
    await this.ready;
    this.continuousOpenGameId = id;
    this.syncContinuous();
  }

  async continuousStatus(): Promise<ContinuousStatus> {
    return { ...this.continuousState };
  }

  async onContinuousAnalysis(handler: (status: ContinuousStatus) => void): Promise<Unsubscribe> {
    this.continuousHandlers.add(handler);
    return () => this.continuousHandlers.delete(handler);
  }

  private emitContinuous(next: ContinuousStatus): void {
    this.continuousState = next;
    for (const h of this.continuousHandlers) h({ ...next });
  }

  private clearContinuousTimer(): void {
    if (this.continuousTimer != null) {
      globalThis.clearTimeout(this.continuousTimer);
      this.continuousTimer = null;
    }
  }

  private syncContinuous(): void {
    this.clearContinuousTimer();
    const s = this.settingsCache;
    const enabled = s?.infinite_review === true;
    const id = this.continuousOpenGameId;
    if (!enabled) {
      if (this.continuousState.phase !== 'off') {
        this.emitContinuous({
          phase: 'off',
          gameId: null,
          currentDepth: 0,
          targetDepth: null,
          targetMs: null,
          index: null,
          total: 0,
          passCompleted: false,
        });
      }
      return;
    }
    if (!id) {
      if (this.continuousState.phase !== 'idle' || this.continuousState.gameId !== null) {
        this.emitContinuous({
          phase: 'idle',
          gameId: null,
          currentDepth: 0,
          targetDepth: null,
          targetMs: null,
          index: null,
          total: 0,
          passCompleted: false,
        });
      }
      return;
    }
    const g = this.games.find((x) => x.id === id);
    if (!g || !g.analysed || !g.template) return;
    const queueBusy = this.paused || this.running != null || this.parked != null || this.waiting.length > 0;
    const currentDepth = this.depthOf(id);
    if (queueBusy) {
      this.emitContinuous({
        phase: 'yielded',
        gameId: id,
        currentDepth,
        targetDepth: null,
        targetMs: null,
        index: null,
        total: this.positionsOf(g),
        passCompleted: false,
      });
      return;
    }
    if (currentDepth >= 40) {
      this.emitContinuous({
        phase: 'max_reached',
        gameId: id,
        currentDepth,
        targetDepth: null,
        targetMs: this.searchMsDone.get(id) ?? null,
        index: null,
        total: this.positionsOf(g),
        passCompleted: false,
      });
      return;
    }
    const nextDepth = Math.min(40, currentDepth + 2);
    const timeMode = isTimeMode(s);
    const storedMs = this.searchMsDone.get(id) ?? 0;
    const nextMs = timeMode
      ? Math.min(MAX_TIME_MS, Math.max(1_000, storedMs > 0 ? storedMs * 2 : effectiveTimeLimits(s?.engine_time_limits).fast_ms))
      : null;
    const total = this.positionsOf(g);
    const steps = 4;
    let step = 0;
    const advance = (): void => {
      if (
        this.continuousOpenGameId !== id ||
        this.settingsCache?.infinite_review !== true ||
        this.paused ||
        this.running != null ||
        this.parked != null ||
        this.waiting.length > 0
      ) {
        this.syncContinuous();
        return;
      }
      if (step < steps) {
        const index = Math.min(total - 1, Math.round(((step + 1) / steps) * (total - 1)));
        step++;
        this.emitContinuous({
          phase: 'running',
          gameId: id,
          currentDepth,
          targetDepth: nextDepth,
          targetMs: nextMs,
          index,
          total,
          passCompleted: false,
        });
        this.continuousTimer = globalThis.setTimeout(advance, 80);
        return;
      }
      this.depthOverrides.set(id, nextDepth);
      if (nextMs != null) this.searchMsDone.set(id, Math.max(this.searchMsDone.get(id) ?? 0, nextMs));
      this.analysisRevision.set(id, (this.analysisRevision.get(id) ?? 0) + 1);
      this.emitContinuous({
        phase: nextDepth >= 40 ? 'max_reached' : 'idle',
        gameId: id,
        currentDepth: nextDepth,
        targetDepth: null,
        targetMs: nextMs,
        index: null,
        total,
        passCompleted: true,
      });
      if (nextDepth < 40) {
        this.continuousTimer = globalThis.setTimeout(() => this.syncContinuous(), 140);
      }
    };
    this.emitContinuous({
      phase: 'running',
      gameId: id,
      currentDepth,
      targetDepth: nextDepth,
      targetMs: nextMs,
      index: 0,
      total,
      passCompleted: false,
    });
    this.continuousTimer = globalThis.setTimeout(advance, 80);
  }

  async onSyncProgress(handler: (progress: SyncProgress) => void): Promise<Unsubscribe> {
    this.syncHandlers.add(handler);
    return () => this.syncHandlers.delete(handler);
  }

  async onDeepLink(handler: (link: DeepLinkEvent) => void): Promise<Unsubscribe> {
    this.deepHandlers.add(handler);
    return () => this.deepHandlers.delete(handler);
  }

  /** The browser preview holds no archive graded under older rules unless `?grading_notice=1` is set. */
  async gradingStatus(): Promise<GradingStatus> {
    return previewGradingStatus();
  }

  async regradeStaleGames(): Promise<RegradeReport> {
    return { updated: 0, skipped: 0, failed: 0, failed_keys: [], changed_plies: 0, class_deltas: {}, remaining: 0 };
  }

  async dismissGradingNotice(): Promise<void> {}

  async onUpdaterStatus(handler: (status: UpdaterStatus) => void): Promise<Unsubscribe> {
    this.updaterHandlers.add(handler);
    return () => this.updaterHandlers.delete(handler);
  }

  private emitUpdaterStatus(): void {
    const snapshot: UpdaterStatus = {
      ...this.updaterState,
      job: { ...this.updaterState.job, logs: [...this.updaterState.job.logs] },
    };
    for (const h of this.updaterHandlers) h(snapshot);
  }

  /** Browser-only hook: behave as if the shell had emitted `deep-link`. */
  emitDeepLink(link: DeepLinkEvent): void {
    for (const h of this.deepHandlers) h(link);
  }
}

export { splitPgn };
