import { afterEach, expect, it, vi } from 'vitest';
import { readReviewBookmarks, writeReviewBookmarks, type ReviewBookmark } from './reviewBookmarks';

afterEach(() => vi.unstubAllGlobals());

it('persists the game, exact ply and note across reads, including the start position', () => {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
  });
  const bookmarks = [
    { gameId: 'lichess:game1', ply: 0, position: 'Start position', game: 'White – Black', note: 'Try the queen trade' },
    { gameId: 'chesscom:game2', ply: 15, position: 'Ply 15 · Qd2', game: 'Alice – Bob', note: 'Was Qd2 forced?' },
  ];
  expect(readReviewBookmarks()).toEqual([]);
  writeReviewBookmarks(bookmarks);
  expect(readReviewBookmarks()).toEqual(bookmarks);
  writeReviewBookmarks(bookmarks.slice(1));
  expect(readReviewBookmarks()).toEqual(bookmarks.slice(1));
});

it('persists named variation branches with per-move notes alongside position notes', () => {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
  });
  const bookmarks: ReviewBookmark[] = [
    {
      gameId: 'lichess:game1',
      ply: 4,
      position: 'Ply 4 · Nc6',
      game: 'White – Black',
      note: 'Main tactical fork',
      branches: [
        {
          id: 'br-1',
          name: 'Italian try',
          rootFen: 'r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3',
          createdAt: 1700000000000,
          moves: [
            {
              id: 'n-1',
              uci: 'f1c4',
              san: 'Bc4',
              fen: 'r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3',
              note: 'Targets f7 immediately',
              children: [
                {
                  id: 'n-2',
                  uci: 'f8c5',
                  san: 'Bc5',
                  fen: 'r1bqk1nr/pppp1ppp/2n5/2b1p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4',
                  note: 'Giuoco Piano',
                  children: [],
                },
              ],
            },
          ],
        },
      ],
    },
  ];
  writeReviewBookmarks(bookmarks);
  expect(readReviewBookmarks()).toEqual(bookmarks);
});
