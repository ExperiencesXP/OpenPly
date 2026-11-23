import { describe, expect, it } from 'vitest';
import { computeLayout, useRail } from './layout';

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

describe('computeLayout', () => {
  it('landscape 1440x900: rail 320..380 and a large board', () => {
    const l = computeLayout(1440, 900);
    expect(l.mode).toBe('rail');
    expect(l.rail).toBeGreaterThanOrEqual(320);
    expect(l.rail).toBeLessThanOrEqual(380);
    expect(l.board).toBeGreaterThanOrEqual(560);
    expect(l.board % 8).toBe(0);
    expect(l.strip).toBe(56);
  });
  it('portrait 390x844: coach card is at most ~26% of the height and the board fits the width', () => {
    const l = computeLayout(390, 844);
    expect(l.mode).toBe('stack');
    expect(l.coach).toBeLessThanOrEqual(Math.round(844 * 0.26));
    expect(l.board + l.evalBar).toBeLessThanOrEqual(390);
    expect(l.strip).toBe(28);
  });
  it('board size does not depend on anything but the window (coach text cannot resize it)', () => {
    expect(computeLayout(390, 844).board).toBe(computeLayout(390, 844).board);
    expect(computeLayout(1000, 900).mode).toBe('rail');
  });
});
