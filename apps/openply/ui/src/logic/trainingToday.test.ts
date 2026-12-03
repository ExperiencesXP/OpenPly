import { describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { planToday } from './trainingToday';

const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

describe('daily training', () => {
  function source() {
    return {
      practiceRepertoires: vi.fn(async () => [{ id: 'rep', color: 'w' }]),
      practiceDueReviews: vi.fn(async () => [{ fen, uci: 'e2e4' }, { fen, uci: 'd2d4' }]),
      listPuzzles: vi.fn(async () => [{ id: 'older', origin: { game_id: 'other' } }, { id: 'focus', origin: { game_id: 'example' } }]),
      practiceLessons: async () => [
        { id: 'queens', category: 'basic_mates' },
        { id: 'opposition', category: 'pawn_endings' },
        { id: 'already-mastered', category: 'rook_endings' },
      ],
      practiceOverview: async () => ({ progress: [{ lesson_id: 'already-mastered', completions: 1 }] }),
      getInsights: async () => ({ claims: [] }),
    };
  }

  it('mixes existing work and groups multiple accepted moves at one due position', async () => {
    const data = source();
    const plan = await planToday(data as unknown as AppSource);
    expect(plan).toMatchObject({ reviewCount: 2, puzzleCount: 2, lessonCount: 2 });
    expect(plan.exercises.map((item) => item.kind)).toEqual(['repertoire', 'puzzle', 'lesson', 'puzzle']);
    expect(data.practiceDueReviews).toHaveBeenCalledWith('rep');
    expect(data.listPuzzles).toHaveBeenCalledWith(expect.objectContaining({ source: 'game', include_unseen: true }));
  });

  it('starts from the requested position and prioritises evidence and relevant lessons', async () => {
    const plan = await planToday(source() as unknown as AppSource, {
      title: 'Convert the advantage', phase: 'endgame', gameIds: ['example'], position: { fen, color: 'w' },
    });
    expect(plan.focusMatched).toBe(true);
    expect(plan.exercises.slice(0, 4)).toMatchObject([
      { kind: 'position', fen }, { kind: 'repertoire' },
      { kind: 'puzzle', puzzle: { id: 'focus' } }, { kind: 'lesson', lesson: { id: 'opposition' } },
    ]);
  });
});
