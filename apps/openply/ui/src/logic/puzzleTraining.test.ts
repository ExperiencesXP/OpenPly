import { describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { PreviewPuzzleStore } from '../data/previewPuzzles';
import { planToday } from './trainingToday';
import { playPuzzleMove, retryDecision, startPuzzle } from './puzzles';

function archive(store: PreviewPuzzleStore) {
  return {
    listPuzzles: store.list.bind(store),
    puzzleHistory: store.history.bind(store),
    puzzleStats: store.stats.bind(store),
    puzzleThemeRates: store.themeRates.bind(store),
    practiceRepertoires: async () => [],
    practiceLessons: async () => [],
    practiceOverview: async () => ({ progress: [] }),
    getInsights: async () => ({ claims: [] }),
  } as unknown as AppSource;
}

describe('Today with the offline starter archive', () => {
  it('fills a fresh session and separates targeted practice from scheduled recall', async () => {
    vi.useFakeTimers();
    try {
      const store = new PreviewPuzzleStore();
      const source = archive(store);
      const first = await planToday(source);
      const ids = first.exercises.flatMap(item => item.kind === 'puzzle' ? [item.puzzle.id] : []);
      expect(new Set(ids).size).toBe(6);
      expect(first.exercises.at(-1)).toMatchObject({ reason: 'wildcard' });
      const id = ids[0]!;
      const { due_at } = await store.record(id, false, 'today');
      const later = await planToday(source);
      expect(later.exercises.some(item => item.kind === 'puzzle' && item.puzzle.id === id)).toBe(false);
      expect(later.exercises.some(item => item.kind === 'puzzle' && item.reason === 'weak')).toBe(true);
      vi.setSystemTime(due_at!);
      const due = await planToday(source);
      expect(due.exercises.filter(item => item.kind === 'puzzle' && item.puzzle.id === id))
        .toMatchObject([{ reason: 'due' }]);
      await store.record(id, true, 'today');
      vi.advanceTimersByTime(2 * 86_400_000);
      expect((await planToday(source)).streak).toBe(1);
      expect(await store.list({ id, due_before: Date.now(), limit: 1 })).toEqual([]);
    } finally { vi.useRealTimers(); }
  });

  it('picks fresh puzzles by the rating only once a rated attempt has set it', async () => {
    const store = new PreviewPuzzleStore();
    const nearest = async (target: number) => {
      const { exercises } = await planToday(archive(store));
      const fresh = exercises.flatMap(item => item.kind === 'puzzle' && item.reason === 'wildcard' ? [item.puzzle.rating] : []);
      return Math.abs(fresh[0]! - target) < 200;
    };
    const [sample] = await store.list({ limit: 1 });
    await store.record(sample!.id, true, 'today', false);
    expect(await nearest(1000)).toBe(true);
    await store.record(sample!.id, true, 'today', true);
    expect(await nearest(1500)).toBe(true);
  });

  it('shows a real mating reply and returns to the decision without revealing the solution', async () => {
    const [sample] = await new PreviewPuzzleStore().list({ limit: 1 });
    const start = startPuzzle({ ...sample!, convention: 'solver-first', moves: ['e2e4'],
      fen: 'rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2' });
    const miss = playPuzzleMove(start, 'g2g4');
    expect(miss.message).toContain('Qh4#');
    expect(retryDecision(miss)).toMatchObject({ fen: start.fen, status: 'active' });
  });
});
