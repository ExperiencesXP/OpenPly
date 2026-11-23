import { describe, expect, it } from 'vitest';
import type { Game } from '../data/types';
import {
  clocksAtPly,
  evenPaceBudget,
  evenPaceRemaining,
  formatClock,
  formatDelta,
  hasClockData,
} from './clock';

function game(initial: number, inc: number, clocks: (number | null)[]): Game {
  return {
    id: 'g',
    platform: 'test',
    external_id: null,
    url: null,
    white: { name: 'W', rating: null, title: null },
    black: { name: 'B', rating: null, title: null },
    user_color: null,
    result: '*',
    termination: null,
    time_control: {
      raw: `${initial / 1000}+${inc / 1000}`,
      initial_ms: initial,
      increment_ms: inc,
      delay_ms: 0,
      delay_kind: 'none',
      periods: [],
      daily_seconds_per_move: null,
      speed: 'rapid',
      speed_origin: 'platform',
    },
    rated: null,
    started_at: null,
    initial_fen: 'startpos',
    opening: null,
    moves: clocks.map((c, i) => ({
      ply: i + 1,
      san: 'x',
      uci: 'a1a1',
      fen_after: '',
      clock_ms: c,
      think_ms: null,
    })),
  };
}

describe('clocksAtPly', () => {
  const g = game(600_000, 0, [599_000, 598_000, 590_000, 580_000]);
  it('starts at the initial time', () => {
    expect(clocksAtPly(g, 0)).toEqual({ w: 600_000, b: 600_000 });
  });
  it('tracks each colour separately', () => {
    expect(clocksAtPly(g, 1)).toEqual({ w: 599_000, b: 600_000 });
    expect(clocksAtPly(g, 4)).toEqual({ w: 590_000, b: 580_000 });
  });
});

describe('formatting', () => {
  it('formats clocks', () => {
    expect(formatClock(591_000)).toBe('9:51');
    expect(formatClock(7_400)).toBe('0:07.4');
    expect(formatClock(3_725_000)).toBe('1:02:05');
    expect(formatClock(null)).toBe('\u2013:\u2013\u2013');
  });
  it('formats deltas with a typographic minus', () => {
    expect(formatDelta(-4000)).toBe('\u22124');
    expect(formatDelta(12_400)).toBe('+12');
    expect(formatDelta(100)).toBe('\u00b10');
  });
});

describe('even pace', () => {
  const g = game(600_000, 0, [1]);
  it('spends linearly to a 60 s cushion at move 40', () => {
    expect(evenPaceRemaining(g, 0)).toBe(600_000);
    expect(evenPaceRemaining(g, 80)).toBe(60_000);
    expect(evenPaceBudget(g)).toBe(13_500);
  });
  it('detects missing clock data', () => {
    expect(hasClockData(g)).toBe(true);
    expect(hasClockData(game(600_000, 0, [null, null]))).toBe(false);
  });
});
