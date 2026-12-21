import type { DecisionEntry } from '../logic/decisionJournal';

const KEY = 'openply.decision-journal.v1';

function isDecisionEntry(value: unknown): value is DecisionEntry {
  if (typeof value !== 'object' || value === null) return false;
  const e = value as Partial<DecisionEntry>;
  return (
    typeof e.id === 'string' &&
    typeof e.gameId === 'string' &&
    typeof e.ply === 'number' &&
    typeof e.fen === 'string' &&
    typeof e.userEval === 'string' &&
    typeof e.candidateUci === 'string' &&
    typeof e.candidateSan === 'string' &&
    typeof e.confidence === 'number' &&
    typeof e.reasoning === 'string' &&
    Array.isArray(e.tags)
  );
}

export interface DecisionJournalStore {
  list(gameId?: string): Promise<DecisionEntry[]>;
  save(entry: DecisionEntry): Promise<void>;
  remove(id: string): Promise<void>;
}

let archive: DecisionJournalStore | null = null;
let cache: DecisionEntry[] = [];
let ready: Promise<void> = Promise.resolve();
let saving: Promise<void> = Promise.resolve();
let reportError: (error: unknown) => void = () => {};
/** Counts writes, so a re-read of the archive never replaces entries changed after it was asked for. */
let writes = 0;

function readLocal(): DecisionEntry[] {
  if (typeof localStorage === 'undefined') return [];
  const raw = localStorage.getItem(KEY);
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(isDecisionEntry) : [];
  } catch {
    return [];
  }
}

function writeLocal(items: DecisionEntry[]): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(KEY, JSON.stringify(items));
  } catch {
    /* ignore quota errors */
  }
}

function sortNewest(items: DecisionEntry[]): DecisionEntry[] {
  return items.slice().sort((a, b) => (b.createdAt - a.createdAt) || a.id.localeCompare(b.id));
}

export function readDecisionEntries(gameId?: string): DecisionEntry[] {
  const all = archive ? cache.slice() : readLocal();
  const sorted = sortNewest(all);
  return gameId ? sorted.filter((e) => e.gameId === gameId) : sorted;
}

export function writeDecisionEntry(entry: DecisionEntry): DecisionEntry[] {
  const copy: DecisionEntry = { ...entry, tags: entry.tags.slice() };
  if (!archive) {
    const existing = readLocal().filter((e) => e.id !== copy.id);
    const next = sortNewest([copy, ...existing]);
    writeLocal(next);
    return next;
  }
  const store = archive;
  cache = sortNewest([copy, ...cache.filter((e) => e.id !== copy.id)]);
  writes += 1;
  saving = saving.then(() => store.save(copy)).catch((error: unknown) => reportError(error));
  return cache.slice();
}

export function removeDecisionEntry(id: string): DecisionEntry[] {
  if (!archive) {
    const next = readLocal().filter((e) => e.id !== id);
    writeLocal(next);
    return next;
  }
  const store = archive;
  cache = cache.filter((e) => e.id !== id);
  writes += 1;
  saving = saving.then(() => store.remove(id)).catch((error: unknown) => reportError(error));
  return cache.slice();
}

/**
 * Forget the journal entries of games that were just deleted. The archive deletes them with the
 * games, so this drops them from the in-memory copy (they would keep counting in the history and
 * calibration) and then reads the archive again, which also drops any saved under another id of
 * the same game. Without an archive they are removed from localStorage.
 */
export function forgetDecisionEntriesOfGames(gameIds: readonly string[]): Promise<void> {
  const deleted = new Set(gameIds);
  const kept = (items: DecisionEntry[]) => items.filter((e) => !deleted.has(e.gameId));
  if (!archive) {
    const local = readLocal();
    const rest = kept(local);
    if (rest.length !== local.length) writeLocal(rest);
    return Promise.resolve();
  }
  const store = archive;
  cache = kept(cache);
  const asked = writes;
  saving = saving
    .then(async () => {
      const stored = kept((await store.list()).filter(isDecisionEntry));
      if (writes === asked) cache = sortNewest(stored);
    })
    // The copy has already dropped the games' entries by id; the archive no longer has them.
    .catch(() => {});
  return saving;
}

export function connectDecisionJournal(
  store: DecisionJournalStore,
  onError: (error: unknown) => void = () => {},
): Promise<void> {
  reportError = onError;
  ready = (async () => {
    let stored: DecisionEntry[];
    try {
      stored = (await store.list()).filter(isDecisionEntry);
    } catch (error) {
      archive = null;
      onError(error);
      return;
    }
    const local = readLocal();
    const seen = new Set(stored.map((e) => e.id));
    archive = store;
    cache = sortNewest(stored);
    for (const item of local) {
      if (!seen.has(item.id)) {
        cache = sortNewest([item, ...cache]);
        try {
          await store.save(item);
        } catch (error) {
          onError(error);
        }
      }
    }
    if (local.length > 0 && typeof localStorage !== 'undefined') {
      try {
        localStorage.removeItem(KEY);
      } catch {
        /* ignore */
      }
    }
  })();
  return ready;
}

export function decisionJournalReady(): Promise<void> {
  return ready;
}

export function flushDecisionJournal(): Promise<void> {
  return saving;
}

export function resetDecisionJournalStore(): void {
  archive = null;
  cache = [];
  ready = Promise.resolve();
  saving = Promise.resolve();
  reportError = () => {};
  writes = 0;
}
