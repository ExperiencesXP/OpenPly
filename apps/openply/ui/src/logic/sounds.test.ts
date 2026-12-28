import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { START_FEN } from './analysisTree';
import { playUci } from '../data/chessutil';

/** The notes started, as the first frequency of each sound, and those cut off before their end. */
let started: number[];
let cut: number;
let now: number;
let visible: boolean;
let sounds: typeof import('./sounds');

class FakeAudio {
  currentTime = 0;
  destination = {};
  resume = () => Promise.resolve();
  createGain = () => ({ gain: { setValueAtTime: vi.fn(), exponentialRampToValueAtTime: vi.fn() }, connect: (to: unknown) => to });
  createOscillator = () => {
    let stops = 0;
    return {
      frequency: { setValueAtTime: (value: number) => started.push(value), exponentialRampToValueAtTime: vi.fn() },
      connect: (to: unknown) => to,
      start: vi.fn(),
      stop: () => { if (++stops > 1) cut++; },
    };
  };
}

beforeEach(async () => {
  started = [];
  cut = 0;
  now = 1000;
  visible = true;
  const stored = new Map<string, string>();
  vi.stubGlobal('AudioContext', FakeAudio);
  vi.stubGlobal('performance', { now: () => now });
  vi.stubGlobal('localStorage', { getItem: (k: string) => stored.get(k) ?? null, setItem: (k: string, v: string) => stored.set(k, v) });
  vi.resetModules();
  sounds = await import('./sounds');
});
afterEach(() => vi.unstubAllGlobals());

const board = () => new sounds.BoardSounds({ getClientRects: () => (visible ? [{}] : []) } as unknown as HTMLElement);
const after = (fen: string, uci: string) => playUci(fen, uci)!.chess.fen();
const pair = (uci: string) => [uci.slice(0, 2), uci.slice(2, 4)];
const cue = (fen: string, uci: string) => sounds.moveCue(fen, after(fen, uci), pair(uci));

it('names a move by what it does', () => {
  expect(cue(START_FEN, 'e2e4')).toBe('move');
  expect(cue('4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1', 'e4d5')).toBe('capture');
  expect(cue('4k3/8/8/8/8/8/8/R3K3 w - - 0 1', 'a1a8')).toBe('check');
  expect(cue('6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1', 'a1a8')).toBe('end');
  expect(cue('7k/4P3/8/8/8/8/8/4K3 w - - 0 1', 'e7e8r')).toBe('check');
  expect(cue('r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1', 'e1g1')).toBe('move');
});

it('has no sound for a step back, a jump or another game', () => {
  const e4 = after(START_FEN, 'e2e4');
  const e5 = after(e4, 'e7e5');
  expect(sounds.moveCue(e4, START_FEN, null)).toBeNull();
  expect(sounds.moveCue(e5, e4, pair('e2e4'))).toBeNull();
  expect(sounds.moveCue(START_FEN, e5, pair('e7e5'))).toBeNull();
  expect(sounds.moveCue('', e4, pair('e2e4'))).toBeNull();
});

it('is silent until it is turned on, and at volume 0', () => {
  const e4 = after(START_FEN, 'e2e4');
  const b = board();
  b.show(START_FEN, null);
  b.show(e4, pair('e2e4'));
  sounds.setSounds(true, 0);
  now += 1000;
  b.show(after(e4, 'e7e5'), pair('e7e5'));
  expect(started).toEqual([]);
  sounds.setSounds(true, 50);
  now += 1000;
  b.show(after(after(e4, 'e7e5'), 'g1f3'), pair('g1f3'));
  expect(started).toHaveLength(1);
});

it('sounds once for a move the user makes, and once for the reply shown with it', () => {
  sounds.setSounds(true, 50);
  const b = board();
  b.show(START_FEN, null);
  b.userMove('e2e4');
  expect(started).toHaveLength(1);
  // The old position is painted again while the engine thinks.
  b.show(START_FEN, null);
  const e4 = after(START_FEN, 'e2e4');
  now += 1000;
  b.show(e4, pair('e2e4'));
  b.show(e4, pair('e2e4'));
  expect(started).toHaveLength(1);
  b.userMove('e7e5');
  now += 1000;
  b.show(after(after(e4, 'e7e5'), 'g1f3'), pair('g1f3'));
  expect(started).toHaveLength(3);
});

it('goes quiet while moves fly past, and on a board that is not on screen', () => {
  sounds.setSounds(true, 50);
  const b = board();
  let fen = START_FEN;
  b.show(fen, null);
  const step = (uci: string) => { fen = after(fen, uci); b.show(fen, pair(uci)); };
  for (const uci of ['e2e4', 'e7e5', 'g1f3', 'b8c6']) { step(uci); now += 40; }
  expect(started).toHaveLength(1);
  now += 1000;
  step('f1b5');
  expect(started).toHaveLength(2);
  now += 1000;
  visible = false;
  step('a7a6');
  expect(started).toHaveLength(2);
});

it('lets the puzzle result replace the sound of its move, whichever comes first', () => {
  sounds.setSounds(true, 50);
  sounds.togglePuzzleSounds();
  expect(sounds.puzzleSoundsOn()).toBe(true);
  now += 1000;
  started = [];
  const b = board();
  b.show(START_FEN, null);
  b.userMove('e2e4');
  cut = 0;
  sounds.puzzleTone(true);
  expect(cut).toBe(1);
  expect(started).toHaveLength(2);
  now += 200;
  b.show(after(after(START_FEN, 'e2e4'), 'e7e5'), pair('e7e5'));
  expect(started).toHaveLength(2);
});

it('keeps the two switches apart', () => {
  sounds.puzzleTone(true);
  expect(started).toEqual([]);
  sounds.togglePuzzleSounds();
  expect(started).toEqual([440]);
  now += 1000;
  const b = board();
  b.show(START_FEN, null);
  b.userMove('e2e4');
  expect(started).toEqual([440]);
});

it('reads a missing or broken volume as the default and keeps the rest in range', () => {
  expect([undefined, null, 'loud', NaN].map(sounds.toVolume)).toEqual([50, 50, 50, 50]);
  expect([-5, 0, 33.4, 900].map(sounds.toVolume)).toEqual([0, 0, 33, 100]);
});
