import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { DEFAULT_OPPONENT, engineOpponent, readPracticeOpponent, writePracticeOpponent } from './practicePrefs';

let values: Map<string, string>;
beforeEach(() => {
  values = new Map();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
  });
});
afterEach(() => vi.unstubAllGlobals());

it('remembers the practice opponent', () => {
  expect(readPracticeOpponent()).toEqual(DEFAULT_OPPONENT);
  const chosen = { ...DEFAULT_OPPONENT, opponent: 'stockfish' as const, mode: 'skill' as const, skill: 4, thinking: 'depth' as const, depth: 9 };
  writePracticeOpponent(chosen);
  expect(readPracticeOpponent()).toEqual(chosen);
});

it('replaces only the damaged parts of a stored choice', () => {
  values.set('openply.practice.opponent', '{"opponent":"stockfish","elo":"strong","timeMs":9999999,"depth":-4,"mode":"x"}');
  expect(readPracticeOpponent()).toEqual({ ...DEFAULT_OPPONENT, opponent: 'stockfish', timeMs: 10_000, depth: 1 });
  for (const broken of ['not json', 'null', '7']) {
    values.set('openply.practice.opponent', broken);
    expect(readPracticeOpponent()).toEqual(DEFAULT_OPPONENT);
  }
  const blocked = () => { throw new Error('blocked'); };
  vi.stubGlobal('localStorage', { getItem: blocked, setItem: blocked });
  expect(() => writePracticeOpponent(DEFAULT_OPPONENT)).not.toThrow();
  expect(readPracticeOpponent()).toEqual(DEFAULT_OPPONENT);
});

it('plays only at a strength the engine offers', () => {
  const prefs = { ...DEFAULT_OPPONENT, elo: 900, skill: 7 };
  const both = { elo: [1320, 3190] as [number, number], skill: [0, 20] as [number, number] };
  expect(engineOpponent(prefs, both).strength).toEqual({ kind: 'elo', value: 1320 });
  expect(engineOpponent({ ...prefs, mode: 'skill' }, both).strength).toEqual({ kind: 'skill', value: 7 });
  expect(engineOpponent({ ...prefs, mode: 'full' }, both).strength).toEqual({ kind: 'full' });
  expect(engineOpponent(prefs, { elo: null, skill: [0, 20] }).strength).toEqual({ kind: 'skill', value: 7 });
  expect(engineOpponent(prefs, { elo: null, skill: null }).strength).toEqual({ kind: 'full' });
  expect(engineOpponent(prefs, null).strength).toEqual({ kind: 'elo', value: 900 });
  expect(engineOpponent(prefs, both).thinking).toEqual({ kind: 'time_ms', value: 1000 });
  expect(engineOpponent({ ...prefs, thinking: 'depth' }, both).thinking).toEqual({ kind: 'depth', value: 12 });
});
