import { describe, expect, it } from 'vitest';
import type { Game } from '../data/types';
import {
  clocksAtPly,
  evenPaceBudget,
  evenPaceRemaining,
  formatClock,
  describeTimeControl,
  formatDelta,
  formatThink,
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

describe('even pace', () => {
  // The same table as `the_budget_is_the_slope_of_the_reference` in crates/openply-analysis.
  it.each([
    [60_000, 0, 750, 30_000],
    [180_000, 0, 3_000, 60_000],
    [180_000, 2_000, 5_000, 60_000],
    [600_000, 0, 13_500, 60_000],
  ])('%i + %i: the budget is the slope of the line', (initial, increment, budget, atMove40) => {
    const g = game(initial, increment, []);
    expect(evenPaceBudget(g.time_control)).toBe(budget);
    expect(evenPaceRemaining(g, 80)).toBe(atMove40);
    expect(evenPaceRemaining(g, 2)).toBe(initial + increment - budget);
  });
});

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
    expect(formatClock(42_300)).toBe('0:42.3');
    expect(formatClock(59_990)).toBe('0:59.9');
    expect(formatClock(60_000)).toBe('1:00');
    expect(formatClock(3_725_000)).toBe('1:02:05');
    expect(formatClock(null)).toBe('\u2013:\u2013\u2013');
  });
  it('formats deltas with a typographic minus and one decimal', () => {
    expect(formatDelta(-4000)).toBe('\u22124.0');
    expect(formatDelta(12_400)).toBe('+12.4');
    expect(formatDelta(40)).toBe('\u00b10.0');
    expect(formatDelta(100)).toBe('+0.1');
  });
  it('shows think times below a minute with one decimal', () => {
    expect(formatThink(700)).toBe('0.7s');
    expect(formatThink(5_240)).toBe('5.2s');
    expect(formatThink(12_800)).toBe('12.8s');
    expect(formatThink(0)).toBe('0.0s');
    expect(formatThink(59_940)).toBe('59.9s');
    expect(formatThink(59_960)).toBe('1m00s');
    expect(formatThink(72_400)).toBe('1m12s');
    expect(formatThink(null)).toBe('');
  });
  it('describes the time control from its fields, never from the raw string', () => {
    const tc = { initial_ms: 180_000, increment_ms: 2000, delay_ms: 0, delay_kind: 'fischer' as const, daily_seconds_per_move: null };
    expect(describeTimeControl(tc)).toBe('3 min + 2 s');
    expect(describeTimeControl({ ...tc, initial_ms: 30_000, increment_ms: 500 })).toBe('30 s + 0.5 s');
    expect(describeTimeControl({ ...tc, initial_ms: 90_000, increment_ms: 0 })).toBe('1.5 min');
    expect(describeTimeControl({ ...tc, initial_ms: 0, increment_ms: 0, daily_seconds_per_move: 172_800 })).toBe('2 days per move');
    expect(describeTimeControl({ ...tc, initial_ms: 0, increment_ms: 0 })).toBe('');
  });
});

describe('even pace', () => {
  const g = game(600_000, 0, [1]);
  it('spends linearly to a 60 s cushion at move 40', () => {
    expect(evenPaceRemaining(g, 0)).toBe(600_000);
    expect(evenPaceRemaining(g, 80)).toBe(60_000);
    expect(evenPaceBudget(g.time_control)).toBe(13_500);
  });
  it('detects missing clock data', () => {
    expect(hasClockData(g)).toBe(true);
    expect(hasClockData(game(600_000, 0, [null, null]))).toBe(false);
  });
});
