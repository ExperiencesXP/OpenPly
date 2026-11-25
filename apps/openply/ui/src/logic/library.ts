import type { AnalysisPhase, AnalysisProgress, GameQuery, GameSort, LibraryRow, Platform } from '../data/appTypes';
import type { Color, GameResult, Speed } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';

/** Pure library logic: filters to queries, row facts, formatting, the virtual window. */

export interface LibraryFilters {
  platform: Platform | '';
  speed: Speed | '';
  colour: Color | '';
  result: GameResult | '';
  player: string;
  eco: string;
  favourite: boolean;
  analysed: boolean;
  sort: GameSort;
}

export const DEFAULT_FILTERS: LibraryFilters = {
  platform: '',
  speed: '',
  colour: '',
  result: '',
  player: '',
  eco: '',
  favourite: false,
  analysed: false,
  sort: 'newest_first',
};

export const PAGE_SIZE = 100;

export function queryFromFilters(f: LibraryFilters, offset: number, limit = PAGE_SIZE): GameQuery {
  return {
    platform: f.platform || null,
    speed: f.speed || null,
    user_color: f.colour || null,
    result: f.result || null,
    player: f.player.trim() || null,
    opening_eco: f.eco.trim().toUpperCase() || null,
    favourite_only: f.favourite,
    analysed_only: f.analysed,
    sort: f.sort,
    limit,
    offset,
  };
}

/** Filters other than the sort order that are switched on. */
export function activeFilterCount(f: LibraryFilters): number {
  return [f.platform, f.speed, f.colour, f.result, f.player.trim(), f.eco.trim()].filter(Boolean).length +
    (f.favourite ? 1 : 0) +
    (f.analysed ? 1 : 0);
}

/* ------------------------------------------------------------------ row facts */

/** `"Alice vs Bob"` back into its two names (the list command only sends the title). */
export function namesFromTitle(title: string): { white: string; black: string } {
  const at = title.indexOf(' vs ');
  if (at < 0) return { white: title, black: '' };
  return { white: title.slice(0, at), black: title.slice(at + 4) };
}

/** The opening name carried in the subtitle (`"Opening \u00b7 1-0"`), or null for "Game". */
export function openingFromSubtitle(subtitle: string): string | null {
  const name = subtitle.split(' \u00b7 ')[0]?.trim();
  return name && name !== 'Game' ? name : null;
}

/**
 * Which side the archive owner played: the stored colour when the archive knows it, else the side
 * whose name matches a linked account (case-insensitive).
 */
export function userSide(row: LibraryRow, accountNames: ReadonlySet<string>): Color | null {
  if (row.user_color === 'w' || row.user_color === 'b') return row.user_color;
  const { white, black } = row.white && row.black ? { white: row.white.name, black: row.black.name } : namesFromTitle(row.title);
  const w = accountNames.has(white.toLowerCase());
  const b = accountNames.has(black.toLowerCase());
  if (w && !b) return 'w';
  if (b && !w) return 'b';
  return null;
}

export type Outcome = 'win' | 'loss' | 'draw' | 'unknown';

export function outcomeFor(result: string, side: Color | null): Outcome {
  if (result === '1/2-1/2') return 'draw';
  if (!side || (result !== '1-0' && result !== '0-1')) return 'unknown';
  const whiteWon = result === '1-0';
  return whiteWon === (side === 'w') ? 'win' : 'loss';
}

export const OUTCOME_LABEL: Readonly<Record<Outcome, string>> = {
  win: 'Won',
  loss: 'Lost',
  draw: 'Draw',
  unknown: '',
};

export interface RowFacts {
  side: Color | null;
  /** The player to show first: the user when known, else White. */
  me: { name: string; rating: number | null } | null;
  opponent: { name: string; rating: number | null; title: string | null };
  outcome: Outcome;
}

export function rowFacts(row: LibraryRow, accountNames: ReadonlySet<string>): RowFacts {
  const side = userSide(row, accountNames);
  const names = namesFromTitle(row.title);
  const white = { name: row.white?.name ?? names.white, rating: row.white?.rating ?? null, title: row.white?.title ?? null };
  const black = { name: row.black?.name ?? names.black, rating: row.black?.rating ?? null, title: row.black?.title ?? null };
  const outcome = outcomeFor(row.result, side);
  if (side === 'b') return { side, me: black, opponent: white, outcome };
  if (side === 'w') return { side, me: white, opponent: black, outcome };
  return { side, me: null, opponent: white, outcome };
}

/* ------------------------------------------------------------------ formatting */

/** `"180+2"` -> `"3+2"`, `"600"` -> `"10 min"`, `"1/86400"` -> `"1 day"`, unknown -> `""`. */
export function formatTimeControl(raw: string | null | undefined): string {
  if (!raw || raw === '-' || raw === '?') return '';
  const daily = /^1\/(\d+)$/.exec(raw);
  if (daily) {
    const days = Math.round(Number(daily[1]) / 86400);
    return days <= 1 ? '1 day' : `${days} days`;
  }
  const m = /^(\d+)(?:\+(\d+))?$/.exec(raw);
  if (!m) return raw;
  const base = Number(m[1]);
  const inc = Number(m[2] ?? 0);
  const minutes = base / 60;
  const shown = Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1).replace(/\.0$/, '');
  if (base < 60) return inc ? `${base}s+${inc}` : `${base}s`;
  return inc ? `${shown}+${inc}` : Number(shown) >= 15 ? `${shown} min` : `${shown}+0`;
}

const SPEED_LABEL: Record<string, string> = {
  ultrabullet: 'UltraBullet',
  bullet: 'Bullet',
  blitz: 'Blitz',
  rapid: 'Rapid',
  classical: 'Classical',
  daily: 'Daily',
  correspondence: 'Correspondence',
};

export function speedLabel(speed: string | null | undefined): string {
  return speed ? (SPEED_LABEL[speed] ?? speed) : '';
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** `21 Nov 2026`, or `21 Nov` within the current year; empty when the game has no date. */
export function formatPlayed(ms: number | null | undefined, now = Date.now()): string {
  if (ms == null) return '';
  const d = new Date(ms);
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  return `${d.getDate()} ${MONTHS[d.getMonth()]}${sameYear ? '' : ` ${d.getFullYear()}`}`;
}

/** `"just now"`, `"5 min ago"`, `"3 h ago"`, `"2 d ago"`, else the date. */
export function formatAgo(ms: number | null | undefined, now = Date.now()): string {
  if (ms == null) return 'never';
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 45) return 'just now';
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  if (s < 86400 * 14) return `${Math.round(s / 86400)} d ago`;
  return formatPlayed(ms, now);
}

export function formatCount(n: number): string {
  return n.toLocaleString('en-US');
}

/* ------------------------------------------------------------- analysis status */

export type RowAnalysis =
  | { state: 'none' }
  | { state: 'queued' }
  | { state: 'running'; percent: number; depth: number }
  /** A pass is stored and the request's next pass is still to come. */
  | { state: 'partial'; depth: number | null }
  /** `deepen`: the stored depth is below the configured maximum, so Deepen is on offer. */
  | { state: 'complete'; depth: number | null; deepen: boolean }
  | { state: 'failed' };

/** Live progress per game id, as the library keeps it from `analysis-progress` events. */
export type LiveMap = ReadonlyMap<string, AnalysisProgress>;

/** Percent of the current pass done, 0..100. */
export function passPercent(p: AnalysisProgress): number {
  if (p.total <= 0 || p.index == null) return 0;
  return Math.max(0, Math.min(100, Math.round(((p.index + 1) / p.total) * 100)));
}

export function rowAnalysis(row: LibraryRow, live: LiveMap, maximum = DEFAULT_DEPTHS.maximum): RowAnalysis {
  const p = live.get(row.id);
  const phase: AnalysisPhase | null = p?.status ?? null;
  const done = (depth: number | null): RowAnalysis => ({ state: 'complete', depth, deepen: depth != null && depth < maximum });
  if (phase === 'queued') return { state: 'queued' };
  if (phase === 'running') return { state: 'running', percent: passPercent(p as AnalysisProgress), depth: p?.depth ?? 0 };
  if (phase === 'failed') return { state: 'failed' };
  if (phase === 'partial') return { state: 'partial', depth: p?.depth ?? row.analysis_depth ?? null };
  if (phase === 'complete') return done(p?.depth ?? row.analysis_depth ?? null);
  if (!row.analysed) return { state: 'none' };
  return done(row.analysis_depth ?? null);
}

/** True when a new progress event finished a pass (the stored analysis changed). */
export function isPassDone(p: AnalysisProgress): boolean {
  return p.index == null && (p.status === 'partial' || p.status === 'complete');
}

/** True when the queue has nothing more to do for this game. */
export function isTerminal(status: AnalysisPhase): boolean {
  return status === 'complete' || status === 'cancelled' || status === 'failed';
}

/* ----------------------------------------------------------------- virtual list */

export interface VirtualWindow {
  start: number;
  end: number;
  offsetY: number;
  totalHeight: number;
}

/** Rows to render for a scroll position: a fixed row height keeps this exact. */
export function virtualWindow(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan = 6,
): VirtualWindow {
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const visible = Math.ceil(viewportHeight / rowHeight);
  const start = Math.max(0, first - overscan);
  const end = Math.min(count, first + visible + overscan);
  return { start, end, offsetY: start * rowHeight, totalHeight: count * rowHeight };
}

/** True when the visible window is close enough to the end of what is loaded to fetch more. */
export function needsMore(window: VirtualWindow, loaded: number, done: boolean, lookahead = 30): boolean {
  return !done && window.end >= loaded - lookahead;
}
