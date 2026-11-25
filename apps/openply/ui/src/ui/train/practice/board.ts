import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { Chess } from 'chess.js';
import type { Color } from '../../../data/types';
import { needsPromotion } from '../../../logic/retry';

export interface PracticeBoardState {
  fen: string;
  orientation: Color;
  interactive: boolean;
  dests: Map<string, string[]>;
  lastMove: string | null;
  hintArrow: { orig: string; dest: string } | null;
}

const BRUSHES = {
  green: { key: 'green', color: '#81b64c', opacity: 0.92, lineWidth: 11 },
  red: { key: 'red', color: '#e5503f', opacity: 0.9, lineWidth: 11 },
  orange: { key: 'orange', color: '#f0a030', opacity: 0.92, lineWidth: 11 },
  blue: { key: 'blue', color: '#5a9bd5', opacity: 0.9, lineWidth: 11 },
  yellow: { key: 'yellow', color: '#e6c84a', opacity: 0.9, lineWidth: 11 },
};

/** The same interactive Chessground board contract as the review board, without review state coupling. */
export class PracticeBoard {
  private readonly cg: Api;
  private readonly observer: ResizeObserver;
  private fen = new Chess().fen();
  private pendingPromotion: { orig: string; dest: string; color: Color } | null = null;

  constructor(
    private readonly root: HTMLElement,
    private readonly onMove: (uci: string) => void,
  ) {
    root.innerHTML = '<div class="cg-host"></div><div class="promo-layer"></div>';
    const host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      coordinatesOnSquares: false,
      viewOnly: false,
      animation: { enabled: true, duration: 190 },
      highlight: { lastMove: true, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (orig, dest) => this.move(orig, dest) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, brushes: BRUSHES },
      disableContextMenu: true,
    });
    this.observer = new ResizeObserver(() => this.redraw());
    this.observer.observe(root);
    root.querySelector('.promo-layer')?.addEventListener('click', (event) => this.choosePromotion(event));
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
      `<button class="promo-opt" data-practice-promo="${piece}" aria-label="Promote to ${name}"><span class="promo-piece cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    layer.innerHTML = `<div class="promo-scrim"><div class="promo-card" role="dialog" aria-label="Choose a promotion piece">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
  }

  private choosePromotion(event: Event): void {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-practice-promo]');
    if (!button || !this.pendingPromotion) return;
    const { orig, dest } = this.pendingPromotion;
    this.pendingPromotion = null;
    this.paintPromotion();
    this.onMove(`${orig}${dest}${button.dataset['practicePromo']}`);
  }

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
      drawable: {
        brushes: BRUSHES,
        autoShapes: state.hintArrow ? [{ orig: state.hintArrow.orig as never, dest: state.hintArrow.dest as never, brush: 'green' }] : [],
      },
    });
    this.root.classList.toggle('is-interactive', state.interactive);
  }

  redraw(): void {
    this.cg.state.dom.bounds.clear();
    this.cg.redrawAll();
  }

  dispose(): void {
    this.observer.disconnect();
    this.cg.destroy();
  }
}
