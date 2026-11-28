import { afterEach, expect, it, vi } from 'vitest';
import { readReviewBookmarks, writeReviewBookmarks } from './reviewBookmarks';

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
