import { afterEach, expect, it, vi } from 'vitest';
import type { DecisionEntry } from '../logic/decisionJournal';
import {
  connectDecisionJournal,
  flushDecisionJournal,
  forgetDecisionEntriesOfGames,
  readDecisionEntries,
  removeDecisionEntry,
  resetDecisionJournalStore,
  writeDecisionEntry,
} from './decisionJournal';

afterEach(() => {
  vi.unstubAllGlobals();
  resetDecisionJournalStore();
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

const entry = (id: string, gameId: string, createdAt = 1): DecisionEntry => ({
  id,
  gameId,
  ply: 3,
  fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
  color: 'w',
  userEval: 'equal',
  candidateUci: 'g1f3',
  candidateSan: 'Nf3',
  confidence: 3,
  reasoning: 'Develop first.',
  tags: [],
  missedDefense: false,
  createdAt,
  updatedAt: createdAt,
});

const KEY = 'openply.decision-journal.v1';
const ids = () => readDecisionEntries().map((e) => e.id);

it('forgets the entries of deleted games, including ones kept under another id', async () => {
  stubStorage();
  let stored = [entry('kept', 'keep', 3), entry('a', 'gone', 2), entry('b', 'other-alt-id', 1)];
  await connectDecisionJournal({
    list: async () => stored,
    save: async () => {},
    remove: async () => {},
  });
  expect(ids()).toEqual(['kept', 'a', 'b']);
  // The archive deletes the games' entries, the one kept under another id of 'other' included.
  stored = [entry('kept', 'keep', 3)];
  await forgetDecisionEntriesOfGames(['gone', 'other']);
  expect(ids()).toEqual(['kept']);
});

it('keeps an entry written while the archive is read again after a delete', async () => {
  stubStorage();
  const stored = [entry('kept', 'keep', 1), entry('a', 'gone', 2)];
  await connectDecisionJournal({ list: async () => stored, save: async () => {}, remove: async () => {} });
  const forgotten = forgetDecisionEntriesOfGames(['gone']);
  expect(ids()).toEqual(['kept']);
  writeDecisionEntry(entry('new', 'keep', 5));
  await forgotten;
  await flushDecisionJournal();
  expect(ids()).toEqual(['new', 'kept']);
});

it('forgets the entries of deleted games in localStorage without an archive', async () => {
  const values = stubStorage({ [KEY]: JSON.stringify([entry('kept', 'keep'), entry('a', 'gone')]) });
  await forgetDecisionEntriesOfGames(['gone']);
  expect(JSON.parse(values.get(KEY) ?? '[]').map((e: DecisionEntry) => e.id)).toEqual(['kept']);
});

it('keeps local entries the archive could not save and moves them at the next start', async () => {
  const values = stubStorage({ [KEY]: JSON.stringify([entry('a', 'one', 2), entry('b', 'two', 1), entry('c', 'three', 0)]) });
  const stored = new Map<string, DecisionEntry>();
  const saved: string[] = [];
  let broken = true;
  const store = {
    list: async () => [...stored.values()],
    save: async (e: DecisionEntry) => {
      if (broken && e.id !== 'b') throw new Error('disk full');
      saved.push(e.id);
      stored.set(e.id, e);
    },
    remove: async (id: string) => void stored.delete(id),
  };
  const errors = vi.fn();
  await connectDecisionJournal(store, errors);
  expect(errors).toHaveBeenCalledTimes(2);
  expect(ids()).toEqual(['a', 'b', 'c']);
  expect(values.has(KEY)).toBe(true);
  // Deleted by the reader meanwhile: the next start must not bring it back.
  removeDecisionEntry('c');
  await flushDecisionJournal();

  resetDecisionJournalStore();
  broken = false;
  await connectDecisionJournal(store);
  expect(ids()).toEqual(['a', 'b']);
  expect(saved).toEqual(['b', 'a']);
  expect(values.has(KEY)).toBe(false);
});

it('moves a newer local version of an entry and keeps a newer stored one', async () => {
  const values = stubStorage({ [KEY]: JSON.stringify([
    { ...entry('a', 'one', 2), updatedAt: 9, reasoning: 'Newer here.' },
    { ...entry('b', 'two', 1), updatedAt: 3, reasoning: 'Older here.' },
  ]) });
  const stored = [entry('a', 'one', 2), { ...entry('b', 'two', 1), updatedAt: 5 }];
  const save = vi.fn(async () => {});
  await connectDecisionJournal({ list: async () => stored, save, remove: async () => {} });
  expect(readDecisionEntries().map((e) => [e.id, e.reasoning])).toEqual([['a', 'Newer here.'], ['b', 'Develop first.']]);
  expect(save).toHaveBeenCalledTimes(1);
  expect(values.has(KEY)).toBe(false);
});
