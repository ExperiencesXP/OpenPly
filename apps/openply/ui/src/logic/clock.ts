import type { Color, Game, GameAnalysis, TimeControl } from '../data/types';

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

/** "9:51", "1:02:03", and tenths below a minute: "0:42.3", "0:07.4". */
export function formatClock(ms: number | null): string {
  if (ms == null) return '\u2013:\u2013\u2013';
  const clamped = Math.max(0, ms);
  const total = Math.floor(clamped / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  if (clamped < 60_000) return `${m}:${String(s).padStart(2, '0')}.${Math.floor((clamped % 1000) / 100)}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

/** "0.7s", "5.2s", "12.8s" below a minute (one decimal), then "1m05s" (whole seconds). */
export function formatThink(ms: number | null): string {
  if (ms == null) return '';
  const tenths = Math.max(0, Math.round(ms / 100));
  if (tenths < 600) return `${(tenths / 10).toFixed(1)}s`;
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}m${String(s % 60).padStart(2, '0')}s`;
}

/** The time control as the structured fields say it: "3 min + 2 s", "30 s", "1.5 min", "2 days per move". */
export function describeTimeControl(
  tc: Pick<TimeControl, 'initial_ms' | 'increment_ms' | 'delay_ms' | 'delay_kind' | 'daily_seconds_per_move'>,
): string {
  if (tc.daily_seconds_per_move != null) {
    const days = tc.daily_seconds_per_move / 86_400;
    return `${Number.isInteger(days) ? days : days.toFixed(1)} ${days === 1 ? 'day' : 'days'} per move`;
  }
  if (tc.initial_ms <= 0) return '';
  const amount = (ms: number): string => {
    if (ms >= 60_000) {
      const min = ms / 60_000;
      return `${Number.isInteger(min) ? min : min.toFixed(1)} min`;
    }
    const sec = ms / 1000;
    return `${Number.isInteger(sec) ? sec : sec.toFixed(1)} s`;
  };
  const parts = [amount(tc.initial_ms)];
  if (tc.increment_ms > 0) parts.push(`+ ${amount(tc.increment_ms)}`);
  else if (tc.delay_ms > 0 && tc.delay_kind !== 'none') parts.push(`+ ${amount(tc.delay_ms)} delay`);
  return parts.join(' ');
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

/** Signed seconds against the budget, one decimal: "+12.4", "\u22124.0", "\u00b10.0". */
export function formatDelta(ms: number | null): string {
  if (ms == null) return '';
  const tenths = Math.round(ms / 100);
  if (tenths === 0) return '\u00b10.0';
  const text = (Math.abs(tenths) / 10).toFixed(1);
  return tenths > 0 ? `+${text}` : `\u2212${text}`;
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
  return { pressureOnset, epLostUnder10s: epLost, trivialSeconds: Math.round(trivial / 100) / 10 };
}
