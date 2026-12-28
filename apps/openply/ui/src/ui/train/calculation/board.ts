import { Chessground } from '@lichess-org/chessground';
import type { Api } from '@lichess-org/chessground/api';
import { Chess } from 'chess.js';
import type { Color } from '../../../data/types';
import { fitBoard, type BoardFit } from '../../boardFit';
import { BoardOverlay } from '../../boardOverlay';
import { BoardSounds } from '../../../logic/sounds';
import { boardAnimation } from '../../motion';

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

/**
 * Locked Chessground board for calculation drills.
 * Moving pieces on the board is always forbidden during calculation; after submission,
 * replay controls advance the position step-by-step and render engine/user comparison arrows.
 */
export class CalculationBoard {
  private readonly cg: Api;
  private readonly overlay: BoardOverlay;
  private readonly sounds: BoardSounds;
  private readonly fit: BoardFit;
  private lastFen = '';

  constructor(private readonly root: HTMLElement) {
    root.innerHTML = '<div class="cg-host"></div>';
    const host = root.querySelector<HTMLElement>('.cg-host') as HTMLElement;
    this.cg = Chessground(host, {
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
    this.overlay = new BoardOverlay(host);
    this.sounds = new BoardSounds(host);
    this.fit = fitBoard(this.cg, root);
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
    this.root.dataset['locked'] = state.locked ? 'true' : 'false';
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
