import { t as tr } from '../../../i18n';
import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import type { Config } from '@lichess-org/chessground/config';
import { Chess, type Square } from 'chess.js';
import { needsPromotion } from '../../../logic/retry';
import { legalDests } from '../../../data/chessutil';
import { moveSquares, type PlayedPuzzleMove, type PuzzleSolveState, type SolveFeedback } from '../../../logic/puzzles';
import { BadgeLayer } from '../../boardBadge';
import { bindPromotionDialog } from '../../dialogFocus';
import { fitBoard, type BoardFit } from '../../boardFit';
import { BoardOverlay } from '../../boardOverlay';
import { BoardSounds } from '../../../logic/sounds';
import { boardAnimation } from '../../motion';

export interface BoardPosition {
  fen: string;
  orientation: PuzzleSolveState['orientation'];
  active?: boolean;
  lastMove?: PuzzleSolveState['lastMove'];
  step?: PlayedPuzzleMove;
  hint?: PuzzleSolveState['hint'];
  expected?: string;
  feedback?: SolveFeedback;
}

/** Chessground shows either a playable position or a frozen move from the line. */
export class PuzzleBoard {
  private cg: Api;
  private overlay: BoardOverlay;
  private sounds: BoardSounds;
  private fit: BoardFit;
  private badge = new BadgeLayer();
  private active = false;
  private currentFen = '';
  private pendingPromotion: { from: string; to: string; color: 'w' | 'b' } | null = null;
  private promoEl: HTMLElement;
  private promoDialog: { focus(): void; restore(): void };

  constructor(
    private readonly root: HTMLElement,
    private readonly onMove: (uci: string) => void,
    private readonly showClass: () => boolean,
  ) {
    root.innerHTML = '<div class="puzzle-cg"></div><div class="puzzle-promo"></div>';
    this.promoEl = root.querySelector('.puzzle-promo') as HTMLElement;
    const host = root.querySelector('.puzzle-cg') as HTMLElement;
    this.cg = Chessground(host, {
      events: { insert: ({ container }) => container.appendChild(this.badge.el) },
      coordinates: true,
      coordinatesOnSquares: false,
      viewOnly: false,
      animation: boardAnimation(220),
      highlight: { lastMove: false, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (from, to) => this.userMove(from, to) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
    });
    this.overlay = new BoardOverlay(host);
    this.sounds = new BoardSounds(host);
    this.fit = fitBoard(this.cg, root);
    this.promoDialog = bindPromotionDialog(this.promoEl, () => {
      if (!this.pendingPromotion) return;
      this.pendingPromotion = null;
      this.promoEl.innerHTML = '';
      this.cg.set({ fen: this.currentFen });
      this.promoDialog.restore();
    });
    this.promoEl.addEventListener('click', (event) => {
      const button = (event.target as HTMLElement).closest<HTMLElement>('[data-puzzle-promo]');
      const pending = this.pendingPromotion;
      const promotion = button?.dataset['puzzlePromo'];
      if (!pending || !promotion) {
        if (pending && (event.target as HTMLElement).closest('.puzzle-promo-scrim')) {
          this.pendingPromotion = null;
          this.promoEl.innerHTML = '';
          this.cg.set({ fen: this.currentFen });
          this.promoDialog.restore();
        }
        return;
      }
      this.pendingPromotion = null;
      this.promoEl.innerHTML = '';
      this.promoDialog.restore();
      this.onMove(`${pending.from}${pending.to}${promotion}`);
    });
  }

  private userMove(from: string, to: string): void {
    if (!this.active || this.pendingPromotion) return;
    const board = new Chess(this.currentFen);
    const piece = board.get(from as Square);
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, to)) {
      this.pendingPromotion = { from, to, color: piece.color };
      this.renderPromotion();
      return;
    }
    this.sounds.userMove(`${from}${to}`);
    this.onMove(`${from}${to}`);
  }

  private renderPromotion(): void {
    const pending = this.pendingPromotion;
    if (!pending) return;
    const color = pending.color === 'w' ? 'white' : 'black';
    const option = (piece: 'q' | 'n' | 'r' | 'b', name: string) =>
      `<button data-puzzle-promo="${piece}" aria-label="${tr(`training.promotion.${piece}`)}"><span class="cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    this.promoEl.innerHTML = `<div class="puzzle-promo-scrim"><div class="puzzle-promo-card" role="dialog" aria-modal="true" aria-label="${tr('training.promotion.choose')}">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
    this.promoDialog.focus();
  }

  update(state: PuzzleSolveState, locked: boolean, ply: number): void {
    const active = !locked && state.status === 'active';
    const step = state.played[ply - 1];
    this.setPosition({
      fen: step?.after ?? state.startFen, orientation: state.orientation, active, step,
      lastMove: state.setupMove, hint: state.hint, expected: active ? state.solverMoves[state.index] : undefined,
      feedback: ply === state.played.length ? state.feedback : null,
    });
  }

  setPosition(position: BoardPosition): void {
    const { fen, orientation, active = false, step, expected, hint, feedback } = position;
    this.active = active;
    this.pendingPromotion = null;
    this.promoEl.innerHTML = '';
    const changed = fen !== this.currentFen;
    this.currentFen = fen;
    const board = new Chess(fen);
    const turn = board.turn() === 'w' ? 'white' : 'black';
    const lastMove = step ? moveSquares(step.uci) : position.lastMove;
    const hintSquare = hint === 'piece' ? expected?.slice(0, 2) : undefined;
    const hintMove = hint === 'move' ? expected : undefined;
    this.root.classList.toggle('is-correct', feedback === 'correct');
    this.root.classList.toggle('is-wrong', feedback === 'wrong');
    const badge = step?.cls && lastMove && this.showClass() ? { square: lastMove.to, cls: step.cls } : null;
    this.badge.show(badge, orientation === 'white' ? 'w' : 'b', fen);
    const config: Config = {
      fen,
      orientation,
      turnColor: turn,
      check: board.inCheck() ? turn : false,
      lastMove: lastMove ? [lastMove.from, lastMove.to] as never : undefined,
      movable: {
        free: false,
        color: active ? turn : undefined,
        dests: active ? legalDests(board) : new Map(),
        rookCastle: false,
        showDests: true,
      },
      draggable: { enabled: active, showGhost: true },
      selectable: { enabled: active },
      highlight: {
        lastMove: false,
        check: true,
        custom: new Map(hintSquare ? [[hintSquare, 'hint']] : []) as never,
      },
      drawable: {
        enabled: false,
        visible: false,
        autoShapes: [],
      },
    };
    if (!active || changed) this.cg.cancelMove();
    this.cg.set(config);
    if (changed) this.overlay.clearUserShapes();
    this.overlay.setOrientation(orientation === 'black' ? 'b' : 'w');
    this.overlay.setLastMove(lastMove ? [lastMove.from, lastMove.to] : null);
    this.sounds.show(fen, lastMove ? [lastMove.from, lastMove.to] : null);
    this.overlay.setAutoShapes(
      hintMove ? [{ orig: hintMove.slice(0, 2) as never, dest: hintMove.slice(2, 4) as never, brush: 'orange' }] : [],
    );
  }

  redraw(): void {
    this.fit.redraw();
  }

  destroy(): void {
    this.overlay.destroy();
    this.fit.dispose();
    this.cg.destroy();
    this.root.innerHTML = '';
  }
}
