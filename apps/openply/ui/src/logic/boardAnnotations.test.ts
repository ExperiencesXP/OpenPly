import { describe, expect, it } from 'vitest';
import {
  arrowPath,
  crowdedDests,
  isKnightVector,
  pointToSquare,
  resolveAnnotationColor,
  splitAutoShapes,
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
