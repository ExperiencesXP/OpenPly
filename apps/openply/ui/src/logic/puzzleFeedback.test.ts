import { afterEach, expect, it, vi } from 'vitest';
import { comboLabel } from './puzzleFeedback';

afterEach(() => vi.unstubAllGlobals());

it('replaces an unreadable best streak and keeps a readable one', () => {
  const stored = new Map([['openply.puzzleBest', 'NaN']]);
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  });
  comboLabel(3);
  expect(stored.get('openply.puzzleBest')).toBe('3');
  expect(comboLabel(1)).toContain('3');
  expect(stored.get('openply.puzzleBest')).toBe('3');
});
