import { describe, expect, it, vi } from 'vitest';
import type { PracticeGameInput, TablebaseMove, TablebaseResponse } from '../data/appTypes';
import type { Game } from '../data/types';
import { PracticePreviewStore } from './practicePreview';

const move = (uci: string, category: string, dtm: number | null, dtz: number | null): TablebaseMove =>
  ({ uci, san: uci, category, dtm, dtz, checkmate: false });
const position = (category: string, moves: TablebaseMove[]): TablebaseResponse =>
  ({ category, dtm: null, dtz: null, checkmate: false, stalemate: false, insufficient_material: false, moves });

describe('browser preview, like the desktop app', () => {
  const store = new PracticePreviewStore(async () => []);

  it('ranks the result first and makes no claim from an unknown mate distance', async () => {
    const won = position('win', [
      move('a1b1', 'blessed-loss', -10, -2), move('a1a2', 'loss', null, -40), move('a1e1', 'loss', -24, -6),
    ]);
    expect((await store.practiceBestDefence(won))?.uci).toBe('a1e1');
    expect(await store.practiceJudge(won, 'a1a2', { kind: 'win' })).toMatchObject({ keeps_result: true, dtm_cost: null, dtz_cost: 34 });
    const byDtz = position('win', [
      move('a1e1', 'loss', -30, -2), move('a1b1', 'loss', -10, -10), move('a1a2', 'loss', null, -20),
    ]);
    expect(await store.practiceJudge(byDtz, 'a1e1', { kind: 'win' })).toMatchObject({ best_uci: 'a1e1', dtm_cost: null, dtz_cost: 0 });
    const saved = position('blessed-loss', [move('f3e3', 'win', 90, 90), move('f3g3', 'cursed-win', 60, 60)]);
    expect((await store.practiceBestDefence(saved))?.uci).toBe('f3g3');
    expect((await store.practiceJudge(saved, 'f3g3', { kind: 'draw' })).keeps_result).toBe(true);
  });

  it('keeps a repertoire per colour', async () => {
    const pgn = '[Event "Line"]\n[Result "1-0"]\n\n1. e4 e5 1-0';
    const white = await store.practiceImportRepertoire('My lines', 'w', pgn, 12);
    const black = await store.practiceImportRepertoire('My lines', 'b', pgn, 12);
    await store.practiceImportRepertoire('My lines', 'w', pgn, 12);
    expect(black.id).not.toBe(white.id);
    expect(await store.practiceRepertoires()).toHaveLength(2);
  });

  it('renames and deletes repertoires while keeping colour rules and clearing reviews', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(1_000_000);
      const local = new PracticePreviewStore(async () => []);
      const pgn = '[Event "Line"]\n[Result "1-0"]\n\n1. e4 e5 1-0';
      const whiteA = await local.practiceImportRepertoire('Italian', 'w', pgn, 12);
      const whiteB = await local.practiceImportRepertoire('London', 'w', pgn, 12);
      const black = await local.practiceImportRepertoire('Sicilian', 'b', pgn, 12);
      const fen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
      expect(await local.practiceReviewMove(whiteA.id, fen, 'e2e4', false)).toMatchObject({ lapses: 1 });
      await local.practiceReviewMove(black.id, fen, 'e7e5', false);

      await expect(local.practiceRenameRepertoire(whiteA.id, '   ')).rejects.toThrow(/empty/);
      await expect(local.practiceRenameRepertoire(whiteA.id, 'é'.repeat(81))).rejects.toThrow(/80/);
      await expect(local.practiceRenameRepertoire(whiteA.id, 'london')).rejects.toThrow(/already exists/);
      await expect(local.practiceRenameRepertoire('missing', 'Ruy')).rejects.toThrow(/unknown/);

      // White and Black may share a name, and renaming keeps id + reviews attached.
      const renamed = await local.practiceRenameRepertoire(whiteA.id, '  Sicilian ');
      expect(renamed.id).toBe(whiteA.id);
      expect(renamed.name).toBe('Sicilian');
      expect((await local.practiceRenameRepertoire(whiteA.id, 'sicilian')).name).toBe('sicilian');
      vi.setSystemTime(1_000_000 + 600_000);
      expect(await local.practiceDueReviews(whiteA.id)).toHaveLength(1);
      expect(await local.practiceDueReviews(black.id)).toHaveLength(1);

      expect(await local.practiceDeleteRepertoire(whiteA.id)).toBe(true);
      expect(await local.practiceDeleteRepertoire(whiteA.id)).toBe(false);
      expect(await local.practiceDueReviews(whiteA.id)).toHaveLength(0);
      expect(await local.practiceDueReviews(black.id)).toHaveLength(1);
      // A late review for the deleted repertoire is refused instead of leaving an orphan.
      await expect(local.practiceReviewMove(whiteA.id, fen, 'e2e4', true)).rejects.toThrow(/unknown/);
      expect(await local.practiceDueReviews(whiteA.id)).toHaveLength(0);
      expect(await local.practiceRepertoires()).toHaveLength(2);

      // The old name is free again, and using it does not replace the renamed repertoire.
      const italian = await local.practiceImportRepertoire('London', 'w', pgn, 12);
      expect(italian.id).toBe(whiteB.id);
      await local.practiceRenameRepertoire(whiteB.id, 'Systems');
      const again = await local.practiceImportRepertoire('London', 'w', pgn, 12);
      expect((await local.practiceRepertoires()).map((item) => item.name).sort()).toEqual(['London', 'Sicilian', 'Systems']);
      await local.practiceDeleteRepertoire(again.id);

      // Deleting the last repertoire keeps the list empty (does not re-seed).
      await local.practiceDeleteRepertoire(whiteB.id);
      await local.practiceDeleteRepertoire(black.id);
      expect(await local.practiceRepertoires()).toHaveLength(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it('saves a finished practice game under the id its mini review carries', async () => {
    const saved: Game[] = [];
    const store = new PracticePreviewStore(async () => [], undefined, (game) => { saved.push(game); });
    const input: PracticeGameInput = {
      initial_fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
      user_color: 'b',
      result: '*',
      started_at: 12345,
      moves: [
        { ply: 1, san: 'e4', uci: 'e2e4', fen_after: '', clock_ms: null, think_ms: null },
        { ply: 2, san: 'e5', uci: 'e7e5', fen_after: '', clock_ms: null, think_ms: null },
      ],
      opponent_name: 'Stockfish 1200',
      opponent_rating: 1200,
    };
    const review = await store.practiceFinish(input, []);
    expect(saved).toHaveLength(1);
    expect(saved[0]).toMatchObject({
      id: review.game_id,
      platform: 'practice',
      user_color: 'b',
      tags: ['practice'],
    });
    expect(saved[0]?.white).toMatchObject({ name: 'Stockfish 1200', rating: 1200 });
    expect(saved[0]?.black).toMatchObject({ name: 'You' });
    expect(saved[0]?.moves.map((move) => move.san)).toEqual(['e4', 'e5']);
  });
});
