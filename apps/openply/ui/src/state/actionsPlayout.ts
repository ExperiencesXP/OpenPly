import { Chess } from 'chess.js';
import type { AppSource } from '../data/appTypes';
import type { NamedBranch, ReviewBookmark } from '../data/reviewBookmarks';
import type { Color } from '../data/types';
import { buildPlayoutComparison } from '../logic/playout';
import { PracticeSession } from '../logic/practice';
import { createBranchFromUcis } from '../logic/variationTree';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { activeFen, turnOf } from './selectors';
import type { AppState, Store } from './store';

/** FEN identity for "is this the same position", ignoring halfmove and move counters. */
function positionKey(fen: string): string {
  return fen.split(/\s+/).slice(0, 4).join(' ');
}

export interface PlayoutActionsHost {
  readonly store: Store;
  readonly source: AppSource;
  stopAll(): void;
  clearTransient(): Partial<AppState>;
  attachBranchToBookmark(ply: number, branch: NamedBranch): ReviewBookmark[];
  toast(msg: string): void;
}

/** Play out the current position against Stockfish and compare with the original game. */
export class PlayoutActions {
  private playoutSession: PracticeSession | null = null;
  private playoutToken = 0;

  constructor(private readonly host: PlayoutActionsHost) {}

  private get store(): Store {
    return this.host.store;
  }

  private get source(): AppSource {
    return this.host.source;
  }

  private get s(): AppState {
    return this.host.store.state;
  }

  cancelTransient(): void {
    this.playoutToken++;
    this.playoutSession = null;
  }

  async startPlayout(opts: { rating?: number | null; userColor?: Color } = {}): Promise<void> {
    const bundle = this.s.bundle;
    if (!bundle) return;
    const fromPly = this.s.explore ? this.s.explore.from : this.s.ply;
    const startFen = activeFen(this.s);
    const chess = new Chess(startFen);
    if (chess.isGameOver()) {
      this.host.toast(tr('reviewAction.gameAlreadyOver'));
      return;
    }
    this.host.stopAll();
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
      ...this.host.clearTransient(),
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
        playout: { ...this.s.playout, busy: false, feedback: tr('reviewAction.engineReplyUnavailable', { error: localizeError(e) }) },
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
        playout: { ...this.s.playout, busy: false, feedback: localizeError(e) },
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
      this.host.toast(tr('reviewAction.hintUnavailable', { error: localizeError(e) }));
    }
  }

  async finishPlayout(): Promise<void> {
    const session = this.playoutSession;
    const po = this.s.playout;
    const bundle = this.s.bundle;
    if (!session || !po || !bundle) return;
    if (session.moves.length === 0) {
      this.host.toast(tr('reviewAction.playAtLeastOneMove'));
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
    this.host.attachBranchToBookmark(po.fromPly, branch);
    this.host.toast(tr('reviewAction.savedBranchToast', { name: branch.name }));
    return true;
  }

  closePlayout(): void {
    this.playoutToken++;
    this.playoutSession = null;
    if (this.s.playout) this.store.set({ playout: null, promotion: null });
  }
}
