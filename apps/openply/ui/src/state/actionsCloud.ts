import { Chess } from 'chess.js';
import type { AnalysisPartialEvent, AppSource, ArchiveExplorer, ReviewSeed } from '../data/appTypes';
import { enrichBranchGrade } from '../data/coachGen';
import { playUci } from '../data/chessutil';
import type { Arrow, EvaluationSource, PositionEvaluation, Span } from '../data/types';
import { makeBranchFeedback } from '../logic/branch';
import { clampPly } from '../logic/nav';
import { replySamples } from '../logic/risky';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import {
  START_FEN,
  cloudGradeAt,
  fenAtPly,
  isCloudOnlySource,
  isHiddenCloud,
  plyAnalysis,
  previewAt,
  totalPlies,
  trickyAt,
  visiblePreview,
} from './selectors';
import type { AppState, Store, Variation } from './store';

/** How far into the game the cloud walk looks; the cloud rarely knows positions past this. */
const CLOUD_OPENING_PLIES = 40;
const BRANCH_DEPTH = 10;
const FOCUS_DEBOUNCE_MS = 120;

export interface CloudActionsHost {
  readonly store: Store;
  readonly source: AppSource;
  loadToken(): number;
  isActive(): boolean;
  goto(ply: number): void;
  stopAutoplay(): void;
  stopAll(): void;
  clearTransient(): Partial<AppState>;
  buildVariation(
    kind: Variation['kind'],
    startFen: string,
    ucis: string[],
    label: string,
    note: Span[],
    arrows: Arrow[],
  ): Variation | null;
  setVariation(v: Variation | null, animate?: boolean): void;
  toast(msg: string): void;
}

/** Cloud preview lookups, review seed hydration, cloud opening grading, focus-prioritise, and guess mode. */
export class CloudActions {
  private coverageRun = 0;
  private cloudInFlight: Promise<void> | null = null;
  /** The load token the cloud opening walk last ran for (one walk per opened game). */
  private cloudSweep = -1;
  private cloudReads: { token: number; reads: Map<number, Promise<void>> } = { token: -1, reads: new Map() };
  private seedInFlight: { gameId: string; token: number } | null = null;
  private seedQueued: { gameId: string; token: number } | null = null;
  private pendingSeed: { token: number; gameId: string; seed: ReviewSeed } | null = null;
  private focusTimer: ReturnType<typeof setTimeout> | null = null;
  private lastFocusSent: { token: number; gameId: string; ply: number } | null = null;

  constructor(private readonly host: CloudActionsHost) {}

  private get store(): Store {
    return this.host.store;
  }

  private get source(): AppSource {
    return this.host.source;
  }

  private get s(): AppState {
    return this.host.store.state;
  }

  resetForGame(): void {
    this.pendingSeed = null;
    this.seedQueued = null;
    this.lastFocusSent = null;
    this.clearFocusTimer();
  }

  clearPendingSeed(): void {
    this.pendingSeed = null;
  }

  applyPendingSeedIfReady(id: string): void {
    const token = this.host.loadToken();
    if (this.pendingSeed && this.pendingSeed.token === token && this.pendingSeed.gameId === id) {
      const pending = this.pendingSeed;
      this.pendingSeed = null;
      this.applyReviewSeed(id, token, pending.seed);
    }
  }

  stopCoverage(): void {
    this.coverageRun++;
    if (this.s.checkingCoverage) this.store.set({ checkingCoverage: false });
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
    const token = this.host.loadToken();
    // Null reserves this lookup until a response arrives. A newer Explorer result takes priority.
    this.store.set({ trickySamples: { ...this.s.trickySamples, [key]: null } });
    try {
      const data = await this.source.archiveOpeningExplorer(fen);
      if (this.host.isActive() && token === this.host.loadToken() && this.s.trickySamples[key] === null) save(data);
    } catch {
      // The engine explanation stands on its own if the archive is unavailable.
    }
  }

  async previewCloudPosition(): Promise<void> {
    const { bundle, gameId, ply, settings, cloudPreview, screen, explore, variation, checkingCoverage } = this.s;
    if (!this.host.isActive() || this.cloudInFlight || !this.source.reviewCloudEval ||
        !settings.cloud_evals || !bundle || hasEngineAnalysis(bundle) || screen !== 'review' ||
        explore || variation || checkingCoverage || Object.hasOwn(cloudPreview, ply)) return;
    const request = this.readCloudPosition(gameId, ply, this.host.loadToken());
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
    if (this.host.isActive() && token === this.host.loadToken() && this.s.settings.cloud_evals) {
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
    const token = this.host.loadToken();
    const run = ++this.coverageRun;
    const isCurrent = () => this.host.isActive() && run === this.coverageRun && token === this.host.loadToken() &&
      this.s.settings.cloud_evals && this.s.bundle && !hasEngineAnalysis(this.s.bundle) &&
      this.s.screen === 'review';
    this.host.stopAutoplay();
    this.store.set({ checkingCoverage: true });
    try {
      await this.cloudInFlight;
      for (let ply = 0; ply <= totalPlies(this.s) && isCurrent(); ply++) {
        if (this.s.positionPreviews[ply]?.lines.length) continue;
        if (!Object.hasOwn(this.s.cloudPreview, ply)) await this.readCloudPosition(gameId, ply, token);
        if (!isCurrent()) return;
        if (!previewAt(this.s, ply)?.evaluation.lines.length) {
          this.host.goto(ply);
          return;
        }
      }
      if (isCurrent()) this.host.toast(tr('reviewAction.everyPositionEvaluated'));
    } finally {
      if (run === this.coverageRun) this.store.set({ checkingCoverage: false });
    }
  }

  showPreviewLine(): void {
    const preview = visiblePreview(this.s);
    const pv = preview?.evaluation.lines[0]?.pv;
    if (!preview || !pv?.length) return;
    this.host.stopAutoplay();
    const variation = this.host.buildVariation('preview', preview.evaluation.fen, pv, preview.label, [], []);
    if (variation) this.host.setVariation(variation, false);
    else this.host.toast(tr('reviewAction.continuationUnavailable'));
  }

  stepPreviewLine(delta: number): void {
    const variation = this.s.variation;
    if (variation?.kind !== 'preview') return;
    const idx = clampPly(variation.idx + delta, variation.ucis.length);
    this.store.set({ variation: { ...variation, idx } });
  }

  closePreviewLine(): void {
    if (this.s.variation?.kind === 'preview') this.host.setVariation(null);
  }

  startGuess(): void {
    const bundle = this.s.bundle;
    if (!bundle || hasEngineAnalysis(bundle) || !new Chess(fenAtPly(this.s, this.s.ply)).moves().length) return;
    this.host.stopAll();
    this.store.set({ ...this.host.clearTransient(), guess: { uci: null, after: null } });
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
    const token = this.host.loadToken();
    this.store.set({ searchingPosition: true });
    try {
      const evaluation = await analyse.call(this.source, move?.chess.fen() ?? root, BRANCH_DEPTH);
      if (token !== this.host.loadToken() || !this.host.isActive()) return;
      if (!afterGuess) {
        this.store.set({ positionPreviews: { ...this.s.positionPreviews, [ply]: evaluation } });
      } else if (guess && guess === this.s.guess) {
        this.store.set({ guess: { ...guess, after: evaluation } });
      }
    } catch (e) {
      if (this.host.isActive() && token === this.host.loadToken() && this.s.ply === ply) this.host.toast(tr('reviewAction.couldNotAnalysePosition', { error: localizeError(e) }));
    } finally {
      if (this.host.isActive() && token === this.host.loadToken()) this.store.set({ searchingPosition: false });
    }
  }

  requestReviewSeed(id: string, token: number): void {
    const getSeed = this.source.getReviewSeed;
    if (typeof getSeed !== 'function' || !this.host.isActive() || !id) return;
    if (token !== this.host.loadToken() || this.s.gameId !== id) return;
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
    if (!this.host.isActive() || token !== this.host.loadToken() || this.s.gameId !== id) return;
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
    this.requestReviewSeed(ev.game_id, this.host.loadToken());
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

  isPlySeeded(ply: number): boolean {
    if (ply <= 0) return !!previewAt(this.s, 0);
    return !!cloudGradeAt(this.s, ply);
  }

  clearFocusTimer(): void {
    if (this.focusTimer != null) globalThis.clearTimeout(this.focusTimer);
    this.focusTimer = null;
  }

  scheduleFocusPrioritise(ply: number): void {
    if (typeof this.source.prioritiseAnalysis !== 'function') return;
    const gameId = this.s.gameId;
    if (!gameId || !this.isPass0Active(gameId)) return;
    const token = this.host.loadToken();
    if (this.lastFocusSent?.token === token && this.lastFocusSent.gameId === gameId && this.lastFocusSent.ply === ply) {
      return;
    }
    this.clearFocusTimer();
    this.focusTimer = globalThis.setTimeout(() => {
      this.focusTimer = null;
      if (!this.host.isActive() || token !== this.host.loadToken() || this.s.gameId !== gameId) return;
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
  maybeGradeCloudOpening(): void {
    const { bundle, gameId, settings } = this.s;
    const token = this.host.loadToken();
    if (this.cloudSweep === token || !settings.cloud_evals || !bundle || hasEngineAnalysis(bundle)) return;
    if (this.isDesktopPass0Active(gameId)) return;
    void this.gradeCloudOpening(gameId, token);
  }

  async gradeCloudOpening(id: string, token: number): Promise<void> {
    const isCurrent = () =>
      !!this.host.isActive() && token === this.host.loadToken() && this.s.gameId === id &&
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
      const local = makeBranchFeedback(input);
      if (!local.analysis) continue;
      const think = move.think_ms ?? null;
      this.store.set({
        cloudGrades: { ...this.s.cloudGrades, [ply]: { analysis: { ...local.analysis, think_ms: think }, note: local.note, confirmed: false } },
      });
      const grade = this.source.gradeBranchMove;
      if (!grade) continue;
      try {
        const result = await grade.call(this.source, input);
        if (!isCurrent()) return;
        if (this.s.cloudGrades[ply]?.confirmed) continue;
        const analysis = { ...result.analysis, ply, color: local.analysis.color, san: move.san, uci: move.uci, think_ms: result.analysis.think_ms ?? think };
        this.store.set({ cloudGrades: { ...this.s.cloudGrades, [ply]: { analysis, note: result.note, confirmed: true } } });
      } catch {
        // Keep the provisional grade; the first local pass replaces it anyway.
      }
    }
  }

  /** The notes on the opening the cloud covers, again, from the evaluations already here. */
  async regradeCloudOpening(id: string): Promise<void> {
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
}
