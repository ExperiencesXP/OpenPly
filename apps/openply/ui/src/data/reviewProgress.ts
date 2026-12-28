import type { ReviewProgress, ReviewStatus } from '../logic/reviewProgress';

const KEY = 'openply.review-progress.v1';

const VALID_STATUS = new Set<ReviewStatus>(['unreviewed', 'in_review', 'reviewed']);

function isReviewProgress(value: unknown): value is ReviewProgress {
  if (typeof value !== 'object' || value === null) return false;
  const p = value as Partial<ReviewProgress>;
  return (
    typeof p.gameId === 'string' &&
    typeof p.status === 'string' &&
    VALID_STATUS.has(p.status as ReviewStatus) &&
    typeof p.keyMomentsTotal === 'number' &&
    Array.isArray(p.examinedPlies) &&
    p.examinedPlies.every((n) => typeof n === 'number' && Number.isSafeInteger(n) && n >= 0) &&
    Array.isArray(p.examinedVariations) &&
    p.examinedVariations.every((s) => typeof s === 'string') &&
    Array.isArray(p.examinedExplanations) &&
    p.examinedExplanations.every((n) => typeof n === 'number' && Number.isSafeInteger(n) && n >= 0) &&
    (p.lastPly === undefined || p.lastPly === null || (typeof p.lastPly === 'number' && Number.isSafeInteger(p.lastPly) && p.lastPly >= 0)) &&
    typeof p.updatedAt === 'number'
  );
}

export interface ReviewProgressStore {
  get(gameId: string): Promise<ReviewProgress | null>;
  list(): Promise<ReviewProgress[]>;
  save(progress: ReviewProgress): Promise<void>;
  reset(gameId: string): Promise<void>;
}

type Listener = (gameId: string, progress: ReviewProgress | null) => void;

let archive: ReviewProgressStore | null = null;
const cache = new Map<string, ReviewProgress>();
const listeners = new Set<Listener>();
let ready: Promise<void> = Promise.resolve();
let saving: Promise<void> = Promise.resolve();
let reportError: (error: unknown) => void = () => {};

function readLocalMap(): Map<string, ReviewProgress> {
  const out = new Map<string, ReviewProgress>();
  if (typeof localStorage === 'undefined') return out;
  const raw = localStorage.getItem(KEY);
  if (!raw) return out;
  try {
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      for (const item of parsed) {
        if (isReviewProgress(item)) out.set(item.gameId, item);
      }
    }
  } catch {
    /* ignore corrupt storage */
  }
  return out;
}

function writeLocalMap(map: Map<string, ReviewProgress>): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(KEY, JSON.stringify([...map.values()]));
  } catch {
    /* ignore storage quota errors */
  }
}

function notify(gameId: string, progress: ReviewProgress | null): void {
  for (const fn of listeners) fn(gameId, progress);
}

export function subscribeReviewProgress(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function readReviewProgress(gameId: string): ReviewProgress | null {
  if (archive) return cache.get(gameId) ?? null;
  return readLocalMap().get(gameId) ?? null;
}

export function readAllReviewProgress(): ReviewProgress[] {
  if (archive) return [...cache.values()];
  return [...readLocalMap().values()];
}

export function writeReviewProgress(progress: ReviewProgress): void {
  const copy: ReviewProgress = {
    ...progress,
    examinedPlies: progress.examinedPlies.slice(),
    examinedVariations: progress.examinedVariations.slice(),
    examinedExplanations: progress.examinedExplanations.slice(),
  };
  if (!archive) {
    const map = readLocalMap();
    map.set(copy.gameId, copy);
    writeLocalMap(map);
    notify(copy.gameId, copy);
    return;
  }
  const store = archive;
  cache.set(copy.gameId, copy);
  notify(copy.gameId, copy);
  saving = saving.then(() => store.save(copy)).catch((error: unknown) => reportError(error));
}

export function clearReviewProgress(gameId: string): void {
  // Also with an archive: what could not be moved into it would come back at the next start.
  const local = readLocalMap();
  if (local.delete(gameId)) writeLocalMap(local);
  if (!archive) {
    notify(gameId, null);
    return;
  }
  const store = archive;
  cache.delete(gameId);
  notify(gameId, null);
  saving = saving.then(() => store.reset(gameId)).catch((error: unknown) => reportError(error));
}

export function connectReviewProgress(
  store: ReviewProgressStore,
  onError: (error: unknown) => void = () => {},
): Promise<void> {
  reportError = onError;
  ready = (async () => {
    let stored: ReviewProgress[];
    try {
      stored = (await store.list()).filter(isReviewProgress);
    } catch (error) {
      archive = null;
      onError(error);
      return;
    }
    cache.clear();
    for (const item of stored) cache.set(item.gameId, item);
    archive = store;
    const local = readLocalMap();
    // Also a newer review of a game the archive has: it was written while the archive was out of reach.
    const missing = [...local.values()].filter((item) => {
      const kept = cache.get(item.gameId);
      return !kept || item.updatedAt > kept.updatedAt;
    });
    for (const item of missing) cache.set(item.gameId, item);
    let keep = false;
    for (const item of missing) {
      // Changed or reset since: that change has its own write.
      if (cache.get(item.gameId) !== item) {
        keep = true;
        continue;
      }
      try {
        await store.save(item);
      } catch (error) {
        keep = true;
        onError(error);
      }
    }
    // The local copy is the only one of a review that was not saved. The next start tries again
    // and skips what the archive has by then.
    if (local.size > 0 && !keep && typeof localStorage !== 'undefined') {
      try {
        localStorage.removeItem(KEY);
      } catch {
        /* ignore */
      }
    }
  })();
  return ready;
}

export function flushReviewProgress(): Promise<void> {
  return saving;
}

export function resetReviewProgressStore(): void {
  archive = null;
  cache.clear();
  listeners.clear();
  ready = Promise.resolve();
  saving = Promise.resolve();
  reportError = () => {};
}
