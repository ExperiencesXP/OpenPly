import { describe, expect, it } from 'vitest';
import type { PositionEvaluation, Score } from '../data/types';
import { bestUci, compareEngines, whiteScore } from './engineCompare';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const BLACK_FEN = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';

function evaluation(
  fen: string,
  uci: string | null,
  score: Score = { kind: 'cp', value: 0 },
): PositionEvaluation {
  return {
    fen,
    depth: 18,
    lines: uci ? [{ uci, score, pv: [uci], depth: 18, nodes: null }] : [],
  };
}

describe('engine comparison', () => {
  it('agrees when the best move matches and evaluations are 10 cp apart', () => {
    const result = compareEngines(
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 100 }),
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 110 }),
    );
    expect(result).toMatchObject({
      agreement: 'agree',
      bestMoveSame: true,
      evalDeltaCp: 10,
      material: false,
      headline: 'Engines agree',
    });
  });

  it('reports a minor difference for the same move 50 cp apart', () => {
    const result = compareEngines(
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 100 }),
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 150 }),
    );
    expect(result).toMatchObject({ agreement: 'minor', evalDeltaCp: 50, material: false });
  });

  it('reports different best moves without a material assessment change at 10 cp', () => {
    const result = compareEngines(
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 100 }),
      evaluation(START_FEN, 'd2d4', { kind: 'cp', value: 110 }),
    );
    expect(result).toMatchObject({
      agreement: 'disagree',
      bestMoveSame: false,
      evalDeltaCp: 10,
      material: false,
      headline: 'Different best moves',
    });
  });

  it('flags different best moves 120 cp apart as material', () => {
    const result = compareEngines(
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 20 }),
      evaluation(START_FEN, 'd2d4', { kind: 'cp', value: 140 }),
    );
    expect(result).toMatchObject({
      agreement: 'material',
      evalDeltaCp: 120,
      material: true,
      headline: 'Engine choice changes the assessment',
    });
  });

  it('flags mate against a centipawn evaluation as material', () => {
    const result = compareEngines(
      evaluation(START_FEN, 'e2e4', { kind: 'mate', value: 4 }),
      evaluation(START_FEN, 'e2e4', { kind: 'cp', value: 500 }),
    );
    expect(result).toMatchObject({ agreement: 'material', evalDeltaCp: null, material: true });
  });

  it('converts black-to-move scores to white POV before comparing', () => {
    const a = evaluation(BLACK_FEN, 'e7e5', { kind: 'cp', value: 100 });
    const b = evaluation(BLACK_FEN, 'e7e5', { kind: 'cp', value: 110 });
    expect(whiteScore(a)).toEqual({ kind: 'cp', value: -100 });
    expect(whiteScore(b)).toEqual({ kind: 'cp', value: -110 });
    expect(compareEngines(a, b)).toMatchObject({ agreement: 'agree', evalDeltaCp: 10 });
  });

  it('handles empty lines without inventing a material difference', () => {
    const a = evaluation(START_FEN, null);
    const b = evaluation(START_FEN, null);
    expect(bestUci(a)).toBeNull();
    expect(whiteScore(a)).toBeNull();
    expect(compareEngines(a, b)).toMatchObject({
      bestMoveSame: false,
      evalDeltaCp: null,
      material: false,
    });
  });
});
