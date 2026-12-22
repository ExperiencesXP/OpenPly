import { Chess } from 'chess.js';
import { describe, expect, it, vi } from 'vitest';
import mateRules from '../../../../../spec/grading/mate-rules.json';
import bands from '../../../../../spec/grading/plain-bands.json';
import { FixtureSource } from '../data/fixtureSource';
import type { GameAnalysis, PlyPosition, Score } from '../data/types';
import { classPoints, tiesForBest } from './grading';
import { fallbackCandidateExplanation } from './whyNot';
import { accepts, asDrill, grade, lossBand, playDrill, readTarget, saveTarget } from './mistakeDrills';
import { retryPuzzle, startPuzzle } from './puzzles';
import { puzzle } from './puzzles.test';

const fen = new Chess().fen();
const state = startPuzzle(asDrill(puzzle({
  source: 'game', fen, moves: ['e2e4', 'e7e5', 'g1f3'], accepted_moves: ['f2f3', 'd2d4'],
  origin: { game_id: 'g', ply: 1, player_color: 'w', opponent: 'B', mistake_class: 'blunder' },
})));
const cp = (value: number) => ({ kind: 'cp' as const, value });
function source() {
  const analysis = {
    grading: { white_rating: 2300, black_rating: 800 },
    plies: [{ ply: 1, uci: 'f2f3', san: 'f3', color: 'w', class: 'blunder', ep_loss: 0.3, best_uci: 'e2e4', score_before: cp(0) }],
  } as GameAnalysis;
  const positions = [{
    ply: 1, fen_before: fen,
    lines: [
      { uci: 'e2e4', score: cp(0), pv: ['e2e4'], pv_san: ['e4'] },
      { uci: 'd2d4', score: cp(-20), pv: ['d2d4', 'd7d5'], pv_san: ['d4', 'd5'] },
    ],
  }] as PlyPosition[];
  return { getBundle: async () => ({ analysis, positions }), analysePosition: vi.fn(async () => ({ lines: [{ score: cp(80) }] })) };
}

describe('Your mistakes', () => {
  it.each(bands)('agrees with Why Not and the plain Review band for $candidate_cp cp at $rating', async row => {
    // Review records this band underneath Book. The two candidate views don't replay opening history.
    const backend = source();
    const bundle = await backend.getBundle();
    bundle.analysis.grading.white_rating = row.rating;
    const lines = bundle.positions[0]!.lines;
    lines[0]!.score = cp(row.best_cp);
    lines[1]!.score = cp(row.candidate_cp);
    const review = await new FixtureSource().getBundle('game-1');
    review.game.moves = [];
    Object.assign(review, bundle);
    const why = fallbackCandidateExplanation(review, 1, 'd2d4');
    const drill = await playDrill(state, 'd2d4', 'improve', backend);
    expect(why?.class).toBe(row.expected);
    expect(why?.note.class).toBe(row.expected);
    if (row.candidate_cp === -40) {
      expect(why?.ep_loss_vs_best).toBeLessThan(0.05);
      expect(why?.note.buttons[0]?.label).toBe('Show refutation');
    }
    expect(drill.played[0]?.cls).toBe(row.expected);
  });

  it('uses Black’s rating for a Black alternative in both views', async () => {
    const review = await new FixtureSource().getBundle('game-1');
    const board = new Chess();
    board.move('e4');
    const before = board.fen();
    Object.assign(review.analysis.grading, { white_rating: 2300, black_rating: 800 });
    Object.assign(review.analysis.plies[1]!, { color: 'b', uci: 'f7f6', san: 'f6', class: 'blunder', best_uci: 'e7e5', ep_loss: 0.3 });
    Object.assign(review.positions[1]!, { fen_before: before, lines: [
      { uci: 'e7e5', score: cp(0), pv: ['e7e5'], pv_san: ['e5'] },
      { uci: 'c7c5', score: cp(-45), pv: ['c7c5', 'g1f3'], pv_san: ['c5', 'Nf3'] },
    ] });
    const retry = startPuzzle(puzzle({
      source: 'game', fen: before, moves: ['e7e5'],
      origin: { game_id: review.game.id, ply: 2, player_color: 'b', opponent: 'W', mistake_class: 'blunder' },
    }));
    expect(fallbackCandidateExplanation(review, 2, 'c7c5')?.class).toBe('good');
    const result = await playDrill(retry, 'c7c5', 'good', { getBundle: async () => review });
    expect(result.played[0]?.cls).toBe('good');
  });

  it('grades an unlisted move on the search after it, as Review does', async () => {
    const backend = source();
    const bundle = await backend.getBundle();
    bundle.analysis.plies[0]!.ep_loss = 0.1;
    bundle.positions[0]!.lines[1]!.score = cp(-130);
    backend.analysePosition.mockResolvedValue({ lines: [{ score: cp(20) }] });
    const retry = await playDrill(state, 'a2a3', 'improve', backend);
    // The engine kept a worse line, but that says nothing about a move it did not list.
    expect(retry.played[0]?.cls).toBe('good');
    expect(retry.status).toBe('solved');
  });

  it('follows the forced-mate table Review uses', () => {
    for (const { before, after, expected } of mateRules as { before: Score; after: Score; expected: string }[]) {
      const [a, b] = [classPoints(before, null), classPoints(after, null)];
      expect(grade(before, after, Math.max(0, a - b), b), JSON.stringify({ before, after })).toBe(expected);
    }
  });

  it('ties for Best within 10 cp of the first choice in the same search only', () => {
    expect(tiesForBest(cp(30), cp(20), true)).toBe(true);
    expect(tiesForBest(cp(30), cp(19), true)).toBe(false);
    expect(tiesForBest(cp(30), cp(30), false)).toBe(true);
    expect(tiesForBest(cp(30), cp(29), false)).toBe(false);
    expect(tiesForBest({ kind: 'mate', value: 3 }, { kind: 'mate', value: 4 }, true)).toBe(false);
    expect(tiesForBest({ kind: 'mate', value: 3 }, { kind: 'mate', value: 3 }, true)).toBe(true);
  });

  it('retains the retry mate rule while Why Not shows the plain loss band', async () => {
    const backend = source();
    const bundle = await backend.getBundle();
    const lines = bundle.positions[0]!.lines;
    lines[0]!.score = cp(-1399);
    lines[1]!.score = { kind: 'mate', value: -1 };
    const review = { ...await new FixtureSource().getBundle('game-1'), ...bundle };
    const why = fallbackCandidateExplanation(review, 1, 'd2d4');
    const drill = await playDrill(state, 'd2d4', 'improve', backend);
    expect(why?.class).toBe('excellent');
    expect(drill.played[0]?.cls).toBe('mistake');
  });

  it('requires a strict upgrade even in the most permissive mode', () => {
    expect(accepts('blunder', 'miss', 'improve')).toBe(true);
    expect(accepts('miss', 'mistake', 'improve')).toBe(true);
    expect(accepts('mistake', 'inaccuracy', 'improve')).toBe(true);
    expect(accepts('mistake', 'mistake', 'improve')).toBe(false);
    expect(accepts('mistake', 'blunder', 'improve')).toBe(false);
    expect(accepts('inaccuracy', 'good', 'good')).toBe(true);
    expect(accepts('blunder', 'good', 'excellent')).toBe(false);
    expect(accepts('blunder', 'excellent', 'excellent')).toBe(true);
    expect(accepts('inaccuracy', 'brilliant', 'excellent')).toBe(true);
  });

  it('keeps inclusive review loss boundaries', () => {
    expect([0.60 - 0.58, 0.05, 0.10, 0.20, 0.201].map(loss => lossBand(loss)))
      .toEqual(['excellent', 'good', 'inaccuracy', 'mistake', 'blunder']);
  });

  it('rejects a replay and finishes on one improved decision after retry', async () => {
    const backend = source();
    const failed = await playDrill(state, 'f2f3', 'improve', backend);
    expect(failed.status).toBe('failed');
    expect(failed.played[0]?.cls).toBe('blunder');
    expect(failed.played[0]?.after).toContain(' b ');
    const solved = await playDrill(retryPuzzle(failed), 'e2e4', 'excellent', backend);
    expect(solved.status).toBe('solved');
    expect(solved.played.map(m => m.san)).toEqual(['e4']);
    expect(solved.attempts).toBe(2);
    expect(backend.analysePosition).not.toHaveBeenCalled();
  });

  it('grades stored alternatives instead of trusting the old allowlist', async () => {
    const backend = source();
    expect((await playDrill(state, 'd2d4', 'good', backend)).status).toBe('solved');
    expect((await playDrill(state, 'd2d4', 'excellent', backend)).status).toBe('failed');
    expect(backend.analysePosition).not.toHaveBeenCalled();
  });

  it('flips the engine reply into mover POV and never scores an unavailable evaluation', async () => {
    const backend = source();
    const result = await playDrill(state, 'a2a3', 'improve', backend);
    expect(result.message).toContain('Mistake');
    expect(result.played[0]?.cls).toBe('mistake');
    expect(result.status).toBe('solved');
    expect((await playDrill(state, 'a2a3', 'good', backend)).status).toBe('failed');
    await expect(playDrill(state, 'a2a3', 'good', { getBundle: backend.getBundle })).rejects.toThrow('No evaluation');
  });

  it('rejects a nominal upgrade from Miss that actually loses more points', async () => {
    const backend = source();
    const bundle = await backend.getBundle();
    Object.assign(bundle.analysis.plies[0], { class: 'miss', ep_loss: 0.09 });
    expect((await playDrill(state, 'a2a3', 'improve', backend)).status).toBe('failed');
  });

  it('persists the selected threshold and defaults safely for invalid preferences', () => {
    let value = 'unknown';
    vi.stubGlobal('localStorage', { getItem: () => value, setItem: (_: string, v: string) => { value = v; } });
    try {
      expect(readTarget()).toBe('improve');
      saveTarget('excellent');
      expect(readTarget()).toBe('excellent');
    } finally { vi.unstubAllGlobals(); }
  });
});
