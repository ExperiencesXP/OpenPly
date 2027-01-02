import { t as tr } from '../i18n';
import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import type { DrawShape } from '@lichess-org/chessground/draw';
import { Chess } from 'chess.js';
import { legalDests } from '../data/chessutil';
import type { Color } from '../data/types';
import { needsPromotion } from '../logic/retry';
import { bindPromotionDialog } from './dialogFocus';
import type { BoardModel } from '../state/boardModel';
import { fitBoard, type BoardFit } from './boardFit';
import { BadgeLayer } from './boardBadge';
import { BoardOverlay } from './boardOverlay';
import { BoardSounds } from '../logic/sounds';
import { boardAnimation } from './motion';

/** The analysis board's Chessground: free legal play for both sides, arrows and a promotion picker. */
export class AnalysisBoard {
  private cg: Api;
  private overlay: BoardOverlay;
  private readonly badges = new BadgeLayer();
  private sounds: BoardSounds;
  private fit: BoardFit;
  private fen = '';
  private pending: { from: string; to: string; color: 'w' | 'b' } | null = null;
  private promoEl: HTMLElement;
  private promoDialog: { focus(): void; restore(): void };

  constructor(
    private readonly root: HTMLElement,
    private readonly onMove: (uci: string) => void,
  ) {
    root.innerHTML = '<div class="ab-cg"></div><div class="puzzle-promo"></div>';
    this.promoEl = root.querySelector('.puzzle-promo') as HTMLElement;
    const host = root.querySelector('.ab-cg') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      events: { insert: ({ container }) => container.appendChild(this.badges.el) },
      animation: boardAnimation(180),
      highlight: { lastMove: false, check: true },
      movable: { free: false, showDests: true, rookCastle: false, events: { after: (from, to) => this.userMove(from, to) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
    });
    this.overlay = new BoardOverlay(host);
    this.sounds = new BoardSounds(host);
    this.fit = fitBoard(this.cg, root);
    this.promoDialog = bindPromotionDialog(this.promoEl, () => {
      if (!this.pending) return;
      this.pending = null;
      this.promoEl.innerHTML = '';
      this.set(this.fen, this.orientation, this.lastMove);
      this.promoDialog.restore();
    });
    this.promoEl.addEventListener('click', (event) => {
      const piece = (event.target as HTMLElement).closest<HTMLElement>('[data-promo]')?.dataset['promo'];
      const pending = this.pending;
      this.pending = null;
      this.promoEl.innerHTML = '';
      if (pending && piece) this.onMove(`${pending.from}${pending.to}${piece}`);
      else this.set(this.fen, this.orientation, this.lastMove);
      this.promoDialog.restore();
    });
  }

  private orientation: Color = 'w';
  private lastMove: [string, string] | null = null;

  private userMove(from: string, to: string): void {
    const piece = new Chess(this.fen).get(from as never);
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, to)) {
      this.pending = { from, to, color: piece.color };
      const color = piece.color === 'w' ? 'white' : 'black';
      const option = (p: 'q' | 'n' | 'b' | 'r', name: string) =>
        `<button data-promo="${p}" aria-label="${tr(`boardView.promotion.${p}`)}"><span class="cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
      this.promoEl.innerHTML = `<div class="puzzle-promo-scrim"><div class="puzzle-promo-card" role="dialog" aria-modal="true" aria-label="${tr('boardView.promotion.choose')}">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
      this.promoDialog.focus();
      return;
    }
    this.sounds.userMove(`${from}${to}`);
    this.onMove(`${from}${to}`);
  }

  set(fen: string, orientation: Color, lastMove: [string, string] | null): void {
    const changed = fen !== this.fen;
    this.fen = fen;
    this.orientation = orientation;
    this.lastMove = lastMove;
    let chess: Chess | null = null;
    try {
      chess = new Chess(fen);
    } catch {
      chess = null;
    }
    const turn = chess?.turn() === 'b' ? 'black' : 'white';
    this.cg.set({
      fen,
      orientation: orientation === 'b' ? 'black' : 'white',
      turnColor: turn,
      lastMove: (lastMove ?? undefined) as never,
      check: chess?.inCheck() ? turn : false,
      movable: { color: chess ? turn : undefined, dests: (chess ? legalDests(chess) : new Map()) as never },
    });
    if (changed) this.overlay.clearUserShapes();
    this.overlay.setOrientation(orientation);
    this.overlay.setLastMove(lastMove);
    this.sounds.show(fen, lastMove);
  }

  /** Engine arrows: the best move in green, the next candidate as a secondary line. */
  arrows(ucis: readonly string[]): void {
    const brushes = ['green', 'blue'];
    const shapes: DrawShape[] = ucis.slice(0, 2).filter((u) => u.length >= 4).map((u, i) => ({
      orig: u.slice(0, 2) as never,
      dest: u.slice(2, 4) as never,
      brush: brushes[i] ?? 'blue',
      ...(i ? { modifiers: { lineWidth: 6 } } : {}),
    }));
    this.overlay.setAutoShapes(shapes);
  }

  /** The grade on the moved piece, or none. */
  badge(badge: BoardModel['badge']): void {
    this.badges.show(badge, this.orientation, this.fen);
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
