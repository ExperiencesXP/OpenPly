import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, type PositionEvaluation, type ReviewSettings, type Score } from '../data/types';
import {
  buildStability,
  isDepthSensitive,
  passDepths,
  type PassSample,
  type PassId,
} from './depthStability';

const FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

function sample(pass: PassId, depth: number, over: Partial<PassSample> = {}): PassSample {
  const evaluation: PositionEvaluation = {
    fen: FEN,
    depth,
    lines: [{ uci: 'e2e4', score: { kind: 'cp', value: 20 }, pv: ['e2e4'], depth, nodes: null }],
  };
  return {
    pass,
    depth,
    evaluation,
    bestUci: 'e2e4',
    bestSan: 'e2e4',
    whiteScore: { kind: 'cp', value: 20 },
    grade: 'good',
    ...over,
  };
}

const ladder = (fast: Partial<PassSample>, deep: Partial<PassSample>, maximum: Partial<PassSample>): PassSample[] => [
  sample('fast', 12, fast),
  sample('deep', 18, deep),
  sample('maximum', 24, maximum),
];

describe('buildStability', () => {
  it('settles when all three passes agree', () => {
    const stability = buildStability(FEN, ladder({}, {}, {}));
    expect(stability.status).toBe('settled');
    expect(stability.changedBetween).toBeNull();
    expect(stability.summary).toContain('Settled: same best move and assessment at depths 12, 18 and 24.');
    expect(stability.summary).toContain('e2e4, +0.2 (good)');
  });

  it('is stabilized only at the deepest pass when fast differs but deep equals maximum', () => {
    const stability = buildStability(
      FEN,
      ladder({ bestUci: 'd2d4', bestSan: 'd2d4' }, {}, {}),
    );
    expect(stability.status).toBe('stabilized_deepest');
    expect(stability.changedBetween).toEqual(['fast', 'deep']);
    expect(stability.summary).toContain('Only stabilized at depth 24: the verdict changed between 12 and 18.');
  });

  it('keeps changing when the best move differs between deep and maximum', () => {
    const stability = buildStability(
      FEN,
      ladder({}, {}, { bestUci: 'g1f3', bestSan: 'Nf3' }),
    );
    expect(stability.status).toBe('changing');
    expect(stability.changedBetween).toEqual(['deep', 'maximum']);
    expect(stability.summary).toContain('Still changing at depth 24: depth 18 and 24 disagree.');
  });

  it('keeps changing when only the evaluation differs between deep and maximum', () => {
    const stability = buildStability(
      FEN,
      ladder({}, {}, { whiteScore: { kind: 'cp', value: 200 } }),
    );
    expect(stability.status).toBe('changing');
    expect(stability.changedBetween).toEqual(['deep', 'maximum']);
  });

  it('stays pending while a pass has not finished', () => {
    const stability = buildStability(
      FEN,
      ladder({}, {}, { evaluation: null, bestUci: null, bestSan: null, whiteScore: null, grade: null }),
    );
    expect(stability.status).toBe('pending');
    expect(stability.summary).toContain('Not all passes have finished.');
  });

  it('summarises nothing but the wait when no pass has finished', () => {
    const missing = {
      evaluation: null,
      bestUci: null,
      bestSan: null,
      whiteScore: null,
      grade: null,
    };
    const stability = buildStability(FEN, ladder(missing, missing, missing));
    expect(stability.status).toBe('pending');
    expect(stability.summary).toBe('Not all passes have finished.');
  });

  it('counts 25 cp of drift as the same verdict and 26 cp as changed', () => {
    const same = buildStability(
      FEN,
      ladder({}, {}, { whiteScore: { kind: 'cp', value: 45 } }),
    );
    expect(same.status).toBe('settled');
    const changed = buildStability(
      FEN,
      ladder({}, {}, { whiteScore: { kind: 'cp', value: 46 } }),
    );
    expect(changed.status).toBe('changing');
  });

  it('reads a mate score as different from a cp score', () => {
    const stability = buildStability(
      FEN,
      ladder({}, {}, { whiteScore: { kind: 'mate', value: 3 } }),
    );
    expect(stability.status).toBe('changing');
  });

  it('settles on equal mate scores and changes when the mate distance moves', () => {
    const mate: Score = { kind: 'mate', value: 3 };
    const same = buildStability(
      FEN,
      ladder({ whiteScore: mate }, { whiteScore: mate }, { whiteScore: { kind: 'mate', value: 3 } }),
    );
    expect(same.status).toBe('settled');
    const changed = buildStability(
      FEN,
      ladder({ whiteScore: mate }, { whiteScore: mate }, { whiteScore: { kind: 'mate', value: 4 } }),
    );
    expect(changed.status).toBe('changing');
    expect(changed.changedBetween).toEqual(['deep', 'maximum']);
  });

  it('changes when only the move grade differs', () => {
    const stability = buildStability(FEN, ladder({}, {}, { grade: 'inaccuracy' }));
    expect(stability.status).toBe('changing');
    expect(stability.changedBetween).toEqual(['deep', 'maximum']);
  });

  it('reads a terminal position with empty lines as complete with no best move', () => {
    const terminal = {
      evaluation: { fen: FEN, depth: 18, lines: [] },
      bestUci: null,
      bestSan: null,
      whiteScore: null,
      grade: null,
    };
    const stability = buildStability(
      FEN,
      ladder(terminal, terminal, terminal),
    );
    expect(stability.status).toBe('settled');
    expect(stability.summary).toContain('No legal moves.');
  });

  it('lists samples in fast, deep, maximum order whatever order they arrive in', () => {
    const shuffled = [sample('maximum', 24), sample('fast', 12), sample('deep', 18)];
    const stability = buildStability(FEN, shuffled);
    expect(stability.samples.map((s) => s.pass)).toEqual(['fast', 'deep', 'maximum']);
  });
});

describe('passDepths', () => {
  it('defaults to 12 / 18 / 24', () => {
    expect(passDepths(DEFAULT_SETTINGS)).toEqual({ fast: 12, deep: 18, maximum: 24 });
  });

  it('uses the configured depths', () => {
    const settings: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      engine_depths: { fast: 10, deep: 16, maximum: 30 },
    };
    expect(passDepths(settings)).toEqual({ fast: 10, deep: 16, maximum: 30 });
  });

  it('validates every pass to a whole number of at least 1', () => {
    const settings: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      engine_depths: { fast: 0, deep: -3, maximum: 2.5 },
    };
    expect(passDepths(settings)).toEqual({ fast: 1, deep: 1, maximum: 2 });
  });

  it('falls back to the default when a pass is not a finite number', () => {
    const settings: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      engine_depths: { fast: NaN, deep: 18, maximum: 24 },
    };
    expect(passDepths(settings).fast).toBe(12);
  });
});

describe('isDepthSensitive', () => {
  it('flags changing and stabilized-at-deepest only', () => {
    expect(isDepthSensitive('changing')).toBe(true);
    expect(isDepthSensitive('stabilized_deepest')).toBe(true);
    expect(isDepthSensitive('settled')).toBe(false);
    expect(isDepthSensitive('pending')).toBe(false);
  });
});
