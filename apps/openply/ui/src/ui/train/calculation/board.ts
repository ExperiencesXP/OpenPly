import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { Chess, type Square } from 'chess.js';
import { t as tr } from '../../../i18n';
import { legalDests } from '../../../data/chessutil';
import type { Color } from '../../../data/types';
import { needsPromotion } from '../../../logic/retry';
import { BoardSounds } from '../../../logic/sounds';
import { bindPromotionDialog } from '../../dialogFocus';
import { fitBoard, type BoardFit } from '../../boardFit';
import { BoardOverlay } from '../../boardOverlay';
import { boardAnimation } from '../../motion';
import { premoveBadgeShapes, premoveHighlights, type QueuedPremove } from './premove';

export interface CalculationBoardArrow {
  orig: string;
  dest: string;
  brush: 'green' | 'blue' | 'red' | 'yellow';
}

export interface CalculationBoardState {
  fen: string;
  orientation: Color;
  /** Strictly view-only during calculation; replay steps also render non-movably via controls. */
  locked: boolean;
  lastMove?: string | null;
  arrows?: CalculationBoardArrow[];
}

export interface CalculationPremoveState {
  /** The real locked starting position of the drill. */
  startFen: string;
  /** The planned position after applying all legal queued premoves. */
  plannedFen: string;
  orientation: Color;
  /** False while scoring is running. */
  active: boolean;
  premoves: readonly QueuedPremove[];
  /** True while the user peeks at the original locked position without losing the plan. */
  peeking: boolean;
}

export interface CalculationBoardOptions {
  premove?: boolean;
  onPremove?: (uci: string) => void;
  onCancelPremoves?: () => void;
}

/**
 * Chessground wrapper for calculation drills.
 * - Standard mode: locked view-only board during calculation, then replay with comparison arrows.
 * - Premove mode: locked drill position where both sides can queue chess.com-style premoves with
 *   no move sounds, no last-move highlight, persistent premove marks/numbers via Chessground's own
 *   `highlight.custom` and `drawable.autoShapes`, promotion chooser, peek, and right-click cancel.
 */
export class CalculationBoard {
  private readonly cg: Api;
  private readonly overlay: BoardOverlay | null;
  private readonly sounds: BoardSounds | null;
  private readonly fit: BoardFit;
  private readonly premoveMode: boolean;
  private readonly onPremove?: (uci: string) => void;
  private readonly onCancelPremoves?: () => void;
  private readonly promoEl: HTMLElement | null;
  private readonly promoDialog: { focus(): void; restore(): void } | null;
  private readonly host: HTMLElement;
  private readonly listeners = new AbortController();
  private lastFen = '';
  private active = false;
  private peeking = false;
  private currentPlannedFen = '';
  private pendingPromotion: { from: string; to: string; color: 'w' | 'b' } | null = null;

  constructor(private readonly root: HTMLElement, options: CalculationBoardOptions = {}) {
    this.premoveMode = Boolean(options.premove);
    this.onPremove = options.onPremove;
    this.onCancelPremoves = options.onCancelPremoves;

    if (this.premoveMode) {
      root.innerHTML = '<div class="cg-host"></div><div class="puzzle-promo"></div>';
      this.host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
      this.promoEl = root.querySelector<HTMLElement>('.puzzle-promo') as HTMLElement;
      this.cg = Chessground(this.host, {
        coordinates: true,
        coordinatesOnSquares: false,
        viewOnly: false,
        animation: boardAnimation(180),
        highlight: { lastMove: false, check: true },
        movable: {
          free: false,
          color: undefined,
          dests: new Map(),
          rookCastle: false,
          showDests: true,
          events: { after: (from, to) => this.handleMove(from, to) },
        },
        premovable: { enabled: false },
        draggable: { enabled: true, showGhost: true },
        selectable: { enabled: true },
        drawable: { enabled: false, visible: true, autoShapes: [] },
        disableContextMenu: true,
      });
      this.overlay = null;
      this.sounds = null;
      this.fit = fitBoard(this.cg, root);

      this.promoDialog = bindPromotionDialog(this.promoEl, () => {
        if (!this.pendingPromotion) return;
        this.clearPromotion(true, true);
      });
      const signal = this.listeners.signal;
      this.promoEl.addEventListener('click', (event) => {
        const button = (event.target as HTMLElement).closest<HTMLElement>('[data-puzzle-promo]');
        const pending = this.pendingPromotion;
        const promotion = button?.dataset['puzzlePromo'];
        if (!pending || !promotion) {
          if (pending && (event.target as HTMLElement).closest('.puzzle-promo-scrim')) {
            this.clearPromotion(true, true);
          }
          return;
        }
        const focusInside = this.promoEl?.contains(document.activeElement) ?? false;
        this.pendingPromotion = null;
        this.promoEl!.innerHTML = '';
        if (focusInside) this.promoDialog!.restore();
        this.onPremove?.(`${pending.from}${pending.to}${promotion}`);
      }, { signal });

      // Right-click on the board cancels all premoves (chess.com behaviour); if the promotion
      // chooser is open, right-click cancels only that pending promotion so earlier premoves stay.
      this.root.addEventListener('contextmenu', (event) => {
        event.preventDefault();
      }, { signal });
      this.root.addEventListener('mousedown', (event) => {
        if (event.button !== 2) return;
        event.preventDefault();
        event.stopPropagation();
        if (this.pendingPromotion) {
          this.clearPromotion(true, true);
          return;
        }
        this.cg.cancelMove();
        if (this.active && !this.peeking) this.onCancelPremoves?.();
      }, { capture: true, signal });
    } else {
      root.innerHTML = '<div class="cg-host"></div>';
      this.host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
      this.promoEl = null;
      this.promoDialog = null;
      this.cg = Chessground(this.host, {
        coordinates: true,
        coordinatesOnSquares: false,
        viewOnly: true,
        animation: boardAnimation(200),
        highlight: { lastMove: false, check: true },
        movable: { free: false, color: undefined, dests: new Map(), showDests: false },
        premovable: { enabled: false },
        draggable: { enabled: false },
        selectable: { enabled: false },
        drawable: { enabled: false, visible: false, autoShapes: [] },
        disableContextMenu: true,
      });
      this.overlay = new BoardOverlay(this.host);
      this.sounds = new BoardSounds(this.host);
      this.fit = fitBoard(this.cg, root);
    }
  }

  hasPendingPromotion(): boolean {
    return this.pendingPromotion !== null;
  }

  private clearPromotion(restoreBoard: boolean, restoreFocus: boolean): void {
    const had = this.pendingPromotion !== null;
    const focusInside = this.promoEl?.contains(document.activeElement) ?? false;
    this.pendingPromotion = null;
    if (this.promoEl) this.promoEl.innerHTML = '';
    if (had) {
      if (restoreBoard) this.restorePlannedPosition();
      if (restoreFocus && focusInside) this.promoDialog?.restore();
    }
  }

  private restorePlannedPosition(): void {
    if (!this.currentPlannedFen) return;
    const chess = new Chess(this.currentPlannedFen);
    const turn = chess.turn() === 'w' ? 'white' : 'black';
    const interactive = this.active && !this.peeking;
    this.cg.cancelMove();
    this.cg.set({
      fen: this.currentPlannedFen,
      turnColor: turn,
      check: chess.inCheck() ? turn : false,
      movable: {
        free: false,
        color: interactive ? turn : undefined,
        dests: interactive ? legalDests(chess) : new Map(),
        rookCastle: false,
        showDests: true,
      },
    });
  }

  private handleMove(from: string, to: string): void {
    if (!this.active || this.peeking || this.pendingPromotion) return;
    let piece: ReturnType<Chess['get']>;
    try {
      piece = new Chess(this.currentPlannedFen).get(from as Square);
    } catch {
      return;
    }
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, to)) {
      this.pendingPromotion = { from, to, color: piece.color };
      this.renderPromotion();
      return;
    }
    this.onPremove?.(`${from}${to}`);
  }

  private renderPromotion(): void {
    const pending = this.pendingPromotion;
    if (!pending || !this.promoEl) return;
    const color = pending.color === 'w' ? 'white' : 'black';
    const option = (piece: 'q' | 'n' | 'r' | 'b', name: string) =>
      `<button type="button" data-puzzle-promo="${piece}" aria-label="${tr(`training.promotion.${piece}`)}"><span class="cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    this.promoEl.innerHTML = `<div class="puzzle-promo-scrim"><div class="puzzle-promo-card" role="dialog" aria-modal="true" aria-label="${tr('training.promotion.choose')}">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
    this.promoDialog?.focus();
  }

  update(state: CalculationBoardState): void {
    const orientation = state.orientation === 'w' ? 'white' : 'black';
    const turn = state.fen.split(' ')[1] === 'b' ? 'black' : 'white';
    const inCheck = (() => {
      try {
        return new Chess(state.fen).inCheck();
      } catch {
        return false;
      }
    })();

    this.cg.set({
      fen: state.fen,
      orientation,
      turnColor: turn,
      viewOnly: true,
      lastMove: state.lastMove ? ([state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] as never) : undefined,
      check: inCheck ? turn : false,
      draggable: { enabled: false },
      selectable: { enabled: false },
      movable: { free: false, color: undefined, dests: new Map(), showDests: false },
      drawable: { enabled: false, visible: false, autoShapes: [] },
    });

    if (state.fen !== this.lastFen) {
      this.lastFen = state.fen;
      if (this.overlay) this.overlay.clearUserShapes();
    }
    if (this.overlay) {
      this.overlay.setOrientation(state.orientation);
      this.overlay.setLastMove(state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
      this.overlay.setAutoShapes(
        (state.arrows ?? []).map((arrow) => ({
          orig: arrow.orig as never,
          dest: arrow.dest as never,
          brush: arrow.brush,
        })),
      );
    }
    if (this.sounds) {
      this.sounds.show(state.fen, state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
    }
    this.root.dataset['locked'] = state.locked ? 'true' : 'false';
    this.root.dataset['premove'] = 'false';
    this.root.dataset['peeking'] = 'false';
  }

  updatePremove(state: CalculationPremoveState): void {
    const peekChanged = state.peeking !== this.peeking;
    const fenChanged = state.plannedFen !== this.currentPlannedFen;
    this.active = state.active;
    this.peeking = state.peeking;
    this.currentPlannedFen = state.plannedFen;
    if (this.pendingPromotion && (fenChanged || !state.active || state.peeking)) {
      this.clearPromotion(false, false);
    }

    const shownFen = state.peeking ? state.startFen : state.plannedFen;
    const interactive = state.active && !state.peeking;
    const orientation = state.orientation === 'w' ? 'white' : 'black';
    const chess = new Chess(shownFen);
    const turn = chess.turn() === 'w' ? 'white' : 'black';

    if (!interactive || fenChanged || peekChanged) this.cg.cancelMove();

    this.cg.set({
      fen: shownFen,
      orientation,
      turnColor: turn,
      viewOnly: !interactive,
      check: chess.inCheck() ? turn : false,
      lastMove: undefined,
      animation: peekChanged ? { enabled: false, duration: 0 } : boardAnimation(180),
      movable: {
        free: false,
        color: interactive ? turn : undefined,
        dests: interactive ? legalDests(chess) : new Map(),
        rookCastle: false,
        showDests: true,
      },
      draggable: { enabled: interactive, showGhost: true },
      selectable: { enabled: interactive },
      highlight: {
        lastMove: false,
        check: true,
        custom: state.peeking ? new Map() : premoveHighlights(state.premoves),
      },
      drawable: {
        enabled: false,
        visible: true,
        autoShapes: state.peeking ? [] : premoveBadgeShapes(state.premoves),
      },
    });

    this.root.dataset['locked'] = 'true';
    this.root.dataset['premove'] = 'true';
    this.root.dataset['peeking'] = state.peeking ? 'true' : 'false';
  }

  redraw(): void {
    this.fit.redraw();
  }

  dispose(): void {
    this.listeners.abort();
    this.pendingPromotion = null;
    this.fit.dispose();
    this.overlay?.destroy();
    this.cg.destroy();
    this.root.innerHTML = '';
  }
}
