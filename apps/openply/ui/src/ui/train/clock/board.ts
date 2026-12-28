import { t as tr } from '../../../i18n';
import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { Chess } from 'chess.js';
import { legalDests } from '../../../data/chessutil';
import type { Color } from '../../../data/types';
import { needsPromotion } from '../../../logic/retry';
import { bindPromotionDialog } from '../../dialogFocus';
import { fitBoard, type BoardFit } from '../../boardFit';
import { BoardOverlay } from '../../boardOverlay';
import { BoardSounds } from '../../../logic/sounds';
import { boardAnimation } from '../../motion';

export interface ClockBoardArrow {
  orig: string;
  dest: string;
  brush: 'green' | 'blue' | 'red' | 'yellow';
}

export interface ClockBoardState {
  fen: string;
  orientation: Color;
  interactive: boolean;
  lastMove: string | null;
  arrows?: ClockBoardArrow[];
}

/**
 * Interactive Chessground board for the Clock-management trainer.
 * Allows selecting a candidate move (with promotion chooser) while keeping the starting
 * position visually clear, and renders comparison arrows after scoring.
 */
export class ClockBoard {
  private readonly cg: Api;
  private readonly overlay: BoardOverlay;
  private readonly sounds: BoardSounds;
  private readonly fit: BoardFit;
  private fen = new Chess().fen();
  private lastFen = '';
  private pendingPromotion: { orig: string; dest: string; color: Color } | null = null;
  private readonly promoDialog: { focus(): void; restore(): void };

  constructor(
    private readonly root: HTMLElement,
    private readonly onSelectMove: (uci: string) => void,
  ) {
    root.innerHTML = '<div class="cg-host"></div><div class="promo-layer"></div>';
    const host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      coordinatesOnSquares: false,
      viewOnly: false,
      animation: boardAnimation(180),
      highlight: { lastMove: false, check: true },
      movable: {
        free: false,
        rookCastle: false,
        showDests: true,
        events: { after: (orig, dest) => this.handleMove(orig, dest) },
      },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
    });
    this.overlay = new BoardOverlay(host);
    this.sounds = new BoardSounds(host);
    this.fit = fitBoard(this.cg, root);
    const promoLayer = root.querySelector<HTMLElement>('.promo-layer') as HTMLElement;
    this.promoDialog = bindPromotionDialog(promoLayer, () => {
      if (!this.pendingPromotion) return;
      this.pendingPromotion = null;
      this.paintPromotion();
      this.cg.set({ fen: this.fen });
      this.promoDialog.restore();
    });
    promoLayer.addEventListener('click', (event) => this.choosePromotion(event));
  }

  private handleMove(orig: string, dest: string): void {
    const chess = new Chess(this.fen);
    const piece = chess.get(orig as never);
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, dest)) {
      this.pendingPromotion = { orig, dest, color: piece.color };
      this.paintPromotion();
      return;
    }
    this.sounds.userMove(`${orig}${dest}`);
    this.onSelectMove(`${orig}${dest}`);
  }

  private paintPromotion(): void {
    const layer = this.root.querySelector<HTMLElement>('.promo-layer') as HTMLElement;
    const pending = this.pendingPromotion;
    if (!pending) {
      layer.innerHTML = '';
      return;
    }
    const color = pending.color === 'w' ? 'white' : 'black';
    const option = (piece: 'q' | 'r' | 'b' | 'n', name: string) =>
      `<button class="promo-opt" data-clock-promo="${piece}" aria-label="${tr(`training.promotion.${piece}`)}"><span class="promo-piece cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    layer.innerHTML = `<div class="promo-scrim"><div class="promo-card" role="dialog" aria-modal="true" aria-label="${tr('training.promotion.choose')}">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
    this.promoDialog.focus();
  }

  private choosePromotion(event: Event): void {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-clock-promo]');
    if (!this.pendingPromotion) return;
    if (!button) {
      if ((event.target as HTMLElement).closest('.promo-scrim')) {
        this.pendingPromotion = null;
        this.paintPromotion();
        this.cg.set({ fen: this.fen });
        this.promoDialog.restore();
      }
      return;
    }
    const { orig, dest } = this.pendingPromotion;
    this.pendingPromotion = null;
    this.paintPromotion();
    this.promoDialog.restore();
    this.onSelectMove(`${orig}${dest}${button.dataset['clockPromo']}`);
  }

  update(state: ClockBoardState): void {
    this.fen = state.fen;
    const orientation = state.orientation === 'w' ? 'white' : 'black';
    const turn = state.fen.split(' ')[1] === 'b' ? 'black' : 'white';
    let chess: Chess | undefined;
    try {
      chess = new Chess(state.fen);
    } catch (error) {
      if (state.interactive) throw error;
    }
    const dests = state.interactive && chess ? legalDests(chess) : new Map();

    this.cg.set({
      fen: state.fen,
      orientation,
      turnColor: turn,
      lastMove: state.lastMove ? ([state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] as never) : undefined,
      check: chess?.inCheck() ? turn : false,
      draggable: { enabled: state.interactive, showGhost: true },
      selectable: { enabled: state.interactive },
      movable: {
        free: false,
        color: state.interactive ? turn : undefined,
        dests: dests as never,
        showDests: true,
        rookCastle: false,
      },
      drawable: { enabled: false, visible: false, autoShapes: [] },
    });

    if (state.fen !== this.lastFen) {
      this.lastFen = state.fen;
      this.overlay.clearUserShapes();
    }
    this.overlay.setOrientation(state.orientation);
    this.overlay.setLastMove(state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
    this.sounds.show(state.fen, state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
    this.overlay.setAutoShapes(
      (state.arrows ?? []).map((arrow) => ({
        orig: arrow.orig as never,
        dest: arrow.dest as never,
        brush: arrow.brush,
      })),
    );
  }

  redraw(): void {
    this.fit.redraw();
  }

  dispose(): void {
    this.fit.dispose();
    this.overlay.destroy();
    this.cg.destroy();
    this.root.innerHTML = '';
  }
}
