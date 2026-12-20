import type { DrawShape } from '@lichess-org/chessground/draw';
import type { Color } from '../data/types';
import {
  ARROW_COLORS,
  MARK_COLORS,
  arrowPath,
  crowdedDests,
  pointToSquare,
  resolveAnnotationColor,
  splitAutoShapes,
  squareOrigin,
  toggleUserArrow,
  toggleUserMark,
  type AnnotationColor,
  type AnnotationModifiers,
  type BoardArrow,
  type BoardMark,
} from '../logic/boardAnnotations';

const SVG_NS = 'http://www.w3.org/2000/svg';

interface ActiveDraw {
  orig: string;
  currentSq: string | null;
  mods: AnnotationModifiers;
}

function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | number>,
): SVGElementTagNameMap[K] {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    el.setAttribute(k, String(v));
  }
  return el;
}

/**
 * Custom SVG board overlay for redesigned arrows and chess.com/lichess user annotations.
 *
 * - Right-click a square to mark/unmark a tile (below pieces, coordinates stay legible).
 * - Right-drag between squares to draw/remove an arrow (straight or L-shaped for knights).
 * - Modifiers select colours: plain (orange arrow / red tile), Shift (green), Alt (blue),
 *   Ctrl/Cmd (red arrow / orange tile), Shift+Alt (yellow). Shift+Left-click also draws.
 * - Left-click anywhere on the board clears user arrows and tile marks.
 */
export class BoardOverlay {
  private readonly marksSvg: SVGSVGElement;
  private readonly arrowsSvg: SVGSVGElement;
  private readonly observer: MutationObserver;
  private orientation: Color = 'w';
  private lastMoveSquares: string[] = [];
  private autoArrows: BoardArrow[] = [];
  private hoverMarks: BoardMark[] = [];
  private userArrows: BoardArrow[] = [];
  private userMarks: BoardMark[] = [];
  private active: ActiveDraw | null = null;
  private renderKey = '';

  constructor(private readonly host: HTMLElement) {
    this.marksSvg = svgEl('svg', {
      class: 'op-board-marks',
      viewBox: '0 0 8 8',
      'aria-hidden': 'true',
    });
    this.arrowsSvg = svgEl('svg', {
      class: 'op-board-arrows',
      viewBox: '0 0 8 8',
      'aria-hidden': 'true',
    });
    this.ensureMounted();

    // Chessground's redrawAll() clears host.innerHTML and recreates cg-container; re-attach immediately.
    this.observer = new MutationObserver(() => this.ensureMounted());
    this.observer.observe(this.host, { childList: true });

    this.host.addEventListener('contextmenu', this.onContextMenu);
    this.host.addEventListener('mousedown', this.onMouseDown, { capture: true });
  }

  ensureMounted(): void {
    const container = this.host.querySelector('cg-container') ?? this.host;
    if (this.marksSvg.parentElement !== container) container.appendChild(this.marksSvg);
    if (this.arrowsSvg.parentElement !== container) container.appendChild(this.arrowsSvg);
  }

  setOrientation(orientation: Color): void {
    if (this.orientation === orientation) return;
    this.orientation = orientation;
    this.render(true);
  }

  setLastMove(squares: readonly string[] | null | undefined): void {
    const next: string[] = [];
    if (squares) {
      for (const sq of squares) {
        if (sq && !next.includes(sq)) next.push(sq);
      }
    }
    this.lastMoveSquares = next;
    this.render();
  }

  setAutoShapes(shapes: readonly DrawShape[]): void {
    const { arrows, hoverMarks } = splitAutoShapes(shapes);
    this.autoArrows = arrows;
    this.hoverMarks = hoverMarks;
    this.render();
  }

  clearUserShapes(): void {
    const hadAny = this.userArrows.length > 0 || this.userMarks.length > 0 || this.active !== null;
    this.cancelActive();
    this.userArrows = [];
    this.userMarks = [];
    if (hadAny) this.render();
  }

  destroy(): void {
    this.cancelActive();
    this.observer.disconnect();
    this.host.removeEventListener('contextmenu', this.onContextMenu);
    this.host.removeEventListener('mousedown', this.onMouseDown, { capture: true });
    this.marksSvg.remove();
    this.arrowsSvg.remove();
  }

  private readonly onContextMenu = (e: MouseEvent): void => {
    e.preventDefault();
  };

  private readonly onMouseDown = (e: MouseEvent): void => {
    const isDrawStart = e.button === 2 || (e.button === 0 && e.shiftKey);
    if (isDrawStart) {
      e.preventDefault();
      e.stopPropagation();
      const sq = this.squareAt(e.clientX, e.clientY);
      if (!sq) return;
      this.active = {
        orig: sq,
        currentSq: sq,
        mods: {
          shiftKey: e.shiftKey,
          ctrlKey: e.ctrlKey,
          altKey: e.altKey,
          metaKey: e.metaKey,
        },
      };
      window.addEventListener('mousemove', this.onMouseMove);
      window.addEventListener('mouseup', this.onMouseUp);
      window.addEventListener('blur', this.onBlur);
      this.render();
      return;
    }

    if (e.button === 0) {
      this.clearUserShapes();
    }
  };

  private readonly onMouseMove = (e: MouseEvent): void => {
    if (!this.active) return;
    const nextSq = this.squareAt(e.clientX, e.clientY);
    if (nextSq !== this.active.currentSq) {
      this.active.currentSq = nextSq;
      this.render();
    }
  };

  private readonly onMouseUp = (e: MouseEvent): void => {
    if (!this.active) return;
    const { orig, mods } = this.active;
    const currentSq = this.squareAt(e.clientX, e.clientY);
    this.cancelActive();
    if (currentSq) {
      if (currentSq === orig) {
        const color = resolveAnnotationColor('mark', mods);
        this.userMarks = toggleUserMark(this.userMarks, orig, color);
      } else {
        const color = resolveAnnotationColor('arrow', mods);
        this.userArrows = toggleUserArrow(this.userArrows, orig, currentSq, color);
      }
    }
    this.render();
  };

  private readonly onBlur = (): void => {
    if (!this.active) return;
    this.cancelActive();
    this.render();
  };

  private cancelActive(): void {
    if (!this.active) return;
    this.active = null;
    window.removeEventListener('mousemove', this.onMouseMove);
    window.removeEventListener('mouseup', this.onMouseUp);
    window.removeEventListener('blur', this.onBlur);
  }

  private squareAt(clientX: number, clientY: number): string | null {
    const board = this.host.querySelector('cg-board') ?? this.host;
    return pointToSquare(clientX, clientY, board.getBoundingClientRect(), this.orientation);
  }

  private render(force = false): void {
    this.ensureMounted();
    const active = this.active;
    const activeKind = active && active.currentSq ? (active.currentSq === active.orig ? 'mark' : 'arrow') : null;
    const activeColor = active && activeKind ? resolveAnnotationColor(activeKind, active.mods) : null;

    const key = JSON.stringify([
      this.orientation,
      this.lastMoveSquares,
      this.autoArrows,
      this.hoverMarks,
      this.userArrows,
      this.userMarks,
      active?.orig ?? null,
      active?.currentSq ?? null,
      activeColor,
    ]);
    if (!force && key === this.renderKey) return;
    this.renderKey = key;

    this.renderMarks(active, activeKind, activeColor);
    this.renderArrows(active, activeKind, activeColor);
  }

  private renderMarks(
    active: ActiveDraw | null,
    activeKind: 'mark' | 'arrow' | null,
    activeColor: AnnotationColor | null,
  ): void {
    const frag = document.createDocumentFragment();
    // Draw last-move highlights inside the 8x8 SVG overlay (the same coordinate space as
    // right-click tile marks) so they stay locked to the checkerboard at any size or scale.
    for (const sq of this.lastMoveSquares) {
      const origin = squareOrigin(sq, this.orientation);
      if (!origin) continue;
      frag.appendChild(
        svgEl('rect', {
          class: 'op-last-move',
          x: origin[0],
          y: origin[1],
          width: 1,
          height: 1,
          fill: '#f6f669',
          'fill-opacity': 0.55,
        }),
      );
    }

    const pendingEraseSquare =
      activeKind === 'mark' && active && activeColor
        ? this.userMarks.find((m) => m.square === active.orig && m.color === activeColor)?.square ?? null
        : null;

    for (const m of this.userMarks) {
      const origin = squareOrigin(m.square, this.orientation);
      if (!origin) continue;
      // If replacing a different colour on the same square, hide the old one under the preview.
      if (activeKind === 'mark' && active && active.orig === m.square && pendingEraseSquare !== m.square) continue;
      frag.appendChild(
        svgEl('rect', {
          x: origin[0],
          y: origin[1],
          width: 1,
          height: 1,
          fill: MARK_COLORS[m.color],
          'fill-opacity': pendingEraseSquare === m.square ? 0.35 : 0.72,
        }),
      );
    }

    if (activeKind === 'mark' && active && activeColor && !pendingEraseSquare) {
      const origin = squareOrigin(active.orig, this.orientation);
      if (origin) {
        frag.appendChild(
          svgEl('rect', {
            x: origin[0],
            y: origin[1],
            width: 1,
            height: 1,
            fill: MARK_COLORS[activeColor],
            'fill-opacity': 0.52,
          }),
        );
      }
    }

    // Coach hover square highlights (subtle fill + crisp inner border).
    for (const hm of this.hoverMarks) {
      const origin = squareOrigin(hm.square, this.orientation);
      if (!origin) continue;
      const color = MARK_COLORS[hm.color];
      const inset = 0.04;
      frag.appendChild(
        svgEl('rect', {
          x: origin[0] + inset,
          y: origin[1] + inset,
          width: 1 - inset * 2,
          height: 1 - inset * 2,
          fill: color,
          'fill-opacity': 0.28,
          stroke: color,
          'stroke-width': 0.08,
          'stroke-opacity': 0.92,
        }),
      );
    }

    this.marksSvg.replaceChildren(frag);
  }

  private renderArrows(
    active: ActiveDraw | null,
    activeKind: 'mark' | 'arrow' | null,
    activeColor: AnnotationColor | null,
  ): void {
    const frag = document.createDocumentFragment();

    const userEndpointSet = new Set(this.userArrows.map((a) => `${a.from}-${a.to}`));
    const visibleAuto = this.autoArrows.filter((a) => !userEndpointSet.has(`${a.from}-${a.to}`));

    const pendingEraseIdx =
      activeKind === 'arrow' && active && active.currentSq && activeColor
        ? this.userArrows.findIndex(
            (a) => a.from === active.orig && a.to === active.currentSq && a.color === activeColor,
          )
        : -1;

    const previewArrow: BoardArrow | null =
      activeKind === 'arrow' && active && active.currentSq && activeColor && pendingEraseIdx === -1
        ? { from: active.orig, to: active.currentSq, color: activeColor }
        : null;

    const allForCrowding: BoardArrow[] = [
      ...visibleAuto,
      ...this.userArrows,
      ...(previewArrow ? [previewArrow] : []),
    ];
    const crowded = crowdedDests(allForCrowding);

    for (const a of visibleAuto) {
      const d = arrowPath(a.from, a.to, this.orientation, crowded.has(a.to));
      if (!d) continue;
      frag.appendChild(
        svgEl('path', {
          d,
          fill: ARROW_COLORS[a.color],
          'fill-opacity': 0.82,
        }),
      );
    }

    for (const [idx, a] of this.userArrows.entries()) {
      // If replacing a different colour on the same endpoints, hide the old one under the preview.
      if (previewArrow && a.from === previewArrow.from && a.to === previewArrow.to) continue;
      const d = arrowPath(a.from, a.to, this.orientation, crowded.has(a.to));
      if (!d) continue;
      frag.appendChild(
        svgEl('path', {
          d,
          fill: ARROW_COLORS[a.color],
          'fill-opacity': idx === pendingEraseIdx ? 0.42 : 0.84,
        }),
      );
    }

    if (previewArrow) {
      const d = arrowPath(previewArrow.from, previewArrow.to, this.orientation, crowded.has(previewArrow.to));
      if (d) {
        frag.appendChild(
          svgEl('path', {
            d,
            fill: ARROW_COLORS[previewArrow.color],
            'fill-opacity': 0.64,
          }),
        );
      }
    }

    this.arrowsSvg.replaceChildren(frag);
  }
}
