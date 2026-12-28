import { describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { markShieldPlayed, planToday } from './trainingToday';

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

  it('offers unfinished daily drills and resets the queue on the next local day', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 1, 15, 12));
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) });
    try {
      const now = Date.now();
      const sets = [
        { id: 1, cycles: [{ last_played: null }] },
        { id: 2, cycles: [{ last_played: now }, { last_played: null }] },
      ];
      const data = { ...source(), woodpeckerSets: async () => sets, blunderShield: async () => [{}] } as unknown as AppSource;
      expect(await planToday(data)).toMatchObject({ shieldDue: true, woodpeckerDue: [sets[0]] });
      markShieldPlayed();
      expect((await planToday(data)).shieldDue).toBe(false);
      vi.setSystemTime(new Date(2026, 1, 16, 0));
      expect(await planToday(data)).toMatchObject({ shieldDue: true, woodpeckerDue: sets });
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });

  it('keeps the rest of Today available if a local drill cannot load', async () => {
    const fail = async () => { throw new Error('archive busy'); };
    const plan = await planToday({ ...source(), woodpeckerSets: fail, blunderShield: fail } as unknown as AppSource);
    expect(plan).toMatchObject({ shieldDue: false, woodpeckerDue: [], reviewCount: 2 });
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

  it('tells the coach what is in the session, and never works on a theme that teaches nothing', async () => {
    const puzzle = (id: string, themes: string[], origin: object | null = null) =>
      ({ id, themes, origin, source: 'lichess_starter', rating: 1000, popularity: 1, moves: ['e2e4'] });
    const plan = await planToday({
      ...source(),
      listPuzzles: async (query: { unscheduled?: boolean; source?: string }) => query.unscheduled
        ? [puzzle('a', ['short', 'pin']), puzzle('b', ['short', 'fork'])]
        : query.source === 'game' ? [puzzle('mine', [], { game_id: 'g', opponent: 'Rival' })] : [puzzle('back', [])],
      puzzleThemeRates: async () => [{ theme: 'short', attempts: 9, solved: 0, rate: 0 }, { theme: 'fork', attempts: 4, solved: 1, rate: 0.25 }],
      puzzleStats: async () => ({ rating: { rating: 1000 }, attempts: 12, solved: 4, rated_attempts: 12, current_streak: 0 }),
    } as unknown as AppSource);
    expect(plan.coach).toEqual({
      attempts: 12, due: 2, mistakes: 1, opponent: 'Rival', weak: 'fork', lesson: true, endgame: false, waiting: false, focus: false,
    });
    expect(plan.exercises.find((item) => item.kind === 'puzzle' && item.reason === 'weak')).toMatchObject({ puzzle: { id: 'b' } });
  });
});
