/**
 * Layout decision (spec section 6). Branch on available space, never on orientation:
 * rail when (width - 320) >= 420 and height >= 480, otherwise stack.
 * Board size is computed here (not in CSS) so it can never depend on coach text length.
 */

export type LayoutMode = 'rail' | 'stack';

export interface LayoutMetrics {
  mode: LayoutMode;
  width: number;
  height: number;
  /** Board edge in px (multiple of 8, so squares are crisp). */
  board: number;
  /** Rail width in px (rail mode), 0 in stack mode. */
  rail: number;
  /** Fixed coach card height in px. */
  coach: number;
  /** Eval graph height under / over the board. */
  graph: number;
  /** Clock strip height: 56 in rail, 28 sparkline in stack, 0 when there is no room. */
  strip: number;
  evalBar: number;
}

export const HEADER_H = 52;
export const BAR_H = 40;
export const GAP = 12;
export const PAD = 16;

export function useRail(width: number, height: number): boolean {
  return width - 320 >= 420 && height >= 480;
}

const floor8 = (n: number) => Math.max(120, Math.floor(n / 8) * 8);

export function computeLayout(width: number, height: number): LayoutMetrics {
  if (useRail(width, height)) {
    const rail = Math.max(320, Math.min(380, Math.round(width * 0.26)));
    const evalBar = 24;
    const strip = height >= 780 ? 56 : height >= 640 ? 40 : 0;
    const graph = height >= 780 ? 76 : height >= 640 ? 56 : 44;
    const underBoard = graph + (strip ? strip + 4 : 0);
    const chrome = HEADER_H + BAR_H * 2 + GAP * 4 + underBoard + PAD;
    const widthBound = width - rail - PAD * 3 - evalBar - 8;
    const heightBound = height - chrome;
    const board = floor8(Math.min(widthBound, heightBound));
    const coach = Math.round(Math.max(176, Math.min(268, height * 0.3)));
    return { mode: 'rail', width, height, board, rail, coach, graph, strip, evalBar };
  }

  // Stack (portrait). Coach card sits above the board, capped at ~26% of the height.
  const evalBar = 12;
  const strip = 28;
  const graph = 48;
  const headerAndBars = HEADER_H + BAR_H * 2 - 24; // portrait bars are 28 px high
  const moveStrip = 44;
  const controls = 64;
  const fixed = headerAndBars + graph + strip + moveStrip + controls + GAP * 6;
  const widthBound = width - PAD * 2 - evalBar - 6;
  const coachMin = 120;
  const board = floor8(Math.min(widthBound, height - fixed - coachMin));
  const coachCap = Math.round(height * 0.26);
  const coach = Math.max(coachMin, Math.min(coachCap, height - fixed - board));
  return { mode: 'stack', width, height, board, rail: 0, coach, graph, strip, evalBar };
}
