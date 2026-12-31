/**
 * Layout decision (spec section 6). Branch on available space, never on orientation:
 * rail when (width - 320) >= 420 and height >= 480, otherwise stack.
 * A rail window with far more height than width (a portrait monitor) puts the rail under the
 * board instead of beside it (`tall`) when that gives a clearly bigger board and still leaves the
 * panels their room; it is still the rail layout (full move list, desktop controls).
 * A window with room for two columns beside the board gives the move list a column of its own.
 * Board size is computed here (not in CSS) so it can never depend on coach text length.
 */

export type LayoutMode = 'rail' | 'stack';

export interface LayoutMetrics {
  mode: LayoutMode;
  /** Stack only: a window too short for the normal rows and a board of BOARD_MIN; the Review rows shrink. */
  tight?: boolean;
  /** Rail only: the rail sits under the board (tall windows) instead of beside it. */
  tall: boolean;
  width: number;
  height: number;
  /** Board edge in px (multiple of 8, so squares are crisp). */
  board: number;
  /** Pinned comparison board edge in px when active, else 0. */
  pinnedBoard: number;
  /** Rail width in px (rail mode), 0 in stack mode. */
  rail: number;
  /** Width in px of the move list's own column right of the rail; 0 when the list sits in the rail. */
  moves: number;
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

/** Below this the squares get too small to read; the page scrolls instead. */
const BOARD_MIN = 200;

const floor8 = (n: number) => Math.max(120, Math.floor(n / 8) * 8);

/** The side rail takes the room the board leaves free up to here; beyond it, lines get too long. */
const RAIL_MAX = 440;

/** The move list's own column: times and pace fit from the least width, more than the most is empty. */
const MOVES_MIN = 300;
const MOVES_MAX = 380;
const RAIL_MIN = 320;

/** Share the room beside the board between the rail and the move list, or null when both do not fit. */
function splitSide(room: number, textScale: number): { rail: number; moves: number } | null {
  const free = room - PAD;
  // Large text needs wider columns, or the coach is left with no height.
  if (free < (RAIL_MIN + MOVES_MIN) * Math.max(1, (textScale + 1) / 2)) return null;
  const moves = Math.max(MOVES_MIN, Math.min(MOVES_MAX, Math.round(free * 0.45)));
  return { rail: Math.min(RAIL_MAX, free - moves), moves };
}

/** Least height the panels under a tall board get (coach and tools beside the move list). */
export const TALL_PANEL_MIN = 380;
/** Stacking must grow the board by at least this factor to be worth it. */
const TALL_GAIN = 1.2;

function underBoardSizes(height: number): { strip: number; graph: number } {
  return { strip: height >= 780 ? 56 : height >= 640 ? 40 : 0, graph: height >= 780 ? 76 : height >= 640 ? 56 : 44 };
}

/**
 * The tall rail: board on top at the frame's width, panels under it. Null when the side-by-side
 * rail is as good (any landscape or near-square window). With a pinned board the two boards share
 * the top row.
 */
function tallLayout(width: number, height: number, sideBoard: number, pinned: boolean): LayoutMetrics | null {
  const evalBar = 24;
  const { strip, graph } = underBoardSizes(height);
  const underBoard = graph + (strip ? strip + 4 : 0);
  // stage padding 12+12, player bars, three 6 px column gaps, the under-board margin, the gap
  // to the panels. Must match layout.css (rail, tall).
  const chrome = HEADER_H + 24 + BAR_H * 2 + 18 + 6 + underBoard + GAP;
  const widthBound = width - PAD * 2 - evalBar - 8;
  const heightBound = height - chrome - TALL_PANEL_MIN;
  // The pinned column: its own padding and border (22) and the 16 px gap to the board column.
  const board = floor8(Math.min(pinned ? Math.round((widthBound - 38) * 0.6) : widthBound, heightBound));
  const pinnedBoard = pinned ? floor8(Math.min(widthBound - 38 - board, board)) : 0;
  const panels = height - chrome - board;
  if (board < sideBoard * TALL_GAIN || panels < TALL_PANEL_MIN) return null;
  const coach = Math.round(Math.max(200, Math.min(340, panels * 0.62)));
  return { mode: 'rail', tall: true, width, height, board, pinnedBoard, rail: 0, moves: 0, coach, graph, strip, evalBar };
}

/**
 * The shortest windows (360x560): the coach, the board and the tools share the first view, and the
 * opening and the graph scroll in below them.
 */
function tightLayout(width: number, height: number, widthBound: number, pinned: boolean): LayoutMetrics {
  // header 36 + stage padding 2 + two 24 px player bars + tools 26 + move strip 34 + controls 46
  // + six 2 px gaps. Must match layout.css (tight).
  const room = height - (36 + 2 + 48 + 26 + 34 + 46 + 12);
  const board = floor8(Math.min(widthBound, Math.max(BOARD_MIN, Math.min(240, room - 148))));
  const coach = Math.max(100, room - board);
  const pinnedBoard = pinned ? floor8(Math.min(Math.round(widthBound * 0.44), Math.round(board * 0.56), 224)) : 0;
  return { mode: 'stack', tight: true, tall: false, width, height, board, pinnedBoard, rail: 0, moves: 0, coach, graph: 32, strip: 0, evalBar: 12 };
}

/** `movesColumn` false keeps the move list in the rail (the classic review layout). `textScale` 2 is 200 % text. */
export function computeLayout(width: number, height: number, pinned = false, movesColumn = true, textScale = 1): LayoutMetrics {
  if (useRail(width, height)) {
    const rail = Math.max(RAIL_MIN, Math.min(380, Math.round(width * 0.26)));
    const evalBar = 24;
    const { strip, graph } = underBoardSizes(height);
    const underBoard = graph + (strip ? strip + 4 : 0);
    const chrome = HEADER_H + BAR_H * 2 + GAP * 4 + underBoard + PAD;
    const widthBound = width - rail - PAD * 3 - evalBar - 8;
    const heightBound = height - chrome;
    const coach = Math.round(Math.max(190, Math.min(300, height * 0.34)));
    if (pinned) {
      const avail = Math.max(260, widthBound - PAD);
      const board = floor8(Math.min(Math.round(avail * 0.58), heightBound));
      const pinnedBoard = floor8(Math.min(Math.max(168, avail - board - 8), board));
      return tallLayout(width, height, board, true) ?? { mode: 'rail', tall: false, width, height, board, pinnedBoard, rail, moves: 0, coach, graph, strip, evalBar };
    }
    const board = floor8(Math.min(widthBound, heightBound));
    // A window that is wide for its height leaves room beside the board: the panels' text gets it.
    const room = width - PAD * 3 - evalBar - 8 - board;
    const side = (movesColumn ? splitSide(room, textScale) : null) ?? { rail: Math.max(rail, Math.min(RAIL_MAX, room)), moves: 0 };
    return tallLayout(width, height, board, false) ?? { mode: 'rail', tall: false, width, height, board, pinnedBoard: 0, ...side, coach, graph, strip, evalBar };
  }

  // Stack (portrait). Coach card sits above the board, capped at ~26% of the height.
  const evalBar = 12;
  const compact = height < 700; // short phones: give the room to the board, drop the sparkline
  const strip = compact ? 0 : 28;
  const graph = compact ? 32 : 40;
  // header 44 + two 26 px player bars + graph/strip block (+4 gap) + move strip 40 + controls 54
  // + stage padding 6 + seven 6 px gaps (+ 44 px review tools bar on compact viewports so the
  // move strip clears the sticky controls without obscuring its touch targets). Must match layout.css (stack).
  const fixed = 44 + 52 + (graph + (strip ? strip + 4 : 0)) + 40 + 54 + 6 + 42 + (compact ? 44 : 0);
  const widthBound = width - PAD * 2 - evalBar - 6;
  const coachMin = compact ? 120 : 150;
  if (compact && height - fixed - coachMin < BOARD_MIN) return tightLayout(width, height, widthBound, pinned);
  const board = floor8(Math.min(widthBound, height - fixed - (compact ? coachMin : 190)));
  const coachCap = Math.round(height * 0.26);
  const coach = Math.max(coachMin, Math.min(coachCap, height - fixed - board));
  const pinnedBoard = pinned ? floor8(Math.min(Math.round(widthBound * 0.44), Math.round(board * 0.56), 224)) : 0;
  return { mode: 'stack', tall: false, width, height, board, pinnedBoard, rail: 0, moves: 0, coach, graph, strip, evalBar };
}

/** Least width of the Analysis board's two side columns. Must match analysis.css. */
const ANALYSIS_SIDE_MIN = 320;
const ANALYSIS_MOVES_MIN = 300;

/**
 * Whether the Analysis board has room for the move list in a column of its own. analysis.css sizes
 * that board from the window's height (190 px of bars, 900 px at most, 26 px of eval bar); the
 * columns only come when it keeps that size.
 */
export function analysisColumns(width: number, windowWidth: number, windowHeight: number): boolean {
  // Portrait windows put the panel under the board.
  if (windowHeight >= windowWidth) return false;
  const board = Math.min(900, windowHeight - 190 + 26);
  // The body's padding on both sides and the two gaps are 20 px each.
  return width >= board + ANALYSIS_SIDE_MIN + ANALYSIS_MOVES_MIN + 80;
}
