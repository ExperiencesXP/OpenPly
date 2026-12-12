import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import type { Config } from '@lichess-org/chessground/config';
import { Chess } from 'chess.js';
import { needsPromotion } from '../../../logic/retry';
import { puzzleDests, type PuzzleSolveState } from '../../../logic/puzzles';
import { BoardOverlay } from '../../boardOverlay';
import { boardAnimation } from '../../motion';

/** Puzzle-specific Chessground shell; review's controller remains untouched. */
export class PuzzleBoard {
  private cg: Api;
  private overlay: BoardOverlay;
  private observer: ResizeObserver;
  private setupTimer?: number;
  private currentFen = '';
  private lastFen = '';
  private pendingPromotion: { from: string; to: string; color: 'w' | 'b' } | null = null;
  private promoEl: HTMLElement;

  constructor(
    private readonly root: HTMLElement,
    private readonly onMove: (uci: string) => void,
  ) {
    root.innerHTML = '<div class="puzzle-cg"></div><div class="puzzle-promo"></div>';
    this.promoEl = root.querySelector('.puzzle-promo') as HTMLElement;
    const host = root.querySelector('.puzzle-cg') as HTMLElement;
    this.cg = Chessground(host, {
      coordinates: true,
      coordinatesOnSquares: false,
      viewOnly: false,
      animation: boardAnimation(220),
      highlight: { lastMove: true, check: true },
      movable: { free: false, rookCastle: false, showDests: true, events: { after: (from, to) => this.userMove(from, to) } },
      premovable: { enabled: false },
      draggable: { enabled: true, showGhost: true },
      selectable: { enabled: true },
      drawable: { enabled: false, visible: false, autoShapes: [] },
      disableContextMenu: true,
    });
    this.overlay = new BoardOverlay(host);
    this.observer = new ResizeObserver(() => this.redraw());
    this.observer.observe(root);
    this.promoEl.addEventListener('click', (event) => {
      const button = (event.target as HTMLElement).closest<HTMLElement>('[data-puzzle-promo]');
      const pending = this.pendingPromotion;
      const promotion = button?.dataset['puzzlePromo'];
      if (!pending || !promotion) return;
      this.pendingPromotion = null;
      this.promoEl.innerHTML = '';
      this.onMove(`${pending.from}${pending.to}${promotion}`);
    });
  }

  private userMove(from: string, to: string): void {
    const board = new Chess(this.currentFen);
    const piece = board.get(from as never);
    if (!piece) return;
    if (needsPromotion(piece.type, piece.color, to)) {
      this.pendingPromotion = { from, to, color: piece.color };
      this.renderPromotion();
      return;
    }
    this.onMove(`${from}${to}`);
  }

  private renderPromotion(): void {
    const pending = this.pendingPromotion;
    if (!pending) return;
    const color = pending.color === 'w' ? 'white' : 'black';
    const option = (piece: 'q' | 'n' | 'r' | 'b', name: string) =>
      `<button data-puzzle-promo="${piece}" aria-label="Promote to ${name}"><span class="cg-wrap"><piece class="${name} ${color}"></piece></span></button>`;
    this.promoEl.innerHTML = `<div class="puzzle-promo-scrim"><div class="puzzle-promo-card" role="dialog" aria-label="Choose a promotion piece">${option('q', 'queen')}${option('n', 'knight')}${option('r', 'rook')}${option('b', 'bishop')}</div></div>`;
  }

  showSetup(state: PuzzleSolveState): void {
    this.setPosition(state.rawFen, state.orientation, null, false, null, null);
    window.clearTimeout(this.setupTimer);
    this.setupTimer = window.setTimeout(() => this.update(state), 240);
  }

  update(state: PuzzleSolveState, locked = false): void {
    window.clearTimeout(this.setupTimer);
    this.currentFen = state.fen;
    const active = !locked && state.status === 'active';
    const hintSquare = state.hint === 'piece' ? state.solverMoves[state.index]?.slice(0, 2) : undefined;
    const hintMove = state.hint === 'move' ? state.solverMoves[state.index] : undefined;
    this.setPosition(state.fen, state.orientation, state.lastMove, active, hintSquare ?? null, hintMove ?? null);
    this.root.classList.toggle('is-correct', state.feedback === 'correct');
    this.root.classList.toggle('is-wrong', state.feedback === 'wrong');
  }

  updateRush(fen: string, lastMove: { from: string; to: string } | null, active: boolean, feedback: 'correct' | 'wrong' | null): void {
    const board = new Chess(fen);
    this.setPosition(fen, board.turn() === 'w' ? 'white' : 'black', lastMove, active, null, null);
    this.root.classList.toggle('is-correct', feedback === 'correct');
    this.root.classList.toggle('is-wrong', feedback === 'wrong');
  }

  private setPosition(
    fen: string,
    orientation: 'white' | 'black',
    lastMove: { from: string; to: string } | null,
    active: boolean,
    hintSquare: string | null,
    hintMove: string | null,
  ): void {
    this.currentFen = fen;
    const board = new Chess(fen);
    const turn = board.turn() === 'w' ? 'white' : 'black';
    const dests = active ? puzzleDests(fen) : null;
    const config: Config = {
      fen,
      orientation,
      turnColor: turn,
      lastMove: lastMove ? [lastMove.from, lastMove.to] as never : undefined,
      movable: {
        free: false,
        color: dests ? turn : undefined,
        dests: dests?.dests as never,
        rookCastle: false,
        showDests: true,
      },
      draggable: { enabled: active, showGhost: true },
      selectable: { enabled: active },
      highlight: {
        lastMove: true,
        check: true,
        custom: new Map(hintSquare ? [[hintSquare, 'hint']] : []) as never,
      },
      drawable: {
        enabled: false,
        visible: false,
        autoShapes: [],
      },
    };
    this.cg.set(config);
    if (fen !== this.lastFen) {
      this.lastFen = fen;
      this.overlay.clearUserShapes();
    }
    this.overlay.setOrientation(orientation === 'black' ? 'b' : 'w');
    this.overlay.setAutoShapes(
      hintMove ? [{ orig: hintMove.slice(0, 2) as never, dest: hintMove.slice(2, 4) as never, brush: 'orange' }] : [],
    );
  }

  redraw(): void {
    this.cg.state.dom.bounds.clear();
    this.cg.redrawAll();
  }

  destroy(): void {
    window.clearTimeout(this.setupTimer);
    this.overlay.destroy();
    this.observer.disconnect();
    this.cg.destroy();
    this.root.innerHTML = '';
  }
}
