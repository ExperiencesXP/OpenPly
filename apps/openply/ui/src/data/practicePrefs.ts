/**
 * The practice opponent the player chose last, kept in browser storage. Storage can be missing or
 * blocked and may hold anything, so every field falls back to its default on its own.
 */
import type { EngineOpponent, EngineStrength } from './appTypes';

const KEY = 'openply.practice.opponent';

export type StrengthMode = 'elo' | 'skill' | 'full';

export interface PracticeOpponentPrefs {
  /** A rating, full strength, or a Stockfish whose strength is set below. */
  opponent: number | 'full' | 'stockfish';
  mode: StrengthMode;
  elo: number;
  skill: number;
  thinking: 'time' | 'depth';
  timeMs: number;
  depth: number;
}

export const DEFAULT_OPPONENT: PracticeOpponentPrefs = {
  opponent: 1500, mode: 'elo', elo: 1500, skill: 10, thinking: 'time', timeMs: 1000, depth: 12,
};

/** The limits of `EngineOpponent::limit` in practice.rs, with times a person would pick. */
export const TIME_MS = { min: 500, max: 10_000, step: 500 };
export const DEPTH = { min: 1, max: 30, step: 1 };

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

export function readPracticeOpponent(): PracticeOpponentPrefs {
  let saved: Partial<Record<keyof PracticeOpponentPrefs, unknown>> = {};
  try {
    const parsed: unknown = JSON.parse(globalThis.localStorage?.getItem(KEY) ?? 'null');
    if (parsed && typeof parsed === 'object') saved = parsed;
  } catch {
    // Blocked or damaged: the defaults below.
  }
  const number = (key: 'elo' | 'skill' | 'timeMs' | 'depth', min: number, max: number) => {
    const value = saved[key];
    return typeof value === 'number' && Number.isFinite(value) ? clamp(Math.round(value), min, max) : DEFAULT_OPPONENT[key];
  };
  const { opponent, mode, thinking } = saved;
  return {
    opponent: opponent === 'full' || opponent === 'stockfish' || (typeof opponent === 'number' && opponent >= 800 && opponent <= 2200)
      ? opponent
      : DEFAULT_OPPONENT.opponent,
    mode: mode === 'skill' || mode === 'full' ? mode : 'elo',
    elo: number('elo', 0, 5000),
    skill: number('skill', 0, 100),
    thinking: thinking === 'depth' ? 'depth' : 'time',
    timeMs: number('timeMs', TIME_MS.min, TIME_MS.max),
    depth: number('depth', DEPTH.min, DEPTH.max),
  };
}

export function writePracticeOpponent(prefs: PracticeOpponentPrefs): void {
  try {
    globalThis.localStorage?.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // Not remembered this time; the choice still holds for the session.
  }
}

/** The way to limit strength that this engine really has: the chosen one, else the next best. */
export function availableMode(mode: StrengthMode, ranges: EngineStrength): StrengthMode {
  if (mode === 'full' || ranges[mode]) return mode;
  return ranges.elo ? 'elo' : ranges.skill ? 'skill' : 'full';
}

/** The opponent to play, inside the ranges of the engine. Without known ranges, as it was chosen. */
export function engineOpponent(prefs: PracticeOpponentPrefs, ranges: EngineStrength | null): EngineOpponent {
  const kind = ranges ? availableMode(prefs.mode, ranges) : prefs.mode;
  const range = kind === 'full' ? null : ranges?.[kind];
  return {
    strength: kind === 'full' ? { kind } : { kind, value: range ? clamp(prefs[kind], ...range) : prefs[kind] },
    thinking: prefs.thinking === 'depth' ? { kind: 'depth', value: prefs.depth } : { kind: 'time_ms', value: prefs.timeMs },
  };
}
