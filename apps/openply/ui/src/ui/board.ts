import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import type { Config } from '@lichess-org/chessground/config';
import { Chess } from 'chess.js';
import type { Controller } from '../state/actions';
import { boardModel, squarePercent, type BoardModel } from '../state/boardModel';
import type { AppState } from '../state/store';
import { needsPromotion } from '../logic/retry';
import { classBadge } from './icons';
import { BoardOverlay } from './boardOverlay';
import { boardAnimation } from './motion';

/** The board: Chessground plus redesigned arrows/marks overlay, class badge and promotion chooser. */
export class BoardView {
  private cg: Api;
  private overlay: BoardOverlay;
  private badgeEl: HTMLElement;
  private promoEl: HTMLElement;
  private lastKey = '';
  private lastPosKey = '';
  private lastPromoKey = '';
  private model: BoardModel | null = null;

  constructor(
    private readonly root: HTMLElement,
    private readonly ctl: Controller,
  ) {
    root.innerHTML = `<div class="cg-host"></div><div class="promo-layer"></div>`;
    const host = root.querySelector('.cg-host') as HTMLElement;
    this.badgeEl = document.createElement('div');
    this.badgeEl.className = 'badge-layer';
    this.badgeEl.setAttribute('aria-hidden', 'true');
    this.promoEl = root.querySelector('.promo-layer') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      coordinatesOnSquares: false,
      // Not viewOnly: Chessground binds its input handlers only when created interactive. The
      // board is made inert per state through `movable`, `draggable` and `selectable` instead.
      viewOnly: false,
      animation: boardAnimation(190),
      highlight: { lastMove: true, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (o, d) => this.onUserMove(o, d) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
      // Use the same pixel-rounded board box as Chessground's last-move squares.
      events: { insert: ({ container }) => container.appendChild(this.badgeEl) },
    });
    this.overlay = new BoardOverlay(host);
    // Chessground caches the board's pixel size: refresh it whenever the box changes.
    new ResizeObserver(() => this.redraw()).observe(root);
    this.promoEl.addEventListener('click', (e) => {
      const btn = (e.target as HTMLElement).closest<HTMLElement>('[data-promo]');
      if (btn) this.ctl.choosePromotion(btn.dataset['promo'] as 'q' | 'r' | 'b' | 'n');
      else if ((e.target as HTMLElement).closest('.promo-scrim')) this.ctl.cancelPromotion();
    });
  }

  /** Called by the layout code after the board box changes size. */
  redraw(): void {
    this.cg.state.dom.bounds.clear();
    this.cg.redrawAll();
  }

  private onUserMove(orig: string, dest: string): void {
    const m = this.model;
    if (!m) return;
    const chess = new Chess(this.currentFen());
    const piece = chess.get(orig as never);
    if (!piece) return;
    const context = m.mode === 'retry' || m.mode === 'guess' || m.mode === 'playout' || m.mode === 'spoiler' || m.mode === 'journal'
      ? m.mode
      : 'explore';
    if (needsPromotion(piece.type, piece.color, dest)) {
      this.ctl.requestPromotion(orig, dest, piece.color, context);
      return;
    }
    const uci = `${orig}${dest}`;
    if (context === 'retry') this.ctl.retryMove(uci);
    else if (context === 'guess') this.ctl.guessMove(uci);
    else if (context === 'playout') this.ctl.playoutMove(uci);
    else if (context === 'spoiler') this.ctl.spoilerMove(uci);
    else if (context === 'journal') this.ctl.journalPickMove(uci);
    else this.ctl.exploreMove(uci);
  }

  private currentFen(): string {
    return this.model?.fen ?? '';
  }

  update(s: AppState): void {
    const m = boardModel(s);
    this.model = m;
    const interactive = m.mode !== 'view';
    const col = (c: 'w' | 'b'): 'white' | 'black' => (c === 'w' ? 'white' : 'black');
    const config: Config = {
      fen: m.fen,
      orientation: col(m.orientation),
      lastMove: m.lastMove as never,
      check: m.check ? col(m.check) : false,
      draggable: { enabled: interactive, showGhost: true },
      selectable: { enabled: interactive },
      turnColor: col(m.fen.split(' ')[1] === 'b' ? 'b' : 'w'),
      movable: {
        free: false,
        color: m.movableColor ? col(m.movableColor) : undefined,
        dests: m.dests as never,
        showDests: true,
        rookCastle: false,
      },
      highlight: {
        lastMove: true,
        check: true,
        custom: new Map(m.hintSquare ? [[m.hintSquare, 'hint']] : []) as never,
      },
      drawable: { enabled: false, visible: false, autoShapes: [] },
    };
    this.cg.set(config);
    const posKey = `${m.fen}|${m.mode}|${s.ply}`;
    if (posKey !== this.lastPosKey) {
      this.lastPosKey = posKey;
      this.overlay.clearUserShapes();
    }
    this.overlay.setOrientation(m.orientation);
    this.overlay.setAutoShapes(m.shapes);
    if (m.resetKey !== this.lastKey) {
      this.lastKey = m.resetKey;
      this.cg.cancelMove();
    }
    this.root.classList.toggle('is-interactive', interactive);
    this.renderBadge(m);
    this.renderPromotion(s);
  }

  private renderBadge(m: BoardModel): void {
    if (!m.badge) {
      this.badgeEl.innerHTML = '';
      return;
    }
    const { x, y } = squarePercent(m.badge.square, m.orientation);
    // Anchored on the square's top-right corner; it overhangs like chess.com's badge but stays
    // inside the board on the right and top edges (CSS handles the offsets).
    const edges = `${x >= 87.5 ? ' edge-r' : ''}${y <= 0 ? ' edge-t' : ''}`;
    this.badgeEl.innerHTML = `<div class="board-badge${edges}" style="left:${x + 12.5}%;top:${y}%">${classBadge(m.badge.cls, 28)}</div>`;
  }

  private renderPromotion(s: AppState): void {
    const pr = s.promotion;
    const key = pr ? `${pr.from}${pr.to}${pr.color}` : '';
    if (key === this.lastPromoKey) return;
    this.lastPromoKey = key;
    if (!pr) {
      this.promoEl.innerHTML = '';
      return;
    }
    const c = pr.color === 'w' ? 'white' : 'black';
    const opt = (p: 'q' | 'r' | 'b' | 'n', name: string) =>
      `<button class="promo-opt" data-promo="${p}" aria-label="Promote to ${name}"><span class="promo-piece cg-wrap"><piece class="${name} ${c}"></piece></span></button>`;
    this.promoEl.innerHTML = `<div class="promo-scrim"><div class="promo-card" role="dialog" aria-label="Choose a promotion piece">${opt('q', 'queen')}${opt('n', 'knight')}${opt('r', 'rook')}${opt('b', 'bishop')}</div></div>`;
  }
}
