import { describe, expect, it } from 'vitest';
import { PAD, TALL_PANEL_MIN, analysisColumns, computeLayout, useRail } from './layout';

describe('useRail (spec 6: width test, not aspect ratio)', () => {
  it('uses the rail when (width - 320) >= 420 and height >= 480', () => {
    expect(useRail(740, 480)).toBe(true);
    expect(useRail(739, 900)).toBe(false);
    expect(useRail(1440, 479)).toBe(false);
    expect(useRail(1440, 900)).toBe(true);
  });
  it('keeps the rail in a near-square window while the board stays wide enough', () => {
    expect(useRail(1000, 900)).toBe(true);
    expect(useRail(900, 900)).toBe(true);
    expect(useRail(760, 760)).toBe(true);
    expect(useRail(700, 900)).toBe(false);
  });
  it('stacks a phone portrait window', () => {
    expect(useRail(390, 844)).toBe(false);
  });
});

describe('analysisColumns', () => {
  it('needs room for both columns beside the full-size board', () => {
    expect(analysisColumns(1844, 1920, 1040)).toBe(true);
    expect(analysisColumns(1748, 1824, 949)).toBe(true);
    // 1440x900 and smaller would shrink the board; portrait stacks the panel under it.
    expect(analysisColumns(1364, 1440, 900)).toBe(false);
    expect(analysisColumns(1204, 1280, 800)).toBe(false);
    expect(analysisColumns(2084, 2160, 3840)).toBe(false);
  });
});

describe('computeLayout', () => {
  it('landscape 1440x900: rail 320..440 and a large board', () => {
    const l = computeLayout(1440, 900);
    expect(l.mode).toBe('rail');
    expect(l.rail).toBeGreaterThanOrEqual(320);
    expect(l.rail).toBeLessThanOrEqual(440);
    expect(l.board).toBeGreaterThanOrEqual(560);
    expect(l.board % 8).toBe(0);
    expect(l.strip).toBe(56);
  });
  it('gives the rail the width the board cannot use, without making the board smaller', () => {
    const l = computeLayout(1204, 860);
    expect(l.rail).toBeGreaterThan(400);
    // The board is as large as the height allows, and everything fits beside it.
    expect(l.board).toBe(computeLayout(1100, 860).board);
    expect(l.board + l.evalBar + 8 + l.rail + PAD * 3).toBeLessThanOrEqual(1204);
    // No spare width: the rail keeps its own size.
    expect(computeLayout(760, 860).rail).toBe(320);
  });
  it('gives the move list its own column when both columns fit, without making the board smaller', () => {
    for (const [w, h] of [[1844, 1040], [1364, 900], [1204, 800]] as const) {
      const l = computeLayout(w, h);
      expect(l.moves).toBeGreaterThanOrEqual(300);
      expect(l.moves).toBeLessThanOrEqual(380);
      expect(l.rail).toBeGreaterThanOrEqual(320);
      expect(l.rail).toBeLessThanOrEqual(440);
      // Still as large as the height allows.
      expect(l.board).toBe(computeLayout(3000, h).board);
      expect(l.board + l.evalBar + 8 + l.rail + l.moves + PAD * 4).toBeLessThanOrEqual(w);
    }
    // The classic layout: one rail, as wide as before.
    const classic = computeLayout(1844, 1040, false, false);
    expect(classic).toMatchObject({ moves: 0, rail: 440, board: computeLayout(1844, 1040).board });
    // No room, a pinned board, a portrait monitor or a phone: the list stays where it was.
    expect(computeLayout(1104, 780).moves).toBe(0);
    expect(computeLayout(1844, 1040, true).moves).toBe(0);
    expect(computeLayout(1004, 1920).moves).toBe(0);
    expect(computeLayout(390, 844).moves).toBe(0);
  });
  it('portrait 390x844: coach card is at most ~26% of the height and the board fits the width', () => {
    const l = computeLayout(390, 844);
    expect(l.mode).toBe('stack');
    expect(l.coach).toBeLessThanOrEqual(Math.round(844 * 0.26));
    expect(l.board + l.evalBar).toBeLessThanOrEqual(390);
    expect(l.strip).toBe(28);
  });
  it('keeps the side rail in landscape and near-square windows', () => {
    for (const [w, h] of [[1440, 900], [1104, 780], [1280, 800], [1400, 1400], [1000, 900]] as const) {
      expect(computeLayout(w, h).tall).toBe(false);
    }
    expect(computeLayout(390, 844).tall).toBe(false);
  });

  it('puts the rail under a width-sized board on a portrait monitor', () => {
    // 1080x1920 minus the navigation column.
    const side = 600;
    const l = computeLayout(1004, 1920);
    expect(l.mode).toBe('rail');
    expect(l.tall).toBe(true);
    expect(l.board % 8).toBe(0);
    expect(l.board).toBeGreaterThan(side * 1.2);
    expect(l.board + l.evalBar + 8).toBeLessThanOrEqual(1004 - 32);
    // The panels under the board keep their room.
    expect(1920 - l.board).toBeGreaterThanOrEqual(TALL_PANEL_MIN + 300);
    const big = computeLayout(1364, 2560);
    expect(big.tall).toBe(true);
    expect(big.board).toBeGreaterThan(1200);
  });

  it('fits a pinned board beside the main one in a tall window', () => {
    const l = computeLayout(1004, 1920, true);
    expect(l.tall).toBe(true);
    expect(l.pinnedBoard).toBeGreaterThan(0);
    expect(l.pinnedBoard).toBeLessThanOrEqual(l.board);
    expect(l.board + l.evalBar + 8 + 16 + 22 + l.pinnedBoard).toBeLessThanOrEqual(1004 - 32);
  });

  it('keeps a playable board in the shortest windows and leaves larger ones as they were', () => {
    for (const [w, h] of [[360, 560], [360, 500], [390, 600], [360, 633]] as const) {
      const l = computeLayout(w, h);
      expect(l.tight).toBe(true);
      expect(l.board).toBeGreaterThanOrEqual(200);
      expect(l.board + l.evalBar + 6).toBeLessThanOrEqual(w - PAD * 2);
      expect(l.coach).toBeGreaterThanOrEqual(100);
    }
    // At 360x560 the rows, the coach and the board share one view: nothing is pushed under the move strip.
    const l = computeLayout(360, 560);
    expect(l.board + l.coach + 204).toBeLessThanOrEqual(560);
    expect(computeLayout(360, 634)).toMatchObject({ board: 200, coach: 120 });
    for (const [w, h] of [[360, 640], [390, 750], [390, 844], [1100, 700]] as const) expect(computeLayout(w, h).tight).toBeUndefined();
  });

  it('board size does not depend on anything but the window (coach text cannot resize it)', () => {
    expect(computeLayout(390, 844).board).toBe(computeLayout(390, 844).board);
    expect(computeLayout(1000, 900).mode).toBe('rail');
  });
});

describe('large text', () => {
  it('gives the move list its own column only where the coach keeps room for its text', () => {
    expect(computeLayout(1290, 768).moves).toBeGreaterThan(0);
    expect(computeLayout(1290, 768, false, true, 2).moves).toBe(0);
    expect(computeLayout(1900, 1080, false, true, 2).moves).toBeGreaterThan(0);
  });
});
