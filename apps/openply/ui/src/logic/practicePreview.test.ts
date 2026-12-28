import { describe, expect, it } from 'vitest';
import type { TablebaseMove, TablebaseResponse } from '../data/appTypes';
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
});
