import { afterEach, expect, it, vi } from 'vitest';
import type { ReviewProgress } from '../logic/reviewProgress';
import {
  clearReviewProgress,
  connectReviewProgress,
  flushReviewProgress,
  readAllReviewProgress,
  resetReviewProgressStore,
} from './reviewProgress';

const KEY = 'openply.review-progress.v1';

afterEach(() => {
  vi.unstubAllGlobals();
  resetReviewProgressStore();
});

const progress = (gameId: string): ReviewProgress => ({
  gameId, status: 'in_review', keyMomentsTotal: 3, examinedPlies: [4], examinedVariations: [], examinedExplanations: [], lastPly: 4, updatedAt: 1,
});

it('keeps local reviews the archive could not save and moves them at the next start', async () => {
  const values = new Map([[KEY, JSON.stringify([progress('one'), progress('two'), progress('three')])]]);
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
  const stored = new Map<string, ReviewProgress>();
  const saved: string[] = [];
  let broken = true;
  const store = {
    get: async (id: string) => stored.get(id) ?? null,
    list: async () => [...stored.values()],
    save: async (p: ReviewProgress) => {
      if (broken && p.gameId !== 'two') throw new Error('disk full');
      saved.push(p.gameId);
      stored.set(p.gameId, p);
    },
    reset: async (id: string) => void stored.delete(id),
  };
  const games = () => readAllReviewProgress().map((p) => p.gameId).sort();
  await connectReviewProgress(store);
  expect(games()).toEqual(['one', 'three', 'two']);
  expect(values.has(KEY)).toBe(true);
  // Reset by the reader meanwhile: the next start must not bring it back.
  clearReviewProgress('three');
  await flushReviewProgress();

  resetReviewProgressStore();
  broken = false;
  await connectReviewProgress(store);
  expect(games()).toEqual(['one', 'two']);
  expect(saved).toEqual(['two', 'one']);
  expect(values.has(KEY)).toBe(false);
});

it('moves a newer local review and keeps a newer stored one', async () => {
  const values = new Map([[KEY, JSON.stringify([
    { ...progress('one'), status: 'reviewed', updatedAt: 9 },
    { ...progress('two'), updatedAt: 3 },
  ])]]);
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
  const save = vi.fn(async () => {});
  await connectReviewProgress({
    get: async () => null,
    list: async () => [progress('one'), { ...progress('two'), status: 'reviewed', updatedAt: 5 }],
    save,
    reset: async () => {},
  });
  expect(readAllReviewProgress().map((p) => [p.gameId, p.status])).toEqual([['one', 'reviewed'], ['two', 'reviewed']]);
  expect(save).toHaveBeenCalledTimes(1);
  expect(values.has(KEY)).toBe(false);
});
