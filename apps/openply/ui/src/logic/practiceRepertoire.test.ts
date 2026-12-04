import { describe, expect, it, vi } from 'vitest';
import type { AppSource, OpeningRepertoire, RepertoireMoveStat } from '../data/appTypes';
import { RepertoireDrill, repertoireScore } from './practiceRepertoire';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -';
const AFTER_E4 = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -';
const AFTER_E4_E5 = 'rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq -';
const stat = (uci: string, san: string, games = 2): RepertoireMoveStat => ({
  uci,
  san,
  games,
  wins: 1,
  draws: 1,
  losses: 0,
  book_weight: 0,
});
const repertoire: OpeningRepertoire = {
  id: 'repertoire:test',
  name: 'Main line',
  color: 'w',
  source: 'games',
  max_plies: 12,
  updated_at: 0,
  positions: [
    { fen: START, moves: [stat('e2e4', 'e4')] },
    { fen: AFTER_E4, moves: [stat('e7e5', 'e5', 3), stat('c7c5', 'c5', 1)] },
    { fen: AFTER_E4_E5, moves: [stat('g1f3', 'Nf3')] },
  ],
};

function source(): AppSource {
  return {
    practiceReviewMove: vi.fn(async () => ({ due_at: 0, interval_days: 1, ease: 2.5, repetitions: 1, lapses: 0 })),
  } as unknown as AppSource;
}

describe('RepertoireDrill', () => {
  it('drills two prepared moves with a frequency-weighted opponent reply', async () => {
    const backend = source();
    const drill = new RepertoireDrill(backend, repertoire, 3);
    expect(drill.expected?.uci).toBe('e2e4');
    expect(await drill.play('e2e4')).toBe(true);
    expect(backend.practiceReviewMove).toHaveBeenCalledWith(repertoire.id, START, 'e2e4', true);
    expect((await drill.respond())?.uci).toBe('e7e5');
    expect(drill.expected?.uci).toBe('g1f3');
    expect(await drill.play('g1f3')).toBe(true);
    expect(drill.moves.map((move) => move.uci)).toEqual(['e2e4', 'e7e5', 'g1f3']);
  });

  it('waits for the opponent to open as White when practising Black', async () => {
    const backend = source();
    const drill = new RepertoireDrill(backend, { ...repertoire, color: 'b' });
    expect(drill.awaitingOpponent).toBe(true);
    expect(drill.expected).toBeNull();
    expect((await drill.respond())?.san).toBe('e4');
    expect(drill.expected?.uci).toBe('e7e5');
    expect(backend.practiceReviewMove).not.toHaveBeenCalled();
    expect(await drill.play('e7e5')).toBe(true);
    expect((await drill.respond())?.san).toBe('Nf3');
    expect(drill.complete).toBe(true);
  });

  it('requeues a mistake without changing the board', async () => {
    const backend = source();
    const drill = new RepertoireDrill(backend, repertoire);
    expect(await drill.play('d2d4')).toBe(false);
    expect(drill.moves).toHaveLength(0);
    expect(drill.fen).toContain(' w KQkq - 0 1');
    expect(drill.mistakes).toBe(1);
    expect(drill.feedback).toContain('re-queued');
    expect(backend.practiceReviewMove).toHaveBeenCalledWith(repertoire.id, START, 'e2e4', false);
  });

  it('exposes explorer-lite frequency and score for any recorded position', () => {
    const drill = new RepertoireDrill(source(), repertoire);
    expect(drill.statsAt(AFTER_E4).map((move) => move.uci)).toEqual(['e7e5', 'c7c5']);
    expect(repertoireScore(stat('e2e4', 'e4'))).toBe(0.75);
  });

  it('opens a study repertoire at its custom starting position', async () => {
    const drill = new RepertoireDrill(source(), {
      ...repertoire,
      color: 'b',
      initial_fen: `${AFTER_E4} 0 1`,
    });
    expect(drill.expected?.uci).toBe('e7e5');
    expect(await drill.play('e7e5')).toBe(true);
    expect((await drill.respond())?.uci).toBe('g1f3');
    expect(drill.complete).toBe(true);
  });
});
