import type { TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals } from './trainingResults';
import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { LibraryFilters } from '../logic/library';
import type {
  Account,
  AccountGameCounts,
  RemoveGames,
  AccountPlatform,
  AnalysisPartialEvent,
  AnalysisProgress,
  AppSource,
  ArchiveBackupStatus,
  ArchiveCopyFailure,
  BackupInfo,
  BackupSaved,
  BatchReport,
  BranchGrade,
  BranchGradeInput,
  ContinuousStatus,
  DeepLinkEvent,
  EditablePgn,
  EngineStatus,
  EngineInstallProgress,
  StockfishRelease,
  EngineComparison,
  PgnEditOutcome,
  GameQuery,
  ImportOutcome,
  LibraryRow,
  LinkBrowserId,
  LinkCheckReport,
  LinkHostReport,
  Platform,
  QueueSnapshot,
  RequestOutcome,
  ReviewSeed,
  SealedLiveWarning,
  SyncOutcome,
  StartChoice,
  SyncProgress,
  WatchedPgnStatus,
  WatchedPgnUpdate,
  Unsubscribe,
  ArchiveExplorer,
  ExplorerDatabase,
  RemoteExplorer,
  PracticeLesson,
  PracticeOverview,
  TablebaseResponse,
  PracticeGoal,
  PracticeMoveJudgement,
  TablebaseMove,
  LessonProgress,
  OpeningRepertoire,
  RepertoireMoveStat,
  ReviewSchedule,
  ReviewItem,
  EngineOpponent,
  EngineStrength,
  PracticeMoveChoice,
  PracticeGameInput,
  RepertoireReply,
  PracticeMiniReview,
  HumanMovePrediction,
  PracticeCoachMoveInput,
  PracticeCoachFeedback,
  ConversionChallenge,
  ThreatReport,
  CandidateExplanation,
  ExplainCandidateInput,
  CoachChatRequest,
  CoachChatReply,
  CoachProgressEvent,
  CoachConnectionTest,
  CoachConnectionTestRequest,
  CoachModelList,
  CoachModelListRequest,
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
import type { GradingStatus, RegradeReport } from './appTypes';
import type { GetBundleOptions } from './source';
import type { CoachAddressing, OwnerSide } from './types';
import { enrichBranchGrade, headlineWithClass, withBookExplanations } from './coachGen';
import { documentLanguage, type Language } from '../i18n/locale';
import { t as tr } from '../i18n';
import type { InsightsFilterWire, InsightsReport } from './insightsTypes';
import type {
  AttemptOutcome, AttemptRecord, LichessPuzzleInfo, Puzzle, PuzzleCounts, PuzzleGeneration, TrainingAdd,
  WoodpeckerOptions, WoodpeckerProgress, WoodpeckerSet, ShieldDrill,
  PuzzleQuery, PuzzleStats, PuzzleDownloadStatus, PuzzleImportReport, ThemeSolveRate, CauseTraining,
} from './puzzleTypes';
import type { BlunderCause } from './types';
import type { ReviewBookmark } from './reviewBookmarks';
import type { AnalysisStudy } from '../logic/analysisStudy';
import type { SetSettingsOptions } from './source';
import type { AnalysisDepth, Game, GameAnalysis, PositionEvaluation, PositionReply, ReviewBundle, ReviewSettings, UpdateMode } from './types';

/**
 * The desktop `AppSource`: every method is one Tauri command whose JSON is the Rust serde shape of
 * `./types.ts` / `./appTypes.ts`, so nothing is transformed here. Command arguments are snake_case.
 */

/** True inside the Tauri webview, false in a plain browser. */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** The wire form of a query: `GameQuery` has non-optional booleans, so every key is explicit. */
export function wireQuery(query: GameQuery): Required<GameQuery> {
  return {
    platform: query.platform ?? null,
    speed: query.speed ?? null,
    user_color: query.user_color ?? null,
    result: query.result ?? null,
    owner_result: query.owner_result ?? null,
    player: query.player?.trim() ? query.player.trim() : null,
    opening_eco: query.opening_eco?.trim() ? query.opening_eco.trim() : null,
    opening: query.opening?.trim() ? query.opening.trim() : null,
    opponent_rating_min: query.opponent_rating_min ?? null,
    opponent_rating_max: query.opponent_rating_max ?? null,
    tag: query.tag ?? null,
    required_tags: query.required_tags ?? [],
    exclude_tag: query.exclude_tag ?? null,
    favourite_only: query.favourite_only ?? false,
    analysed_only: query.analysed_only ?? false,
    unanalysed_only: query.unanalysed_only ?? false,
    review_status: query.review_status ?? null,
    started_after: query.started_after ?? null,
    started_before: query.started_before ?? null,
    date_only_from: query.date_only_from ?? null,
    date_only_to: query.date_only_to ?? null,
    sort: query.sort ?? null,
    limit: query.limit ?? null,
    offset: query.offset ?? null,
  };
}

/** Tauri rejects with the `AppError` string; make sure callers always get an `Error`. */
function fail(error: unknown): Error {
  if (error instanceof Error) return error;
  return new Error(typeof error === 'string' ? error : JSON.stringify(error));
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw fail(error);
  }
}

/**
 * Stands in for a saved token. The shell never sends saved tokens to the webview, only
 * `has_*_token` flags; the settings screens only ask whether a token is set. The placeholder is
 * never sent back: `null` tells the shell to keep the stored token.
 */
export const SAVED_TOKEN = '\u2022\u2022\u2022\u2022';

type TokenKey = 'update_github_token' | 'lichess_explorer_token' | 'lichess_sync_token' | 'coach_ai_api_key';
type TokenFlag = 'has_update_github_token' | 'has_lichess_explorer_token' | 'has_lichess_sync_token' | 'has_coach_ai_api_key';
const TOKEN_FLAGS: [TokenKey, TokenFlag][] = [
  ['update_github_token', 'has_update_github_token'],
  ['lichess_explorer_token', 'has_lichess_explorer_token'],
  ['lichess_sync_token', 'has_lichess_sync_token'],
  ['coach_ai_api_key', 'has_coach_ai_api_key'],
];

/** Settings from the shell: presence flags become the placeholder token. */
export function settingsFromShell(settings: ReviewSettings): ReviewSettings {
  const out: ReviewSettings = { ...settings };
  for (const [token, flag] of TOKEN_FLAGS) {
    if (typeof out[flag] === 'boolean') out[token] = out[flag] ? SAVED_TOKEN : null;
    delete out[flag];
  }
  return out;
}

/** Settings for the shell: the placeholder (and any flag) never leaves the page. */
export function settingsForShell(settings: ReviewSettings): ReviewSettings {
  const out: ReviewSettings = { ...settings };
  for (const [token, flag] of TOKEN_FLAGS) {
    if (out[token] === SAVED_TOKEN) out[token] = null;
    delete out[flag];
  }
  delete out.secrets_in_keychain;
  delete out.coach_ai_key_mismatch;
  return out;
}

export class TauriSource implements AppSource {
  readonly kind = 'tauri' as const;
  private coachAddressing: CoachAddressing = 'you';
  private libraryExportId = 0;

  async listGames(): Promise<{ id: string; title: string; subtitle: string }[]> {
    const rows = await call<LibraryRow[]>('list_games', { query: wireQuery({ limit: 200 }) });
    return rows.map((row) => ({ id: row.id, title: row.title, subtitle: row.subtitle }));
  }

  listLibrary(query: GameQuery): Promise<LibraryRow[]> {
    return call<LibraryRow[]>('list_games', { query: wireQuery(query) });
  }

  countLibrary(query: GameQuery): Promise<number> {
    return call<number>('count_games', { query: wireQuery(query) });
  }

  setLibraryFavourites(ids: readonly string[], favourite: boolean): Promise<void> {
    return call<void>('set_library_favourites', { ids, favourite });
  }

  deleteLibraryGames(ids: readonly string[]): Promise<number> {
    return call<number>('delete_library_games', { ids });
  }

  listLibraryTags(): Promise<string[]> {
    return call<string[]>('list_library_tags');
  }

  editLibraryTag(ids: readonly string[], tag: string, add: boolean): Promise<void> {
    return call<void>('edit_library_tag', { ids, tag, add });
  }

  listLibraryCollections(): Promise<Record<string, Partial<LibraryFilters>>> {
    return call('list_library_collections');
  }

  saveLibraryCollection(name: string, filters: LibraryFilters | null): Promise<void> {
    return call<void>('save_library_collection', { name, filters });
  }

  getGame(id: string): Promise<Game> {
    return call<Game>('get_game', { id });
  }

  getAnalysis(id: string): Promise<GameAnalysis> {
    return call<GameAnalysis>('get_analysis', { id });
  }

  /** Ask the coach in the page's language, again if that changes before the answer is here. */
  private async spoken<T>(ask: (language: Language) => Promise<T>): Promise<T> {
    for (;;) {
      const language = documentLanguage();
      const answer = await ask(language);
      if (language === documentLanguage()) return answer;
    }
  }

  async getBundle(id: string, options?: GetBundleOptions): Promise<ReviewBundle> {
    const args: Record<string, unknown> = { id };
    if (options?.ownerOverride != null) args['owner_override'] = options.ownerOverride;
    return this.spoken(async (language) => ({
      ...withBookExplanations(await call<ReviewBundle>('get_bundle', { ...args, language }), this.coachAddressing), language,
    }));
  }

  async getReviewSeed(id: string, options?: GetBundleOptions): Promise<ReviewSeed> {
    const args: Record<string, unknown> = { id };
    if (options?.ownerOverride != null) args['owner_override'] = options.ownerOverride;
    const seed = await this.spoken((language) => call<ReviewSeed>('get_review_seed', { ...args, language }));
    const grades: Record<number, BranchGrade> = {};
    for (const [key, grade] of Object.entries(seed.grades)) {
      const ply = Number(key);
      if (!grade.note) {
        grades[ply] = grade;
        continue;
      }
      const headline = headlineWithClass(grade.note.headline, grade.analysis.class);
      grades[ply] = headline === grade.note.headline
        ? grade
        : { ...grade, note: { ...grade.note, headline } };
    }
    return { ...seed, grades };
  }

  reviewCloudEval(id: string, ply: number): Promise<PositionEvaluation | null> {
    return call<PositionEvaluation | null>('review_cloud_eval', { id, ply });
  }

  cloudEvalFen(fen: string, gameId: string | null = null): Promise<PositionEvaluation | null> {
    return call<PositionEvaluation | null>('cloud_eval_fen', { fen, game_id: gameId });
  }

  private searchId = 0;

  async analyseInfinite(fen: string, update: (ev: PositionEvaluation) => void, signal: AbortSignal): Promise<void> {
    if (signal.aborted) return;
    const id = ++this.searchId;
    const updates = new Channel<PositionEvaluation | null>();
    const stop = () => { void call<void>('stop_infinite', { id }).catch(() => {}); };
    updates.onmessage = (ev) => {
      // Registration can race a quick move or route change.
      if (ev === null) {
        if (signal.aborted) stop();
        else signal.addEventListener('abort', stop, { once: true });
      } else if (!signal.aborted) update(ev);
    };
    try {
      await call<void>('analyse_infinite', { fen, id, updates });
    } finally {
      signal.removeEventListener('abort', stop);
    }
  }

  analysePosition(fen: string, depth: number): Promise<PositionEvaluation> {
    return call<PositionEvaluation>('analyse_position', { fen, depth });
  }

  positionTalk(evaluation: PositionEvaluation, before: PositionEvaluation | null, uci: string | null): Promise<PositionReply[]> {
    return this.spoken((language) => call<PositionReply[]>('position_talk', { eval: evaluation, before, uci, language }));
  }

  analysePositionExact(fen: string, depth: number): Promise<PositionEvaluation> {
    return call<PositionEvaluation>('analyse_position_exact', { fen, depth });
  }

  compareEngines(fen: string, depth: number, secondaryPath?: string | null): Promise<EngineComparison> {
    return call<EngineComparison>('compare_engines', { fen, depth, secondary_path: secondaryPath ?? null });
  }

  validatePosition(fen: string): Promise<{ valid: boolean; errors: string[] }> {
    return call<{ valid: boolean; errors: string[] }>('validate_position', { fen });
  }

  async getSettings(): Promise<ReviewSettings> {
    const settings = settingsFromShell(await call<ReviewSettings>('get_settings'));
    if (settings.coach_addressing) this.coachAddressing = settings.coach_addressing;
    return settings;
  }

  async setSettings(settings: ReviewSettings, options: SetSettingsOptions = {}): Promise<ReviewSettings> {
    if (settings.coach_addressing) this.coachAddressing = settings.coach_addressing;
    const saved = settingsFromShell(
      await call<ReviewSettings>('set_settings', {
        settings: settingsForShell(settings),
        acknowledged_warning: options.acknowledgedWarning ?? null,
      }),
    );
    if (saved.coach_addressing) this.coachAddressing = saved.coach_addressing;
    return saved;
  }

  async setFavourite(id: string, favourite: boolean): Promise<void> {
    await call<void>('set_favourite', { id, favourite });
  }

  listReviewBookmarks(): Promise<ReviewBookmark[]> {
    return call<ReviewBookmark[]>('list_review_bookmarks');
  }

  async saveReviewBookmarks(items: ReviewBookmark[]): Promise<void> {
    await call<void>('save_review_bookmarks', { items });
  }

  listDecisionJournal(gameId?: string): Promise<import('../logic/decisionJournal').DecisionEntry[]> {
    return call<import('../logic/decisionJournal').DecisionEntry[]>('list_decision_journal', {
      game_id: gameId ?? null,
    });
  }

  async saveDecisionEntry(entry: import('../logic/decisionJournal').DecisionEntry): Promise<void> {
    await call<void>('save_decision_entry', { entry });
  }

  async deleteDecisionEntry(id: string): Promise<void> {
    await call<void>('delete_decision_entry', { id });
  }

  listAnalysisStudies(): Promise<AnalysisStudy[]> {
    return call<AnalysisStudy[]>('list_analysis_studies');
  }

  saveAnalysisStudy(study: AnalysisStudy): Promise<void> {
    return call<void>('save_analysis_study', { study });
  }

  deleteAnalysisStudy(id: string): Promise<void> {
    return call<void>('delete_analysis_study', { id });
  }

  getReviewProgress(gameId: string): Promise<import('../logic/reviewProgress').ReviewProgress | null> {
    return call<import('../logic/reviewProgress').ReviewProgress | null>('get_review_progress', { game_id: gameId });
  }

  listReviewProgress(): Promise<import('../logic/reviewProgress').ReviewProgress[]> {
    return call<import('../logic/reviewProgress').ReviewProgress[]>('list_review_progress');
  }

  async saveReviewProgress(progress: import('../logic/reviewProgress').ReviewProgress): Promise<void> {
    await call<void>('save_review_progress', { progress });
  }

  async resetReviewProgress(gameId: string): Promise<void> {
    await call<void>('reset_review_progress', { game_id: gameId });
  }

  getEditablePgn(id: string): Promise<EditablePgn> {
    return call<EditablePgn>('get_editable_pgn', { id });
  }

  saveGamePgn(id: string, expectedPgn: string, pgn: string): Promise<PgnEditOutcome> {
    return call<PgnEditOutcome>('save_game_pgn', { id, expected_pgn: expectedPgn, pgn });
  }

  importPgnUrl(url: string): Promise<ImportOutcome> {
    return call<ImportOutcome>('import_pgn_url', { url });
  }

  importPgn(text: string, platformHint?: Platform | null): Promise<ImportOutcome> {
    return call<ImportOutcome>('import_pgn', { text, platform_hint: platformHint ?? null });
  }

  syncAccount(platform: AccountPlatform, username: string): Promise<SyncOutcome> {
    return call<SyncOutcome>('sync_account', { platform, username });
  }

  listAccounts(): Promise<Account[]> {
    return call<Account[]>('list_accounts');
  }

  addAccount(platform: AccountPlatform, username: string): Promise<Account> {
    return call<Account>('add_account', { platform, username });
  }

  async setAccountOwner(platform: AccountPlatform, username: string, isOwner: boolean): Promise<void> {
    await call<void>('set_account_owner', { platform, username, is_owner: isOwner });
  }

  setGameOwnerOverride(id: string, side: OwnerSide | null): Promise<OwnerSide> {
    return call<OwnerSide>('set_game_owner_override', { id, side });
  }

  async setAccountAutoSync(platform: AccountPlatform, username: string, minutes: number | null): Promise<void> {
    await call<void>('set_account_auto_sync', { platform, username, minutes });
  }

  accountGameCounts(platform: string, username: string): Promise<AccountGameCounts> {
    return call<AccountGameCounts>('account_game_counts', { platform, username });
  }

  removeAccount(platform: string, username: string, games: RemoveGames): Promise<string[]> {
    return call<string[]>('remove_account', { platform, username, games });
  }

  getInsights(filter: InsightsFilterWire, onProgress?: (done: number, total: number) => void): Promise<InsightsReport> {
    const progress = onProgress ? new Channel<[number, number]>() : null;
    if (progress && onProgress) progress.onmessage = ([done, total]) => onProgress(done, total);
    return call<InsightsReport>('get_insights', { filter, progress });
  }

  lookupOpenings(fens: readonly string[]): Promise<(import('./types').Opening | null)[]> {
    return call<(import('./types').Opening | null)[]>('lookup_openings', { fens });
  }

  wikibooksOpeningDescription(
    moves: readonly string[],
    fen: string,
    gameId: string | null = null,
  ): Promise<import('./appTypes').WikibooksExcerpt | null> {
    return call<import('./appTypes').WikibooksExcerpt | null>('wikibooks_opening_description', {
      moves,
      fen,
      game_id: gameId,
    });
  }

  cachedOpeningTranslation(
    request: import('./appTypes').OpeningTranslationRequest,
  ): Promise<import('./appTypes').OpeningTranslation | null> {
    return call<import('./appTypes').OpeningTranslation | null>('cached_opening_translation', { request });
  }

  translateOpening(
    id: number,
    request: import('./appTypes').OpeningTranslationRequest,
  ): Promise<import('./appTypes').OpeningTranslation> {
    return call<import('./appTypes').OpeningTranslation>('translate_opening', { id, request });
  }

  cancelOpeningTranslation(id: number): Promise<void> {
    return call<void>('cancel_opening_translation', { id });
  }

  openExternalLink(url: string): Promise<void> {
    return call<void>('open_external_link', { url });
  }

  archiveOpeningExplorer(fen: string): Promise<ArchiveExplorer> {
    return call<ArchiveExplorer>('archive_opening_explorer', { fen });
  }

  openingExplorer(database: ExplorerDatabase, fen: string, gameId: string | null = null): Promise<RemoteExplorer> {
    return call<RemoteExplorer>('opening_explorer', { database, fen, game_id: gameId });
  }

  async gradeBranchMove(input: BranchGradeInput): Promise<BranchGrade> {
    const grade = await this.spoken((language) => call<BranchGrade>('grade_branch_move', {
      game_id: input.game.id,
      fen_before: input.fenBefore,
      uci: input.uci,
      san: input.san,
      before: input.before,
      after: input.after,
      ply: input.ply ?? null,
      language,
    }));
    return enrichBranchGrade(grade, input, this.coachAddressing);
  }

  puzzleCounts(): Promise<PuzzleCounts> {
    return call<PuzzleCounts>('puzzle_counts');
  }

  woodpeckerSets(): Promise<WoodpeckerSet[]> {
    return call('woodpecker_sets');
  }

  createWoodpecker(options: WoodpeckerOptions): Promise<WoodpeckerSet> {
    return call('create_woodpecker', { options });
  }

  saveWoodpecker(progress: WoodpeckerProgress): Promise<WoodpeckerSet> {
    return call('save_woodpecker', { progress });
  }

  renameWoodpecker(id: number, name: string): Promise<WoodpeckerSet> {
    return call('rename_woodpecker', { id, name });
  }

  deleteWoodpecker(id: number): Promise<boolean> {
    return call('delete_woodpecker', { id });
  }

  blunderShield(limit: number): Promise<ShieldDrill[]> {
    return call('blunder_shield', { limit, language: documentLanguage() });
  }

  recordTrainingResult(result: TrainingResult): Promise<boolean> {
    return call('record_training_result', { result });
  }

  importTrainingBaseline(section: TrainingSection, baseline: TrainingBaseline): Promise<boolean> {
    return call('import_training_baseline', { section, baseline });
  }

  trainingTotals(section: TrainingSection): Promise<TrainingTotals> {
    return call('training_totals', { section });
  }

  listPuzzles(query: PuzzleQuery): Promise<Puzzle[]> {
    return call<Puzzle[]>('list_puzzles', { query });
  }

  dailyPuzzle(date: string): Promise<Puzzle | null> {
    return call<Puzzle | null>('daily_puzzle', { date });
  }

  generatePuzzles(includeOpponent: boolean): Promise<PuzzleGeneration> {
    return call<PuzzleGeneration>('generate_puzzles', { include_opponent: includeOpponent });
  }

  causeTraining(cause: BlunderCause, gameIds: readonly string[]): Promise<CauseTraining> {
    return call<CauseTraining>('cause_training_puzzles', { cause, game_ids: gameIds });
  }

  addTrainingPuzzle(gameId: string, ply: number): Promise<TrainingAdd> {
    return call<TrainingAdd>('add_training_puzzle', { id: gameId, ply });
  }

  recordPuzzleAttempt(puzzleId: string, solved: boolean, mode: string, rated: boolean): Promise<AttemptOutcome> {
    return call<AttemptOutcome>('record_puzzle_attempt', { puzzle_id: puzzleId, solved, mode, rated });
  }

  puzzleStats(): Promise<PuzzleStats> {
    return call<PuzzleStats>('puzzle_stats');
  }

  puzzleHistory(limit: number, ratedOnly = false): Promise<AttemptRecord[]> {
    return call<AttemptRecord[]>('puzzle_history', { limit, rated_only: ratedOnly });
  }

  puzzleThemeRates(): Promise<ThemeSolveRate[]> {
    return call<ThemeSolveRate[]>('puzzle_theme_rates');
  }

  removePuzzleDatabase(): Promise<number> {
    return call<number>('remove_puzzle_database');
  }

  lichessPuzzleInfo(): Promise<LichessPuzzleInfo> {
    return call<LichessPuzzleInfo>('lichess_puzzle_info');
  }

  downloadPuzzleDatabase(): Promise<PuzzleImportReport> {
    return call<PuzzleImportReport>('download_puzzle_database');
  }

  puzzleDownloadStatus(): Promise<PuzzleDownloadStatus> {
    return call<PuzzleDownloadStatus>('puzzle_download_status');
  }

  cancelPuzzleDownload(): Promise<boolean> {
    return call<boolean>('cancel_puzzle_download');
  }

  requestAnalysis(id: string, target?: AnalysisDepth): Promise<RequestOutcome> {
    return call<RequestOutcome>('request_analysis', { id, target: target ?? null });
  }

  prioritiseAnalysis(id: string, asked?: boolean, focusPly?: number | null): Promise<boolean> {
    return call<boolean>('prioritise_analysis', {
      id,
      asked: asked ?? null,
      focus_ply: focusPly ?? null,
    });
  }

  requestAnalysisBatch(ids: string[], target?: AnalysisDepth): Promise<BatchReport> {
    return call<BatchReport>('request_analysis_batch', { ids, target: target ?? null });
  }

  cancelAnalysis(id: string): Promise<boolean> {
    return call<boolean>('cancel_analysis', { id });
  }

  cancelAllAnalysis(): Promise<number> {
    return call<number>('cancel_all_analysis');
  }

  async pauseAnalysis(): Promise<void> {
    await call<void>('pause_analysis');
  }

  async resumeAnalysis(): Promise<void> {
    await call<void>('resume_analysis');
  }

  analysisQueue(): Promise<QueueSnapshot> {
    return call<QueueSnapshot>('analysis_queue');
  }

  stockfishReleases(check: boolean): Promise<StockfishRelease[]> {
    return call<StockfishRelease[]>('stockfish_releases', { check });
  }

  installStockfish(version: string, buildId: string, report: (event: EngineInstallProgress) => void): Promise<EngineStatus> {
    const progress = new Channel<EngineInstallProgress>();
    progress.onmessage = report;
    return call<EngineStatus>('install_stockfish', { version, build_id: buildId, progress });
  }

  pickEngineFile(): Promise<string | null> {
    return call<string | null>('pick_engine_file');
  }

  pickCompareEngineFile(): Promise<string | null> {
    return call<string | null>('pick_compare_engine_file');
  }

  pickUpdateBuildFolder(): Promise<string | null> {
    return call<string | null>('pick_update_build_folder');
  }

  pickSyzygyFolder(): Promise<string | null> {
    return call<string | null>('pick_syzygy_folder');
  }

  startStatus(): Promise<ArchiveCopyFailure | null> {
    return call<ArchiveCopyFailure | null>('start_status');
  }

  startChoose(choice: StartChoice): Promise<ArchiveCopyFailure | null> {
    return call<ArchiveCopyFailure | null>('start_choose', { choice });
  }

  quitApp(): Promise<void> {
    return call<void>('quit_app');
  }

  backupArchive(options: import('./appTypes').BackupOptions = {}): Promise<BackupSaved | null> {
    return call<BackupSaved | null>('backup_archive', {
      include_preferences: options.includePreferences ?? true,
      web_preferences: options.webPreferences ?? null,
    });
  }

  stageArchiveRestore(): Promise<BackupInfo | null> {
    return call<BackupInfo | null>('stage_archive_restore');
  }

  setArchiveRestorePreferences(usePreferences: boolean): Promise<void> {
    return call<void>('set_archive_restore_preferences', { use_preferences: usePreferences });
  }

  cancelArchiveRestore(): Promise<void> {
    return call<void>('cancel_archive_restore');
  }

  archiveBackupStatus(): Promise<ArchiveBackupStatus> {
    return call<ArchiveBackupStatus>('archive_backup_status');
  }

  async takeRestoredWebPreferences(): Promise<import('./webPrefs').WebPreferences | null> {
    const value = await call<import('./webPrefs').WebPreferences | null>('take_restored_web_preferences');
    return value ?? null;
  }

  dismissRestoreResult(): Promise<void> {
    return call<void>('dismiss_restore_result');
  }

  dismissUpgradeNotice(): Promise<void> {
    return call<void>('dismiss_upgrade_notice');
  }

  deleteUpgradeCopy(name: string): Promise<void> {
    return call<void>('delete_upgrade_copy', { name });
  }

  restartApp(): Promise<void> {
    return call<void>('restart_app');
  }

  diagnosticsText(): Promise<string> {
    return call<string>('diagnostics_text');
  }

  openLogFolder(): Promise<void> {
    return call<void>('open_log_folder');
  }

  engineStatus(): Promise<EngineStatus> {
    return call<EngineStatus>('engine_status');
  }

  sealedLiveWarning(): Promise<SealedLiveWarning> {
    return call<SealedLiveWarning>('get_sealed_live_warning');
  }

  /** Explicit user action only: registers the Ply Link native-messaging host. */
  installLinkHost(browser?: LinkBrowserId, extensionId?: string): Promise<LinkHostReport> {
    return call<LinkHostReport>('install_link_host', { browser: browser ?? null, extension_id: extensionId ?? null });
  }

  uninstallLinkHost(browser?: LinkBrowserId): Promise<LinkHostReport> {
    return call<LinkHostReport>('uninstall_link_host', { browser: browser ?? null });
  }

  linkHostStatus(): Promise<LinkHostReport> {
    return call<LinkHostReport>('link_host_status');
  }

  checkLinkHost(browser: LinkBrowserId): Promise<LinkCheckReport> {
    return call<LinkCheckReport>('check_link_host', { browser });
  }

  async practiceLessons(): Promise<PracticeLesson[]> {
    return call<PracticeLesson[]>('practice_lessons');
  }

  async practiceOverview(): Promise<PracticeOverview> {
    return call<PracticeOverview>('practice_overview');
  }

  async practiceTablebase(fen: string): Promise<TablebaseResponse> {
    return call<TablebaseResponse>('practice_tablebase', { fen });
  }

  async practiceJudge(before: TablebaseResponse, uci: string, goal: PracticeGoal): Promise<PracticeMoveJudgement> {
    return call<PracticeMoveJudgement>('practice_judge', { before, uci, goal });
  }

  async practiceBestDefence(before: TablebaseResponse): Promise<TablebaseMove | null> {
    return call<TablebaseMove | null>('practice_best_defence', { before });
  }

  async practiceTablebaseEnabled(): Promise<boolean> {
    return call<boolean>('practice_tablebase_enabled');
  }

  async practiceSetTablebase(enabled: boolean): Promise<boolean> {
    return call<boolean>('practice_set_tablebase', { enabled });
  }

  async practiceRecordLesson(lessonId: string, succeeded: boolean, plies: number): Promise<LessonProgress> {
    return call<LessonProgress>('practice_record_lesson', { lesson_id: lessonId, succeeded, plies });
  }

  async practiceMineRepertoire(name: string, color: 'w' | 'b', maxPlies: number): Promise<OpeningRepertoire> {
    return call<OpeningRepertoire>('practice_mine_repertoire', { name, color, max_plies: maxPlies });
  }

  async practiceImportRepertoire(name: string, color: 'w' | 'b', pgn: string, maxPlies: number): Promise<OpeningRepertoire> {
    return call<OpeningRepertoire>('practice_import_repertoire', { name, color, pgn, max_plies: maxPlies });
  }

  async practiceRepertoires(): Promise<OpeningRepertoire[]> {
    return call<OpeningRepertoire[]>('practice_repertoires');
  }

  async practiceRenameRepertoire(repertoireId: string, name: string): Promise<OpeningRepertoire> {
    return call<OpeningRepertoire>('practice_rename_repertoire', { repertoire_id: repertoireId, name });
  }

  async practiceDeleteRepertoire(repertoireId: string): Promise<boolean> {
    return call<boolean>('practice_delete_repertoire', { repertoire_id: repertoireId });
  }

  async practiceAddRepertoireReply(input: RepertoireReply): Promise<void> {
    return call<void>('practice_add_repertoire_reply', { ...input });
  }

  async practiceOpeningStats(repertoireId: string, fen: string): Promise<RepertoireMoveStat[]> {
    return call<RepertoireMoveStat[]>('practice_opening_stats', { repertoire_id: repertoireId, fen });
  }

  async practiceReviewMove(repertoireId: string, fen: string, uci: string, correct: boolean): Promise<ReviewSchedule> {
    return call<ReviewSchedule>('practice_review_move', { repertoire_id: repertoireId, fen, uci, correct });
  }

  async practiceDueReviews(repertoireId: string): Promise<ReviewItem[]> {
    return call<ReviewItem[]>('practice_due_reviews', { repertoire_id: repertoireId });
  }

  async practiceChooseMove(fen: string, rating: number | null, seed: number, opponent: EngineOpponent | null = null): Promise<PracticeMoveChoice> {
    return call<PracticeMoveChoice>('practice_choose_move', { fen, rating, seed, opponent });
  }

  async practiceEngineStrength(): Promise<EngineStrength> {
    return call<EngineStrength>('practice_engine_strength');
  }

  async practiceFromGame(gameId: string, ply: number): Promise<PracticeGameInput> {
    return call<PracticeGameInput>('practice_from_game', { game_id: gameId, ply });
  }

  async practiceFinish(input: PracticeGameInput, evaluations: PositionEvaluation[]): Promise<PracticeMiniReview> {
    return call<PracticeMiniReview>('practice_finish', { input, evaluations });
  }

  async practicePredictHumanMoves(fen: string, targetElo: number): Promise<HumanMovePrediction> {
    return call<HumanMovePrediction>('practice_predict_human_moves', { fen, target_elo: targetElo });
  }

  async practiceCoachMove(input: PracticeCoachMoveInput): Promise<PracticeCoachFeedback> {
    return call<PracticeCoachFeedback>('practice_coach_move', {
      fen_before: input.fenBefore,
      uci: input.uci,
      user_color: input.userColor,
      before_eval: input.beforeEval ?? null,
      language: documentLanguage(),
    });
  }

  async practiceConversionChallenges(limit?: number): Promise<ConversionChallenge[]> {
    return call<ConversionChallenge[]>('practice_conversion_challenges', { limit: limit ?? null });
  }

  async reviewThreat(input: {
    gameId?: string | null;
    ply?: number | null;
    fenBefore: string;
    fenAfter: string;
    playedUci?: string | null;
    depth?: number;
  }): Promise<ThreatReport> {
    return call<ThreatReport>('review_threat', {
      game_id: input.gameId ?? null,
      ply: input.ply ?? null,
      fen_before: input.fenBefore,
      fen_after: input.fenAfter,
      played_uci: input.playedUci ?? null,
      depth: input.depth ?? null,
      language: documentLanguage(),
    });
  }

  async explainCandidateMove(input: ExplainCandidateInput): Promise<CandidateExplanation> {
    return call<CandidateExplanation>('explain_candidate_move', {
      fen: input.fen,
      played_uci: input.playedUci ?? null,
      candidate_uci: input.candidateUci,
      depth: input.depth ?? null,
      game_id: input.gameId ?? null,
      ply: input.ply ?? null,
      language: documentLanguage(),
    });
  }

  async coachChat(request: CoachChatRequest, report?: (event: CoachProgressEvent) => void): Promise<CoachChatReply> {
    const progress = new Channel<CoachProgressEvent>();
    if (report) progress.onmessage = report;
    return call<CoachChatReply>('coach_ai_chat', {
      request: {
        scope: request.scope,
        task: request.task ?? 'ask',
        game_id: request.gameId ?? null,
        ply: request.ply ?? null,
        fen: request.fen ?? null,
        insights_filter: request.insightsFilter ?? null,
        history: request.history,
        local_only: request.localOnly ?? false,
        exercise: request.exercise ?? null,
        language: request.language ?? null,
        question: request.question,
        model: request.model ?? null,
      },
      progress,
    });
  }

  async coachListModels(request: CoachModelListRequest): Promise<CoachModelList> {
    return call<CoachModelList>('coach_ai_list_models', {
      request: { provider: request.provider, url: request.url ?? null, api_key: request.apiKey ?? null },
    });
  }

  async coachTestConnection(request: CoachConnectionTestRequest): Promise<CoachConnectionTest> {
    return call<CoachConnectionTest>('coach_ai_test_connection', {
      request: { provider: request.provider, url: request.url ?? null, api_key: request.apiKey ?? null, model: request.model ?? null },
    });
  }

  async reviewTablebase(fen: string, gameId: string | null = null): Promise<ReviewTablebaseReport> {
    return call<ReviewTablebaseReport>('review_tablebase', { fen, game_id: gameId });
  }

  async markLocalOnlyPositions(fens: string[]): Promise<void> {
    await call<void>('mark_local_only_positions', { fens });
  }

  gameIsLocalOnly(gameId: string): Promise<boolean> {
    return call<boolean>('game_is_local_only', { game_id: gameId });
  }

  positionIsLocalOnly(fen: string, gameId?: string | null): Promise<boolean> {
    return call<boolean>('position_is_local_only', { fen, game_id: gameId ?? null });
  }

  async reviewFindPosition(fen: string, currentGameId?: string | null, limit?: number): Promise<PositionLookupResult> {
    return call<PositionLookupResult>('review_find_position', {
      fen,
      current_game_id: currentGameId ?? null,
      limit: limit ?? null,
    });
  }

  async exportAnnotatedPgn(options: ExportPgnOptions): Promise<AnnotatedPgnExport> {
    return call<AnnotatedPgnExport>('export_annotated_pgn', { options, language: documentLanguage() });
  }

  async exportLibraryPgn(
    request: LibraryPgnExportRequest,
    onProgress?: (done: number, total: number) => void,
    signal?: AbortSignal,
  ): Promise<LibraryPgnExportResult> {
    const cancelled: LibraryPgnExportResult = { exported: 0, plain: 0, failed: [], cancelled: true };
    if (signal?.aborted) return cancelled;
    const path = await call<string | null>('pick_pgn_export_path', {
      default_name: request.filename,
      title: tr('libraryExport.saveDialogTitle'),
    });
    if (!path || signal?.aborted) return cancelled;
    const id = ++this.libraryExportId;
    const progress = new Channel<{ done: number; total: number }>();
    if (onProgress) progress.onmessage = ({ done, total }) => onProgress(done, total);
    const cancel = () => {
      void call<void>('cancel_library_pgn_export', { id }).catch(() => {});
    };
    signal?.addEventListener('abort', cancel, { once: true });
    try {
      return await call<LibraryPgnExportResult>('export_library_pgn', {
        id,
        ids: request.ids,
        options: request.options,
        path,
        language: documentLanguage(),
        progress,
      });
    } finally {
      signal?.removeEventListener('abort', cancel);
    }
  }

  async updaterStatus(): Promise<UpdaterStatus> {
    return call<UpdaterStatus>('updater_status');
  }

  async updaterCheckPrerequisites(): Promise<BranchPrerequisites> {
    return call<BranchPrerequisites>('updater_check_prerequisites');
  }

  async updaterListBranches(): Promise<RemoteBranch[]> {
    return call<RemoteBranch[]>('updater_list_branches');
  }

  async updaterCheck(mode?: UpdateMode, branch?: string): Promise<UpdateCheckResult> {
    return call<UpdateCheckResult>('updater_check', {
      mode: mode ?? null,
      branch: branch ?? null,
    });
  }

  async updaterStart(mode?: UpdateMode, branch?: string): Promise<UpdaterStatus> {
    return call<UpdaterStatus>('updater_start', {
      mode: mode ?? null,
      branch: branch ?? null,
    });
  }

  async updaterCancel(): Promise<boolean> {
    return call<boolean>('updater_cancel');
  }

  async updaterInstallAndRestart(): Promise<void> {
    await call<void>('updater_install_and_restart');
  }

  async onAnalysisProgress(handler: (progress: AnalysisProgress) => void): Promise<Unsubscribe> {
    return listen<AnalysisProgress>('analysis-progress', (event) => handler(event.payload));
  }

  onAnalysisPartial(cb: (ev: AnalysisPartialEvent) => void): () => void {
    let unlisten: Unsubscribe | null = null;
    let disposed = false;
    void listen<AnalysisPartialEvent>('analysis-partial', (event) => cb(event.payload)).then(
      (fn) => {
        if (disposed) fn();
        else unlisten = fn;
      },
      () => {},
    );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }

  async onAnalysisQueue(handler: (snapshot: QueueSnapshot) => void): Promise<Unsubscribe> {
    return listen<QueueSnapshot>('analysis-queue', (event) => handler(event.payload));
  }

  async setReviewGame(id: string | null): Promise<void> {
    await call<void>('set_review_game', { id });
  }

  continuousStatus(): Promise<ContinuousStatus> {
    return call<ContinuousStatus>('continuous_status');
  }

  async onContinuousAnalysis(handler: (status: ContinuousStatus) => void): Promise<Unsubscribe> {
    return listen<ContinuousStatus>('continuous-analysis', (event) => handler(event.payload));
  }

  watchedPgnStatus(): Promise<WatchedPgnStatus> {
    return invoke<WatchedPgnStatus>('watched_pgn_status');
  }

  setWatchedPgnFolder(folder: string | null): Promise<WatchedPgnStatus> {
    return invoke<WatchedPgnStatus>('set_watched_pgn_folder', { folder });
  }

  pickWatchedPgnFolder(): Promise<string | null> {
    return call<string | null>('pick_watched_pgn_folder');
  }

  async onWatchedPgnUpdate(handler: (update: WatchedPgnUpdate) => void): Promise<Unsubscribe> {
    return listen<WatchedPgnUpdate>('watched-pgn-update', ({ payload }) => handler(payload));
  }

  async onSyncProgress(handler: (progress: SyncProgress) => void): Promise<Unsubscribe> {
    return listen<SyncProgress>('sync-progress', (event) => handler(event.payload));
  }

  async onDeepLink(handler: (link: DeepLinkEvent) => void): Promise<Unsubscribe> {
    const unlisten = await listen<DeepLinkEvent>('deep-link', (event) => handler(event.payload));
    // Links that arrived before this subscription (the one that launched the app) wait in the
    // shell until asked for; from now on they arrive as events.
    // If that fails the shell keeps holding them back, so the caller has to know.
    let pending: DeepLinkEvent[];
    try {
      pending = await call<DeepLinkEvent[]>('take_pending_deep_links');
    } catch (error) {
      unlisten();
      throw error;
    }
    for (const link of pending) handler(link);
    return unlisten;
  }

  async onUpdaterStatus(handler: (status: UpdaterStatus) => void): Promise<Unsubscribe> {
    return listen<UpdaterStatus>('updater-status', (event) => handler(event.payload));
  }

  gradingStatus(): Promise<GradingStatus> {
    return call<GradingStatus>('get_grading_status');
  }

  regradeStaleGames(limit: number, exclude: Array<[string, string]>): Promise<RegradeReport> {
    return call<RegradeReport>('regrade_stale_games', { limit, exclude });
  }

  async dismissGradingNotice(): Promise<void> {
    await call<null>('dismiss_grading_notice');
  }
}
