import { Chess } from 'chess.js';
import type { AppSource } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import { readReviewBookmarks, writeReviewBookmarks, type NamedBranch, type ReviewBookmark } from '../data/reviewBookmarks';
import type { Arrow, Color, PositionEvaluation, Span, VisualButton } from '../data/types';
import { makeBranchFeedback, positionEvaluationAfterLine, positionEvaluationAt, type BranchFeedback } from '../logic/branch';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { clampPly } from '../logic/nav';
import { evaluateRetry } from '../logic/retry';
import { recordSpoilerChoice } from '../logic/spoilerFree';
import { flattenBranchPath } from '../logic/variationTree';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { canRetry, effectivePlyAnalysis, effectivePlyPosition, fenAtPly, totalPlies } from './selectors';
import type { AppState, ExploreState, Store, Variation } from './store';

const VARIATION_MS = 850;
const BRANCH_DEPTH = 10;

const t = (text: string): Span => ({ kind: 'text', text });

export interface ExploreActionsHost {
  readonly store: Store;
  readonly source: AppSource;
  loadToken(): number;
  stopAutoplay(): void;
  stopAll(): void;
  cancelPendingNavigation(): void;
  clearTransient(): Partial<AppState>;
  noteExaminedVariation(ply: number, variationId: string): void;
  toast(msg: string): void;
}

/** Coach variations, retry drills, explore branches, saved variation trees, and spoiler-free replay. */
export class ExploreActions {
  private variationTimer: number | null = null;
  private branchGeneration = 0;
  private branchInFlight = false;
  private branchQueued: { fen: string; generation: number } | null = null;
  private branchCache = new Map<string, PositionEvaluation>();

  constructor(private readonly host: ExploreActionsHost) {}

  private get store(): Store {
    return this.host.store;
  }

  private get source(): AppSource {
    return this.host.source;
  }

  private get s(): AppState {
    return this.host.store.state;
  }

  branchEval(fen: string): PositionEvaluation | null {
    return this.branchCache.get(fen) ?? null;
  }

  clearVariationTimer(): void {
    if (this.variationTimer != null) window.clearInterval(this.variationTimer);
    this.variationTimer = null;
  }

  cancelBranchAnalysis(): void {
    this.branchGeneration++;
    this.branchQueued = null;
  }

  /* ---------------------------------------------------------- coach variations */

  setVariation(v: Variation | null, animate = true): void {
    this.host.cancelPendingNavigation();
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

  buildVariation(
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
      this.host.toast(tr('reviewAction.noContinuation'));
      return;
    }
    const ucis = line.pv.slice(0, 6);
    const note: Span[] = [t(tr('reviewAction.likelyContinuation'))];
    line.pv_san.slice(0, 6).forEach((san, i) => {
      note.push({ kind: 'move', san, uci: line.pv[i] ?? '' }, t(' '));
    });
    const v = this.buildVariation('show', pos.fen_after, ucis, tr('reviewAction.continuation'), note, []);
    this.setVariation(v);
    if (v) this.host.noteExaminedVariation(this.s.ply, 'show');
  }

  best(): void {
    const p = effectivePlyAnalysis(this.s);
    const pos = effectivePlyPosition(this.s);
    if (!p || !pos || !p.best_uci) return;
    if (p.best_uci === p.uci) {
      this.host.toast(tr('reviewAction.playedBestMove'));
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
    if (v) this.host.noteExaminedVariation(this.s.ply, 'best');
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
    if (v) this.host.noteExaminedVariation(this.s.ply, `visual:${button.label}`);
  }

  /* -------------------------------------------------------------------- retry */

  /** Enter a summary drill without briefly rendering or speaking the solution. */
  practiceMove(ply: number): void {
    const target = { ...this.s, ply };
    if (!canRetry(target) || !effectivePlyPosition(target)) return;
    this.host.stopAutoplay();
    this.host.cancelPendingNavigation();
    this.store.set({
      ...this.host.clearTransient(),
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
      this.host.toast(tr('reviewAction.retryEligibleOnly'));
      return;
    }
    this.host.cancelPendingNavigation();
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
    this.host.cancelPendingNavigation();
    this.cancelBranchAnalysis();
    this.clearVariationTimer();
    this.host.stopAutoplay();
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
    this.host.noteExaminedVariation(this.s.ply, 'explore');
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
      },
    };
  }

  exploreMove(uci: string): void {
    this.host.cancelPendingNavigation();
    if (!this.s.explore) this.startExplore();
    const ex = this.s.explore;
    if (!ex) return;
    const r = playUci(ex.fen, uci);
    if (!r) return;
    this.cancelBranchAnalysis();
    const fenBefore = ex.fen;
    const lastMove: [string, string] = [uci.slice(0, 2), uci.slice(2, 4)];
    const fen = r.chess.fen();
    const mainline = this.mainlineBranch(ex, uci);
    const cachedLine = ex.evaluation?.lines.find((line) => line.uci.toLowerCase() === uci.toLowerCase());
    const evaluation = mainline?.evaluation
      ?? (cachedLine && ex.evaluation ? positionEvaluationAfterLine(fen, cachedLine, ex.evaluation.depth) : null)
      ?? this.branchCache.get(fen)
      ?? (this.s.bundle ? positionEvaluationAt(this.s.bundle, fen) : null);
    const feedback: BranchFeedback = mainline?.feedback ?? (evaluation
      ? makeBranchFeedback({
          game: this.s.bundle!.game,
          ply: ex.from + ex.history.length,
          uci,
          san: r.move.san,
          fenBefore,
          before: ex.evaluation,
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
    const history = [...ex.history, { fen, lastMove, evaluation: evaluation ?? null, feedback }];
    this.store.set({
      promotion: null,
      explore: { ...ex, fen, lastMove, history, evaluation: evaluation ?? null, feedback },
    });
    if (evaluation) this.branchCache.set(fen, evaluation);
    else this.queueBranchAnalysis(fen);
    // A cached or mainline evaluation gets provisional feedback immediately; the backend then
    // replaces it with the exact mainline grade (brilliants included).
    if (evaluation && !mainline) {
      void this.refineBranchFeedback(fen, uci, r.move.san, fenBefore, ex.evaluation, evaluation, ex.from + ex.history.length);
    }
  }

  exploreUndo(): void {
    const ex = this.s.explore;
    if (!ex || ex.history.length <= 1) return;
    this.cancelBranchAnalysis();
    const history = ex.history.slice(0, -1);
    const top = history[history.length - 1]!;
    this.store.set({
      explore: {
        ...ex,
        history,
        fen: top.fen,
        lastMove: top.lastMove,
        evaluation: top.evaluation,
        feedback: top.feedback,
      },
    });
  }

  exitExplore(): void {
    this.cancelBranchAnalysis();
    this.store.set({ explore: null, promotion: null });
  }

  /** One request in flight and only the latest FEN queued: branch play cannot create an engine backlog. */
  private queueBranchAnalysis(fen: string): void {
    this.branchQueued = { fen, generation: this.branchGeneration };
    void this.pumpBranchAnalysis();
  }

  private async pumpBranchAnalysis(): Promise<void> {
    if (this.branchInFlight) return;
    const job = this.branchQueued;
    if (!job) return;
    this.branchQueued = null;
    this.branchInFlight = true;
    try {
      const analyse = this.source.analysePosition;
      if (!analyse) throw new Error(tr('reviewAction.noBackendPositionAnalysis'));
      const evaluation = await analyse.call(this.source, job.fen, BRANCH_DEPTH);
      this.branchCache.set(job.fen, evaluation);
      if (job.generation === this.branchGeneration) this.completeBranchAnalysis(job.fen, evaluation);
    } catch (e) {
      if (job.generation === this.branchGeneration) this.failBranchAnalysis(job.fen, localizeError(e));
    } finally {
      this.branchInFlight = false;
      if (this.branchQueued) void this.pumpBranchAnalysis();
    }
  }

  private completeBranchAnalysis(fen: string, evaluation: PositionEvaluation): void {
    const ex = this.s.explore;
    const last = ex?.history.at(-1);
    const previous = ex?.history.at(-2);
    if (!ex || !last || ex.fen !== fen || last.fen !== fen || !last.feedback || !this.s.bundle) return;
    const feedback = makeBranchFeedback({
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

  /** Replace provisional branch feedback with the backend's mainline grade, if available. */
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
    const token = this.host.loadToken();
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
      if (token !== this.host.loadToken() || !ex || ex.fen !== fen || !last?.feedback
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
      };
      this.store.set({
        explore: { ...ex, feedback, history: [...ex.history.slice(0, -1), { ...last, feedback }] },
      });
    } catch {
      // Keep the provisional local grade when the backend cannot grade this branch.
    }
  }

  private failBranchAnalysis(fen: string, message: string): void {
    const ex = this.s.explore;
    const last = ex?.history.at(-1);
    if (!ex || !last?.feedback || ex.fen !== fen || last.fen !== fen) return;
    const feedback: BranchFeedback = {
      ...last.feedback,
      status: 'unavailable',
      message: tr('reviewAction.branchUnavailable', { error: message }),
    };
    this.store.set({
      explore: { ...ex, feedback, history: [...ex.history.slice(0, -1), { ...last, feedback }] },
    });
  }

  /** Read the notes on the explored moves again. Their positions have been searched already. */
  async regradeExplored(): Promise<void> {
    const start = this.s.explore;
    const game = this.s.bundle?.game;
    const grade = this.source.gradeBranchMove?.bind(this.source);
    if (!start || !game || !grade) return;
    for (const [i, step] of start.history.entries()) {
      const { feedback, evaluation } = step;
      if (!i || !evaluation || feedback?.status !== 'ready') continue;
      const { uci, san, fenBefore } = feedback;
      const note = await grade({ game, ply: start.from + i, uci, san, fenBefore, before: start.history[i - 1]!.evaluation, after: evaluation })
        .then((result) => result.note, () => feedback.note && { ...feedback.note, why: [], better: [] });
      const ex = this.s.explore;
      // The reader may have gone on or back in the meantime.
      if (!ex || ex.history[i] !== step) return;
      const told = { ...step, feedback: { ...feedback, note } };
      this.store.set({
        explore: { ...ex, ...(ex.feedback === feedback ? { feedback: told.feedback } : {}), history: ex.history.map((h) => (h === step ? told : h)) },
      });
    }
  }

  /* ------------------------------------------------------- spoiler-free mode */

  startSpoilerFree(side?: Color | 'both'): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    this.host.cancelPendingNavigation();
    this.host.stopAll();
    const defaultSide = side ?? bundle.game.user_color ?? 'both';
    this.store.set({
      ...this.host.clearTransient(),
      screen: 'review',
      ply: 0,
      filter: null,
      guide: null,
      deeperOpen: this.s.deeperPinned,
      spoilerFree: { side: defaultSide, revealed: false, choices: {} },
    });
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
  }

  exitSpoilerFree(): void {
    if (this.s.spoilerFree) this.store.set({ spoilerFree: null, promotion: null });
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
    this.host.cancelPendingNavigation();
    this.host.stopAll();
    this.store.set({ ...this.host.clearTransient(), screen: 'review', ply: clampPly(bookmark.ply, totalPlies(this.s)) });
    this.replayUcisInExplore(bookmark.ply, branch.rootFen, path.map((n) => n.uci));
  }

  replayUcisInExplore(fromPly: number, rootFen: string, ucis: readonly string[]): void {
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
}
