import { describe, expect, it } from 'vitest';
import {
  arrowPath,
  arrowShape,
  crowdedDests,
  isKnightVector,
  pointToSquare,
  resolveAnnotationColor,
  lichessCircle,
  splitAutoShapes,
  toArrowStyle,
  squareCenter,
  squareOrigin,
  toggleUserArrow,
  toggleUserMark,
} from './boardAnnotations';

const NO_MODS = { shiftKey: false, ctrlKey: false, altKey: false, metaKey: false };

function parseVertices(path: string): [number, number][] {
  return [...path.matchAll(/[ML](-?\d+(?:\.\d+)?)\s+(-?\d+(?:\.\d+)?)/g)].map((m) => [Number(m[1]), Number(m[2])]);
}

describe('boardAnnotations coordinates', () => {
  it('maps squares to 0..8 SVG coordinates for both orientations', () => {
    expect(squareOrigin('a8', 'w')).toEqual([0, 0]);
    expect(squareOrigin('h1', 'w')).toEqual([7, 7]);
    expect(squareCenter('e4', 'w')).toEqual([4.5, 4.5]);
    expect(squareOrigin('a8', 'b')).toEqual([7, 7]);
    expect(squareOrigin('h1', 'b')).toEqual([0, 0]);
    expect(squareOrigin('z9', 'w')).toBeNull();
  });

  it('converts client pointer points to algebraic squares and rejects outside points', () => {
    const rect = { left: 100, top: 200, width: 400, height: 400 };
    expect(pointToSquare(101, 201, rect, 'w')).toBe('a8');
    expect(pointToSquare(499, 599, rect, 'w')).toBe('h1');
    expect(pointToSquare(101, 201, rect, 'b')).toBe('h1');
    expect(pointToSquare(499, 599, rect, 'b')).toBe('a8');
    expect(pointToSquare(99, 250, rect, 'w')).toBeNull();
    expect(pointToSquare(501, 250, rect, 'w')).toBeNull();
  });
});

describe('boardAnnotations colours', () => {
  it('follows chess.com and lichess modifier conventions for arrows and tile marks', () => {
    expect(resolveAnnotationColor('arrow', NO_MODS)).toBe('orange');
    expect(resolveAnnotationColor('mark', NO_MODS)).toBe('red');
    expect(resolveAnnotationColor('arrow', { ...NO_MODS, shiftKey: true })).toBe('green');
    expect(resolveAnnotationColor('mark', { ...NO_MODS, shiftKey: true })).toBe('green');
    expect(resolveAnnotationColor('arrow', { ...NO_MODS, altKey: true })).toBe('blue');
    expect(resolveAnnotationColor('mark', { ...NO_MODS, altKey: true })).toBe('blue');
    expect(resolveAnnotationColor('arrow', { ...NO_MODS, ctrlKey: true })).toBe('red');
    expect(resolveAnnotationColor('mark', { ...NO_MODS, ctrlKey: true })).toBe('orange');
    expect(resolveAnnotationColor('arrow', { ...NO_MODS, metaKey: true })).toBe('red');
    expect(resolveAnnotationColor('arrow', { ...NO_MODS, shiftKey: true, altKey: true })).toBe('yellow');
    expect(resolveAnnotationColor('mark', { ...NO_MODS, shiftKey: true, altKey: true })).toBe('yellow');
  });
});

describe('boardAnnotations arrow geometry', () => {
  it('builds a closed 7-vertex polygon with a flat tail offset from the origin center', () => {
    const path = arrowPath('e2', 'e4', 'w');
    expect(path).not.toBeNull();
    expect(path!.endsWith('Z')).toBe(true);
    const verts = parseVertices(path!);
    expect(verts).toHaveLength(7);

    // e2 center is (4.5, 6.5), e4 center is (4.5, 4.5); going straight up (-y).
    // Tail vertices (first and last) should share y = 6.5 - 0.275 = 6.225 (flat, offset from center).
    expect(verts[0]![1]).toBeCloseTo(6.225, 3);
    expect(verts[6]![1]).toBeCloseTo(6.225, 3);
    expect(verts[0]![0]).not.toBeCloseTo(verts[6]![0], 2);
    // Tip (vertex 3) sits near e4 center (4.5, 4.54).
    expect(verts[3]![0]).toBeCloseTo(4.5, 3);
    expect(verts[3]![1]).toBeCloseTo(4.54, 3);
  });

  it('shortens the tip when multiple arrows share a destination', () => {
    const normal = parseVertices(arrowPath('e2', 'e4', 'w', false)!);
    const short = parseVertices(arrowPath('e2', 'e4', 'w', true)!);
    // Moving up (-y), shorter arrow has larger y at the tip.
    expect(short[3]![1]).toBeGreaterThan(normal[3]![1]);
  });

  it('builds a closed 9-vertex L-shaped bent arrow for knight moves', () => {
    expect(isKnightVector(1, -2)).toBe(true);
    expect(isKnightVector(-2, 1)).toBe(true);
    expect(isKnightVector(2, 2)).toBe(false);

    const path = arrowPath('b1', 'c3', 'w');
    expect(path).not.toBeNull();
    const verts = parseVertices(path!);
    expect(verts).toHaveLength(9);

    // b1 center is (1.5, 7.5), c3 center is (2.5, 5.5).
    // Tail starts offset up along b-file (y = 7.225), tip points horizontally into c3 (2.46, 5.5).
    expect(verts[0]![1]).toBeCloseTo(7.225, 3);
    expect(verts[8]![1]).toBeCloseTo(7.225, 3);
    expect(verts[4]![0]).toBeCloseTo(2.46, 3);
    expect(verts[4]![1]).toBeCloseTo(5.5, 3);
  });

  it('returns null for identical origin and destination', () => {
    expect(arrowPath('e4', 'e4', 'w')).toBeNull();
  });
});

describe('arrow styles', () => {
  const arrow = (from: string, to: string) => ({ from, to, color: 'green' as const });

  it("leaves OpenPly's own arrows exactly as they were", () => {
    expect(arrowShape(arrow('e2', 'e4'), 'w', 'openply')).toEqual({ d: 'M4.612 6.225 L4.612 4.96 L4.775 4.96 L4.5 4.54 L4.225 4.96 L4.388 4.96 L4.388 6.225 Z', fill: '#81b64c', opacity: 0.82 });
    expect(arrowShape(arrow('e2', 'e4'), 'b', 'openply', true)!.d).toBe('M3.388 1.775 L3.388 2.94 L3.225 2.94 L3.5 3.36 L3.775 2.94 L3.612 2.94 L3.612 1.775 Z');
    expect(arrowShape(arrow('g1', 'f3'), 'w', 'openply')!.d).toBe('M6.388 7.225 L6.388 5.612 L5.96 5.612 L5.96 5.775 L5.54 5.5 L5.96 5.225 L5.96 5.388 L6.612 5.388 L6.612 7.225 Z');
    expect(arrowShape(arrow('g1', 'f3'), 'b', 'openply')!.d).toBe('M1.612 0.775 L1.612 2.388 L2.04 2.388 L2.04 2.225 L2.46 2.5 L2.04 2.775 L2.04 2.612 L1.388 2.612 L1.388 0.775 Z');
    expect(arrowShape(arrow('a1', 'b2'), 'w', 'openply')!.d).toBe('M0.7737 7.3847 L1.2539 6.9045 L1.3692 7.0197 L1.4717 6.5283 L0.9803 6.6308 L1.0955 6.7461 L0.6153 7.2263 Z');
    // A line further down the list looks the same here; the position of the user's drag is paler.
    expect(arrowShape({ ...arrow('e2', 'e4'), secondary: true }, 'w', 'openply')).toEqual(arrowShape(arrow('e2', 'e4'), 'w', 'openply'));
    expect((['auto', 'user', 'drawing', 'erasing'] as const).map((s) => arrowShape(arrow('e2', 'e4'), 'w', 'openply', false, s)!.opacity)).toEqual([0.82, 0.84, 0.64, 0.42]);
  });

  /** Tail, neck and tip along the line between the two centres, and the widest part of the head. */
  function measure(from: string, to: string, orientation: 'w' | 'b', crowded = false, secondary = false) {
    const [ax, ay] = squareCenter(from, orientation)!;
    const [bx, by] = squareCenter(to, orientation)!;
    const len = Math.hypot(bx - ax, by - ay);
    const d = arrowShape({ ...arrow(from, to), secondary }, orientation, 'lichess', crowded)!.d;
    const points = parseVertices(d.replace(/A.*/, '')).map(([x, y]) => ({
      along: ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / len,
      side: ((y - ay) * (bx - ax) - (x - ax) * (by - ay)) / len,
    }));
    return { len, points };
  }

  it('draws straight Lichess arrows from centre to centre, also for knights, one square and a flipped board', () => {
    for (const orientation of ['w', 'b'] as const) {
      for (const [from, to] of [['e2', 'e4'], ['g1', 'f3'], ['b8', 'd7'], ['e4', 'e5'], ['e4', 'd5'], ['a1', 'h8']] as const) {
        const { len, points } = measure(from, to, orientation);
        expect(points).toHaveLength(7);
        expect(points[0]!.along).toBeCloseTo(0, 3);
        expect(points[0]!.side).toBeCloseTo(5 / 64, 3);
        expect(points[2]!.side).toBeCloseTo(20 / 64, 3);
        expect(points[3]!.side).toBeCloseTo(0, 3);
        expect(Math.abs(len - points[3]!.along)).toBeLessThan(0.01);
        expect(points[1]!.along).toBeGreaterThan(0.3);
        for (const [i, p] of points.entries()) expect(p.side).toBeCloseTo(-points[6 - i]!.side, 3);
      }
    }
    expect(arrowShape(arrow('e4', 'e4'), 'w', 'lichess')).toBeNull();
  });

  it('draws secondary Lichess lines thinner and paler, and stops short on a shared target', () => {
    expect(measure('g1', 'f3', 'w', false, true).points[0]!.side).toBeCloseTo(3 / 64, 3);
    expect(arrowShape({ ...arrow('g1', 'f3'), secondary: true }, 'w', 'lichess')!.opacity).toBeLessThan(1);
    expect(measure('g1', 'f3', 'w').points[3]!.along - measure('g1', 'f3', 'w', true).points[3]!.along).toBeCloseTo(10 / 64, 3);
    expect(splitAutoShapes([{ orig: 'e2', dest: 'e4', brush: 'blue', modifiers: { lineWidth: 6 } }]).arrows).toEqual([
      { from: 'e2', to: 'e4', color: 'blue', secondary: true },
    ]);
  });

  it('rings a marked square inside its edges on both sides of the board', () => {
    const { cx, cy, r, 'stroke-width': width } = lichessCircle({ square: 'e4', color: 'red' }, 'w')! as Record<string, number>;
    expect([cx, cy, r + width / 2]).toEqual([4.5, 4.5, 0.5]);
    expect(lichessCircle({ square: 'a1', color: 'red' }, 'b')).toMatchObject({ cx: 7.5, cy: 0.5 });
  });

  it('gives every colour its own look in both styles', () => {
    for (const style of ['openply', 'lichess'] as const) {
      const fills = (['green', 'red', 'orange', 'blue', 'yellow'] as const).map((color) => arrowShape({ from: 'e2', to: 'e4', color }, 'w', style)!.fill);
      expect(new Set(fills).size).toBe(5);
    }
  });

  it('falls back to its own style for a missing or unknown value', () => {
    expect([undefined, null, '', 'curly', 7, 'openply'].map(toArrowStyle)).toEqual(Array(6).fill('openply'));
    expect(toArrowStyle('lichess')).toBe('lichess');
  });
});

describe('boardAnnotations user state helpers', () => {
  it('toggles tile marks on same colour and replaces on different colour', () => {
    let marks = toggleUserMark([], 'e4', 'red');
    expect(marks).toEqual([{ square: 'e4', color: 'red' }]);
    marks = toggleUserMark(marks, 'e4', 'blue');
    expect(marks).toEqual([{ square: 'e4', color: 'blue' }]);
    marks = toggleUserMark(marks, 'e4', 'blue');
    expect(marks).toEqual([]);
  });

  it('toggles user arrows on same colour and replaces on different colour', () => {
    let arrows = toggleUserArrow([], 'g1', 'f3', 'orange');
    expect(arrows).toEqual([{ from: 'g1', to: 'f3', color: 'orange' }]);
    arrows = toggleUserArrow(arrows, 'g1', 'f3', 'green');
    expect(arrows).toEqual([{ from: 'g1', to: 'f3', color: 'green' }]);
    arrows = toggleUserArrow(arrows, 'g1', 'f3', 'green');
    expect(arrows).toEqual([]);
    expect(toggleUserArrow([], 'e4', 'e4', 'orange')).toEqual([]);
  });

  it('detects crowded destinations and splits auto shapes without duplicates', () => {
    const crowded = crowdedDests([
      { to: 'f7' },
      { to: 'f7' },
      { to: 'd4' },
    ]);
    expect(crowded.has('f7')).toBe(true);
    expect(crowded.has('d4')).toBe(false);

    const { arrows, hoverMarks } = splitAutoShapes([
      { orig: 'e2', dest: 'e4', brush: 'green' },
      { orig: 'e2', dest: 'e4', brush: 'green' },
      { orig: 'f7', brush: 'orange' },
      { orig: 'f7', brush: 'orange' },
    ]);
    expect(arrows).toEqual([{ from: 'e2', to: 'e4', color: 'green' }]);
    expect(hoverMarks).toEqual([{ square: 'f7', color: 'orange' }]);
  });
});
