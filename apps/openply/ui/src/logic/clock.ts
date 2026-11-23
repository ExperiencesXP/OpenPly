import type { Color, Game, GameAnalysis } from '../data/types';

/** Remaining clocks (ms) of both sides after `ply` plies (0 = start). null when unknown. */
export function clocksAtPly(game: Game, ply: number): { w: number | null; b: number | null } {
  const init = game.time_control.initial_ms > 0 ? game.time_control.initial_ms : null;
  let w: number | null = init;
  let b: number | null = init;
  for (const m of game.moves) {
    if (m.ply > ply) break;
    // ply 1 is white's, ply 2 black's (standard start; initial FEN edge cases ignored)
    if (m.clock_ms == null) continue;
    if (m.ply % 2 === 1) w = m.clock_ms;
    else b = m.clock_ms;
  }
  return { w, b };
}

export function hasClockData(game: Game): boolean {
  if (game.time_control.daily_seconds_per_move != null) return false;
  if (game.time_control.initial_ms <= 0) return false;
  return game.moves.some((m) => m.clock_ms != null);
}

/** "9:51", "0:42", "1:02:03", and tenths below 10 s: "0:07.4". */
export function formatClock(ms: number | null): string {
  if (ms == null) return '\u2013:\u2013\u2013';
  const clamped = Math.max(0, ms);
  const total = Math.floor(clamped / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  if (clamped < 10_000) return `${m}:${String(s).padStart(2, '0')}.${Math.floor((clamped % 1000) / 100)}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

/** "3 s", "1 m 12 s". */
export function formatThink(ms: number | null): string {
  if (ms == null) return '';
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  return `${Math.floor(s / 60)}m${String(s % 60).padStart(2, '0')}s`;
}

const CUSHION_MS = 60_000;
const REFERENCE_MOVES = 40;

/**
 * Even-pace reference (R4 A.6): linear spend from the initial time to a 60 s cushion at move 40,
 * increment included. `ply` is the number of plies played; returns the remaining ms a player
 * spending evenly would have.
 */
export function evenPaceRemaining(game: Game, ply: number): number {
  const { initial_ms } = game.time_control;
  const cushion = Math.min(CUSHION_MS, initial_ms * 0.5);
  const netSpendPerMove = (initial_ms - cushion) / REFERENCE_MOVES; // increments are earned back
  return Math.max(0, initial_ms - netSpendPerMove * (ply / 2));
}

/** Per-move budget (ms) under the even-pace line. */
export function evenPaceBudget(game: Game): number {
  const { initial_ms } = game.time_control;
  const cushion = Math.min(CUSHION_MS, initial_ms * 0.5);
  return (initial_ms - cushion) / REFERENCE_MOVES + game.time_control.increment_ms;
}

/** Think time minus the even-pace budget (positive = slower than even pace). */
export function paceDelta(game: Game, thinkMs: number | null): number | null {
  if (thinkMs == null) return null;
  return thinkMs - evenPaceBudget(game);
}

export function formatDelta(ms: number | null): string {
  if (ms == null) return '';
  const s = Math.round(ms / 1000);
  if (s === 0) return '\u00b10';
  return s > 0 ? `+${s}` : `\u2212${Math.abs(s)}`;
}

export interface TimeCard {
  /** First ply at which a side dropped to 60 s or below, with the side. */
  pressureOnset: { ply: number; color: Color } | null;
  /** EP lost on moves played with 10 s or less left. */
  epLostUnder10s: number;
  /** Seconds spent on book and forced moves. */
  trivialSeconds: number;
}

export function timeCard(game: Game, analysis: GameAnalysis): TimeCard | null {
  if (!hasClockData(game)) return null;
  let pressureOnset: TimeCard['pressureOnset'] = null;
  let epLost = 0;
  let trivial = 0;
  for (const m of game.moves) {
    const p = analysis.plies[m.ply - 1];
    if (!p) continue;
    if (m.clock_ms != null) {
      if (!pressureOnset && m.clock_ms <= CUSHION_MS) pressureOnset = { ply: m.ply, color: p.color };
      if (m.clock_ms <= 10_000) epLost += p.ep_loss;
    }
    if ((p.class === 'book' || p.class === 'forced') && p.think_ms != null) trivial += p.think_ms;
  }
  return { pressureOnset, epLostUnder10s: epLost, trivialSeconds: Math.round(trivial / 1000) };
}
