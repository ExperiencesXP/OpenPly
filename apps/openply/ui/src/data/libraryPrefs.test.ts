import { afterEach, expect, it, vi } from 'vitest';
import { readSpoilerFreeLibrary, writeSpoilerFreeLibrary } from './libraryPrefs';

afterEach(() => vi.unstubAllGlobals());

it('remembers the spoiler-free library, off by default', () => {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
    removeItem: (k: string) => values.delete(k),
  });
  expect(readSpoilerFreeLibrary()).toBe(false);
  writeSpoilerFreeLibrary(true);
  expect(readSpoilerFreeLibrary()).toBe(true);
  writeSpoilerFreeLibrary(false);
  expect(readSpoilerFreeLibrary()).toBe(false);
});

it('falls back to off when storage is blocked', () => {
  const blocked = () => { throw new Error('blocked'); };
  vi.stubGlobal('localStorage', { getItem: blocked, setItem: blocked, removeItem: blocked });
  expect(() => writeSpoilerFreeLibrary(true)).not.toThrow();
  expect(readSpoilerFreeLibrary()).toBe(false);
});
