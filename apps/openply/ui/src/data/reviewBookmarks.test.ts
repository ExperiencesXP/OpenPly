import { afterEach, expect, it, vi } from 'vitest';
import {
  connectReviewBookmarks,
  flushReviewBookmarks,
  readReviewBookmarks,
  resetReviewBookmarkStore,
  reviewBookmarksReady,
  writeReviewBookmarks,
  type ReviewBookmark,
  type ReviewBookmarkStore,
} from './reviewBookmarks';

afterEach(() => {
  vi.unstubAllGlobals();
  resetReviewBookmarkStore();
});

function stubStorage(initial: Record<string, string> = {}): Map<string, string> {
  const values = new Map(Object.entries(initial));
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
  return values;
}

function memoryArchive(initial: ReviewBookmark[] = []): ReviewBookmarkStore & { saved: ReviewBookmark[][] } {
  let items = initial;
  const saved: ReviewBookmark[][] = [];
  return {
    saved,
    list: async () => items,
    save: async (next) => {
      items = next;
      saved.push(next);
    },
  };
}

const bm = (gameId: string, ply: number, note = ''): ReviewBookmark => ({
  gameId,
  ply,
  position: `Ply ${ply}`,
  game: 'A – B',
  note,
});

const KEY = 'openply.review-bookmarks.v1';

it('reads and writes through the archive once connected', async () => {
  stubStorage();
  const archive = memoryArchive([bm('g1', 4, 'stored')]);
  await connectReviewBookmarks(archive);
  expect(readReviewBookmarks()).toEqual([bm('g1', 4, 'stored')]);
  writeReviewBookmarks([bm('g2', 1, 'new'), bm('g1', 4, 'stored')]);
  expect(readReviewBookmarks()[0]!.note).toBe('new');
  await flushReviewBookmarks();
  expect(archive.saved.at(-1)).toEqual([bm('g2', 1, 'new'), bm('g1', 4, 'stored')]);
});

it('migrates localStorage bookmarks into the archive once, archive copy winning', async () => {
  const values = stubStorage({ [KEY]: JSON.stringify([bm('g1', 4, 'local copy'), bm('g3', 9, 'only local')]) });
  const archive = memoryArchive([bm('g1', 4, 'archive copy')]);
  await connectReviewBookmarks(archive);
  expect(readReviewBookmarks()).toEqual([bm('g1', 4, 'archive copy'), bm('g3', 9, 'only local')]);
  expect(archive.saved).toHaveLength(1);
  expect(values.has(KEY)).toBe(false);
});

it('keeps using localStorage when the archive cannot be read', async () => {
  const values = stubStorage({ [KEY]: JSON.stringify([bm('g1', 2, 'kept')]) });
  const errors: unknown[] = [];
  await connectReviewBookmarks(
    { list: () => Promise.reject(new Error('unknown command')), save: () => Promise.resolve() },
    (e) => errors.push(e),
  );
  expect(errors).toHaveLength(1);
  expect(readReviewBookmarks()).toEqual([bm('g1', 2, 'kept')]);
  writeReviewBookmarks([]);
  expect(values.get(KEY)).toBe('[]');
});

it('reports a failed save without losing the in-memory list', async () => {
  stubStorage();
  const errors: unknown[] = [];
  await connectReviewBookmarks({ list: async () => [], save: () => Promise.reject(new Error('disk full')) }, (e) => errors.push(e));
  writeReviewBookmarks([bm('g', 1)]);
  await flushReviewBookmarks();
  expect(errors).toHaveLength(1);
  expect(readReviewBookmarks()).toEqual([bm('g', 1)]);
});

it('sets an unreadable localStorage value aside instead of throwing', async () => {
  const values = stubStorage({ [KEY]: '{not json' });
  expect(readReviewBookmarks()).toEqual([]);
  expect(values.get(`${KEY}.unreadable`)).toBe('{not json');
  await expect(reviewBookmarksReady()).resolves.toBeUndefined();
});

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
