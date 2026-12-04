import { describe, expect, it } from 'vitest';
import type { EngineCompareSide } from '../data/appTypes';
import { comparisonCacheKey, engineSideHtml, sanLine } from './engineCompare';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const BLACK_FEN = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';

function side(over: Partial<EngineCompareSide> = {}): EngineCompareSide {
  return {
    path: 'C:/Chess/lc0/lc0.exe',
    name: 'Lc0',
    eval: {
      fen: BLACK_FEN,
      depth: 18,
      lines: [{
        uci: 'e7e5',
        score: { kind: 'cp', value: 100 },
        pv: ['e7e5', 'g1f3'],
        depth: 18,
        nodes: null,
      }],
    },
    ...over,
  };
}

describe('engine comparison panel helpers', () => {
  it('plays a UCI principal variation into SAN and stops at an illegal move', () => {
    expect(sanLine(START_FEN, ['e2e4', 'e7e5', 'g1f3'])).toEqual(['e4', 'e5', 'Nf3']);
    expect(sanLine(START_FEN, ['e2e4', 'e7e5', 'e2e4'])).toEqual(['e4', 'e5']);
  });

  it('renders engine identity, white-POV eval, best move and SAN PV', () => {
    const html = engineSideHtml(BLACK_FEN, side());
    expect(html).toContain('class="ec-side"');
    expect(html).toContain('Lc0');
    expect(html).toContain('C:/Chess/lc0/lc0.exe');
    expect(html).toContain('−1.0');
    expect(html).toContain('e5 Nf3');
    expect(html).toContain('<dt>Best</dt><dd>e5</dd>');
  });

  it('labels an empty evaluation as having no legal moves', () => {
    const empty = side({ eval: { fen: BLACK_FEN, depth: 0, lines: [] } });
    expect(engineSideHtml(BLACK_FEN, empty)).toContain('No legal moves');
  });

  it('keys cached results by position, depth and secondary path', () => {
    expect(comparisonCacheKey(START_FEN, 18, 'C:/Chess/lc0.exe')).toBe(
      `${START_FEN}|18|C:/Chess/lc0.exe`,
    );
    expect(comparisonCacheKey(START_FEN, 18, null)).toBe(`${START_FEN}|18|`);
  });
});
