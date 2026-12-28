import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import type { Config } from '@lichess-org/chessground/config';
import { Chess } from 'chess.js';
import { documentLanguage, t as tr } from '../i18n';
import type { Controller } from '../state/actions';
import { boardModel, type BoardModel } from '../state/boardModel';
import type { AppState } from '../state/store';
import { needsPromotion } from '../logic/retry';
import { BadgeLayer } from './boardBadge';
import { bindPromotionDialog } from './dialogFocus';
import { fitBoard, type BoardFit } from './boardFit';
import { BoardOverlay } from './boardOverlay';
import { BoardSounds } from '../logic/sounds';
import { escapeHtml } from './icons';
import { boardAnimation } from './motion';

/** The board: Chessground plus redesigned arrows/marks overlay, class badge and promotion chooser. */
export class BoardView {
  private cg: Api;
  private overlay: BoardOverlay;
  private sounds: BoardSounds;
  private fit: BoardFit;
  private badge = new BadgeLayer();
  private promoEl: HTMLElement;
  private promoDialog: { focus(): void; restore(): void };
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
    this.promoEl = root.querySelector('.promo-layer') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      coordinatesOnSquares: false,
      // Not viewOnly: Chessground binds its input handlers only when created interactive. The
      // board is made inert per state through `movable`, `draggable` and `selectable` instead.
      viewOnly: false,
      animation: boardAnimation(190),
      highlight: { lastMove: false, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (o, d) => this.onUserMove(o, d) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
      // Use the same pixel-rounded board box as Chessground's squares.
      events: { insert: ({ container }) => container.appendChild(this.badge.el) },
    });
    this.overlay = new BoardOverlay(host);
    this.sounds = new BoardSounds(host);
    // Keeps Chessground's squares on the painted grid whenever the box or display scale changes.
    this.fit = fitBoard(this.cg, root);
    this.promoDialog = bindPromotionDialog(this.promoEl, () => this.ctl.cancelPromotion());
    this.promoEl.addEventListener('click', (e) => {
      const btn = (e.target as HTMLElement).closest<HTMLElement>('[data-promo]');
      if (btn) this.ctl.choosePromotion(btn.dataset['promo'] as 'q' | 'r' | 'b' | 'n');
      else if ((e.target as HTMLElement).closest('.promo-scrim')) this.ctl.cancelPromotion();
    });
  }

  /** Called by the layout code after the board box changes size. */
  redraw(): void {
    this.fit.redraw();
  }

  private onUserMove(orig: string, dest: string): void {
    const m = this.model;
    if (!m) return;
    const chess = new Chess(this.currentFen());
    const piece = chess.get(orig as never);
    if (!piece) return;
    const context = m.mode === 'retry' || m.mode === 'guess' || m.mode === 'playout' || m.mode === 'spoiler' || m.mode === 'journal' || m.mode === 'whynot'
      ? m.mode
      : 'explore';
    if (needsPromotion(piece.type, piece.color, dest)) {
      this.ctl.requestPromotion(orig, dest, piece.color, context);
      return;
    }
    const uci = `${orig}${dest}`;
    this.sounds.userMove(uci);
    if (context === 'retry') this.ctl.retryMove(uci);
    else if (context === 'guess') this.ctl.guessMove(uci);
    else if (context === 'playout') this.ctl.playoutMove(uci);
    else if (context === 'spoiler') this.ctl.spoilerMove(uci);
    else if (context === 'journal') this.ctl.journalPickMove(uci);
    else if (context === 'whynot') void this.ctl.whyNotMove(uci);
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
        lastMove: false,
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
    this.overlay.setLastMove(m.lastMove);
    this.sounds.show(m.fen, m.lastMove);
    this.overlay.setAutoShapes(m.shapes);
    if (m.resetKey !== this.lastKey) {
      this.lastKey = m.resetKey;
      this.cg.cancelMove();
    }
    this.root.classList.toggle('is-interactive', interactive);
    this.badge.show(m.badge, m.orientation, posKey);
    this.renderPromotion(s);
  }

  private renderPromotion(s: AppState): void {
    const pr = s.promotion;
    const key = pr ? `${documentLanguage()}|${pr.from}${pr.to}${pr.color}` : '';
    if (key === this.lastPromoKey) return;
    this.lastPromoKey = key;
    if (!pr) {
      this.promoEl.innerHTML = '';
      this.promoDialog.restore();
      return;
    }
    const c = pr.color === 'w' ? 'white' : 'black';
    const opt = (p: 'q' | 'r' | 'b' | 'n', name: 'queen' | 'knight' | 'rook' | 'bishop') =>
      `<button class="promo-opt" data-promo="${p}" aria-label="${escapeHtml(tr('boardPromo.promoteTo', { piece: tr(`boardPromo.${name}`) }))}"><span class="promo-piece cg-wrap"><piece class="${name} ${c}"></piece></span></button>`;
    this.promoEl.innerHTML = `<div class="promo-scrim"><div class="promo-card" role="dialog" aria-modal="true" aria-label="${escapeHtml(tr('boardPromo.choose'))}">${opt('q', 'queen')}${opt('n', 'knight')}${opt('r', 'rook')}${opt('b', 'bishop')}</div></div>`;
    this.promoDialog.focus();
  }
}
