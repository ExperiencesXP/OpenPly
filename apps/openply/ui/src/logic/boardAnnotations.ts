import type { DrawShape } from '@lichess-org/chessground/draw';
import type { Color } from '../data/types';

export type AnnotationColor = 'green' | 'red' | 'orange' | 'blue' | 'yellow';

export interface BoardArrow {
  from: string;
  to: string;
  color: AnnotationColor;
}

export interface BoardMark {
  square: string;
  color: AnnotationColor;
}

export interface AnnotationModifiers {
  shiftKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}

export const ARROW_COLORS: Record<AnnotationColor, string> = {
  green: '#81b64c',
  red: '#e5503f',
  orange: '#f0a030',
  blue: '#5a9bd5',
  yellow: '#e6c84a',
};

export const MARK_COLORS: Record<AnnotationColor, string> = {
  red: '#eb6150',
  orange: '#f0a030',
  green: '#6ccf59',
  blue: '#52a8dc',
  yellow: '#f0cc42',
};

const VALID_COLORS = new Set<string>(Object.keys(ARROW_COLORS));

/** Arrow geometry constants in board-square units (board is 8x8). */
const TAIL_OFFSET = 0.275;
const SHAFT_HALF = 0.112;
const HEAD_HALF = 0.275;
const HEAD_LENGTH = 0.42;
const TIP_INSET = 0.04;
const SHORT_TIP_INSET = 0.14;

const fmt = (n: number): string => Number(n.toFixed(4)).toString();

export function isSquare(sq: string): boolean {
  return sq.length === 2 && sq >= 'a1' && sq <= 'h8' && sq[0]! >= 'a' && sq[0]! <= 'h' && sq[1]! >= '1' && sq[1]! <= '8';
}

export function normalizeColor(brush: string | undefined, fallback: AnnotationColor = 'orange'): AnnotationColor {
  if (brush && VALID_COLORS.has(brush)) return brush as AnnotationColor;
  return fallback;
}

/**
 * Resolve user brush colour from modifier keys:
 * - Default: orange arrows / red tile marks (chess.com convention)
 * - Shift: green
 * - Alt: blue
 * - Ctrl / Cmd: red arrows / orange tile marks
 * - Shift + Alt: yellow
 */
export function resolveAnnotationColor(kind: 'arrow' | 'mark', mods: AnnotationModifiers): AnnotationColor {
  if (mods.shiftKey && mods.altKey) return 'yellow';
  if (mods.shiftKey) return 'green';
  if (mods.altKey) return 'blue';
  if (mods.ctrlKey || mods.metaKey) return kind === 'arrow' ? 'red' : 'orange';
  return kind === 'arrow' ? 'orange' : 'red';
}

/** Top-left corner of a square in 0..8 SVG coordinates. */
export function squareOrigin(sq: string, orientation: Color): [number, number] | null {
  if (!isSquare(sq)) return null;
  const file = sq.charCodeAt(0) - 97;
  const rank = Number(sq[1]) - 1;
  return orientation === 'w' ? [file, 7 - rank] : [7 - file, rank];
}

/** Center of a square in 0..8 SVG coordinates. */
export function squareCenter(sq: string, orientation: Color): [number, number] | null {
  const orig = squareOrigin(sq, orientation);
  return orig ? [orig[0] + 0.5, orig[1] + 0.5] : null;
}

/** Map client pointer coordinates onto an algebraic square inside `rect`, or null if outside. */
export function pointToSquare(
  clientX: number,
  clientY: number,
  rect: { left: number; top: number; width: number; height: number },
  orientation: Color,
): string | null {
  if (rect.width <= 0 || rect.height <= 0) return null;
  const col = Math.floor(((clientX - rect.left) / rect.width) * 8);
  const row = Math.floor(((clientY - rect.top) / rect.height) * 8);
  if (col < 0 || col > 7 || row < 0 || row > 7) return null;
  const file = orientation === 'w' ? col : 7 - col;
  const rank = orientation === 'w' ? 7 - row : row;
  return `${String.fromCharCode(97 + file)}${rank + 1}`;
}

export function isKnightVector(dx: number, dy: number): boolean {
  const ax = Math.abs(dx);
  const ay = Math.abs(dy);
  return (Math.abs(ax - 1) < 1e-6 && Math.abs(ay - 2) < 1e-6) || (Math.abs(ax - 2) < 1e-6 && Math.abs(ay - 1) < 1e-6);
}

/**
 * Build a single unified SVG polygon path for an arrow in 0..8 board units.
 *
 * - Tail starts flat and offset forward from the origin square center so it emerges cleanly
 *   from the piece rather than leaving a blunt rounded stub over the piece center.
 * - Single closed path eliminates overlapping stroke/marker seams at translucent opacities.
 * - Knight moves render as crisp L-shaped 90-degree bent arrows along the long leg first.
 */
export function arrowPath(from: string, to: string, orientation: Color, shorten = false): string | null {
  if (from === to) return null;
  const a = squareCenter(from, orientation);
  const b = squareCenter(to, orientation);
  if (!a || !b) return null;

  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const tipInset = shorten ? SHORT_TIP_INSET : TIP_INSET;

  if (isKnightVector(dx, dy)) {
    const verticalFirst = Math.abs(dy) > Math.abs(dx);
    const u1x = verticalFirst ? 0 : Math.sign(dx);
    const u1y = verticalFirst ? Math.sign(dy) : 0;
    const u2x = verticalFirst ? Math.sign(dx) : 0;
    const u2y = verticalFirst ? 0 : Math.sign(dy);

    const cx = a[0] + u1x * 2;
    const cy = a[1] + u1y * 2;
    const tipDist = 1 - tipInset;
    const headLen = Math.min(HEAD_LENGTH, Math.max(0.28, (tipDist - SHAFT_HALF) * 0.72));
    const shoulderDist = tipDist - headLen;

    const pts: [number, number][] = [
      // Tail inner
      [a[0] + u1x * TAIL_OFFSET + u2x * SHAFT_HALF, a[1] + u1y * TAIL_OFFSET + u2y * SHAFT_HALF],
      // Elbow inner
      [cx - u1x * SHAFT_HALF + u2x * SHAFT_HALF, cy - u1y * SHAFT_HALF + u2y * SHAFT_HALF],
      // Shoulder inner
      [cx - u1x * SHAFT_HALF + u2x * shoulderDist, cy - u1y * SHAFT_HALF + u2y * shoulderDist],
      // Head wing inner
      [cx - u1x * HEAD_HALF + u2x * shoulderDist, cy - u1y * HEAD_HALF + u2y * shoulderDist],
      // Tip
      [cx + u2x * tipDist, cy + u2y * tipDist],
      // Head wing outer
      [cx + u1x * HEAD_HALF + u2x * shoulderDist, cy + u1y * HEAD_HALF + u2y * shoulderDist],
      // Shoulder outer
      [cx + u1x * SHAFT_HALF + u2x * shoulderDist, cy + u1y * SHAFT_HALF + u2y * shoulderDist],
      // Elbow outer
      [cx + u1x * SHAFT_HALF - u2x * SHAFT_HALF, cy + u1y * SHAFT_HALF - u2y * SHAFT_HALF],
      // Tail outer
      [a[0] + u1x * TAIL_OFFSET - u2x * SHAFT_HALF, a[1] + u1y * TAIL_OFFSET - u2y * SHAFT_HALF],
    ];
    return polygonPath(pts);
  }

  const len = Math.hypot(dx, dy);
  if (len < 1e-6) return null;
  const ux = dx / len;
  const uy = dy / len;
  const px = -uy;
  const py = ux;

  const tTail = TAIL_OFFSET;
  const tTip = len - tipInset;
  const headLen = Math.min(HEAD_LENGTH, Math.max(0.28, (tTip - tTail) * 0.62));
  const tShoulder = tTip - headLen;

  const pts: [number, number][] = [
    [a[0] + ux * tTail + px * SHAFT_HALF, a[1] + uy * tTail + py * SHAFT_HALF],
    [a[0] + ux * tShoulder + px * SHAFT_HALF, a[1] + uy * tShoulder + py * SHAFT_HALF],
    [a[0] + ux * tShoulder + px * HEAD_HALF, a[1] + uy * tShoulder + py * HEAD_HALF],
    [a[0] + ux * tTip, a[1] + uy * tTip],
    [a[0] + ux * tShoulder - px * HEAD_HALF, a[1] + uy * tShoulder - py * HEAD_HALF],
    [a[0] + ux * tShoulder - px * SHAFT_HALF, a[1] + uy * tShoulder - py * SHAFT_HALF],
    [a[0] + ux * tTail - px * SHAFT_HALF, a[1] + uy * tTail - py * SHAFT_HALF],
  ];
  return polygonPath(pts);
}

function polygonPath(pts: readonly [number, number][]): string {
  return (
    pts
      .map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${fmt(x)} ${fmt(y)}`)
      .join(' ') + ' Z'
  );
}

/** Destination squares targeted by more than one arrow shorten slightly to avoid colliding tips. */
export function crowdedDests(arrows: readonly { to: string }[]): Set<string> {
  const counts = new Map<string, number>();
  for (const a of arrows) {
    counts.set(a.to, (counts.get(a.to) ?? 0) + 1);
  }
  const crowded = new Set<string>();
  for (const [sq, count] of counts) {
    if (count > 1) crowded.add(sq);
  }
  return crowded;
}

/** Toggle a user tile mark: same square + same colour removes; different colour replaces; else adds. */
export function toggleUserMark(marks: readonly BoardMark[], square: string, color: AnnotationColor): BoardMark[] {
  const existing = marks.find((m) => m.square === square);
  const rest = marks.filter((m) => m.square !== square);
  if (existing && existing.color === color) return rest;
  return [...rest, { square, color }];
}

/** Toggle a user arrow: same endpoints + same colour removes; different colour replaces; else adds. */
export function toggleUserArrow(
  arrows: readonly BoardArrow[],
  from: string,
  to: string,
  color: AnnotationColor,
): BoardArrow[] {
  if (from === to) return [...arrows];
  const existing = arrows.find((a) => a.from === from && a.to === to);
  const rest = arrows.filter((a) => !(a.from === from && a.to === to));
  if (existing && existing.color === color) return rest;
  return [...rest, { from, to, color }];
}

/** Convert Chessground DrawShape[] into clean arrow and hover-mark arrays, deduplicating exact matches. */
export function splitAutoShapes(shapes: readonly DrawShape[]): { arrows: BoardArrow[]; hoverMarks: BoardMark[] } {
  const arrows: BoardArrow[] = [];
  const hoverMarks: BoardMark[] = [];
  const seenArrows = new Set<string>();
  const seenMarks = new Set<string>();

  for (const sh of shapes) {
    const color = normalizeColor(sh.brush, 'orange');
    if (sh.dest && sh.dest !== sh.orig) {
      if (!isSquare(sh.orig) || !isSquare(sh.dest)) continue;
      const key = `${sh.orig}-${sh.dest}-${color}`;
      if (seenArrows.has(key)) continue;
      seenArrows.add(key);
      arrows.push({ from: sh.orig, to: sh.dest, color });
    } else if (isSquare(sh.orig)) {
      const key = `${sh.orig}-${color}`;
      if (seenMarks.has(key)) continue;
      seenMarks.add(key);
      hoverMarks.push({ square: sh.orig, color });
    }
  }
  return { arrows, hoverMarks };
}
