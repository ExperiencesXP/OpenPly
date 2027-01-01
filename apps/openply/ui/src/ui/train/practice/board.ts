import { t as tr } from '../../../i18n';
import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { Chess } from 'chess.js';
import type { Color } from '../../../data/types';
import { needsPromotion } from '../../../logic/retry';
import { bindPromotionDialog } from '../../dialogFocus';
import { fitBoard, type BoardFit } from '../../boardFit';
import { BoardOverlay } from '../../boardOverlay';
import { BoardSounds } from '../../../logic/sounds';
import { boardAnimation } from '../../motion';
import { BadgeLayer } from '../../boardBadge';
import { trainGradesOn, type MoveBadge } from '../../../logic/trainGrades';

export interface PracticeBoardState {
  fen: string;
  orientation: Color;
  interactive: boolean;
  dests: Map<string, string[]>;
  lastMove: string | null;
  arrows?: { uci: string; brush: string }[];
  hintArrow: { orig: string; dest: string } | null;
  /** The piece a hint points at. */
  hintSquare?: string | null;
  /** The grade of a played move, shown on its piece while move grades are on. */
  badge?: MoveBadge | null;
}

/** The same interactive Chessground board contract as the review board, without review state coupling. */
export class PracticeBoard {
  private readonly cg: Api;
  private readonly overlay: BoardOverlay;
  private readonly sounds: BoardSounds;
  private readonly fit: BoardFit;
  private readonly badge = new BadgeLayer();
  private fen = new Chess().fen();
  private lastFen = '';
  private pendingPromotion: { orig: string; dest: string; color: Color } | null = null;
  private readonly promoDialog: { focus(): void; restore(): void };

  constructor(
    private readonly root: HTMLElement,
    private readonly onMove: (uci: string) => void,
  ) {
    root.innerHTML = '<div class="cg-host"></div><div class="promo-layer"></div>';
    const host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
    this.cg = Chessground(host, {
      events: { insert: ({ container }) => container.appendChild(this.badge.el) },
      coordinates: true,
      coordinatesOnSquares: false,
      viewOnly: false,
      animation: boardAnimation(190),
      highlight: { lastMove: false, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (orig, dest) => this.move(orig, dest) } },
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
    promoLayer.addEventListener('click', this.choosePromotion);
  }

  private move(orig: string, dest: string): void {
    const chess = new Chess(this.fen);
    const piece = chess.get(orig as never);
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, dest)) {
      this.pendingPromotion = { orig, dest, color: piece.color };
      this.paintPromotion();
      return;
    }
    this.sounds.userMove(`${orig}${dest}`);
    this.onMove(`${orig}${dest}`);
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
      `<button class="promo-opt" data-practice-promo="${piece}" aria-label="${tr(`training.promotion.${piece}`)}"><span class="promo-piece cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    layer.innerHTML = `<div class="promo-scrim"><div class="promo-card" role="dialog" aria-modal="true" aria-label="${tr('training.promotion.choose')}">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
    this.promoDialog.focus();
  }

  private choosePromotion = (event: Event): void => {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-practice-promo]');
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
    this.onMove(`${orig}${dest}${button.dataset['practicePromo']}`);
  };

  update(state: PracticeBoardState): void {
    this.fen = state.fen;
    const orientation = state.orientation === 'w' ? 'white' : 'black';
    const turn = state.fen.split(' ')[1] === 'b' ? 'black' : 'white';
    const movable = state.interactive ? turn : undefined;
    this.cg.set({
      fen: state.fen,
      orientation,
      turnColor: turn,
      lastMove: state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] as never : undefined,
      check: new Chess(state.fen).inCheck() ? turn : false,
      draggable: { enabled: state.interactive, showGhost: true },
      selectable: { enabled: state.interactive },
      movable: {
        free: false,
        color: movable,
        dests: state.dests as never,
        showDests: true,
        rookCastle: false,
      },
      highlight: {
        lastMove: false,
        check: true,
        custom: new Map(state.hintSquare ? [[state.hintSquare, 'hint']] : []) as never,
      },
      drawable: {
        enabled: false,
        visible: false,
        autoShapes: [],
      },
    });
    const badge = state.badge && trainGradesOn() ? { square: state.badge.uci.slice(2, 4), cls: state.badge.cls } : null;
    this.badge.show(badge, state.orientation, state.fen);
    if (state.fen !== this.lastFen) {
      this.lastFen = state.fen;
      this.overlay.clearUserShapes();
    }
    this.overlay.setOrientation(state.orientation);
    this.overlay.setLastMove(state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
    this.sounds.show(state.fen, state.lastMove ? [state.lastMove.slice(0, 2), state.lastMove.slice(2, 4)] : null);
    this.overlay.setAutoShapes(
      state.arrows?.map(({ uci, brush }) => ({ orig: uci.slice(0, 2) as never, dest: uci.slice(2, 4) as never, brush }))
        ?? (state.hintArrow ? [{ orig: state.hintArrow.orig as never, dest: state.hintArrow.dest as never, brush: 'green' }] : []),
    );
    this.root.classList.toggle('is-interactive', state.interactive);
  }

  redraw(): void {
    this.fit.redraw();
  }

  dispose(): void {
    this.root.querySelector('.promo-layer')?.removeEventListener('click', this.choosePromotion);
    this.overlay.destroy();
    this.fit.dispose();
    this.cg.destroy();
  }
}
