import type { AnalysisProgress, LibraryRow, QueueEntry, QueueSnapshot } from '../data/appTypes';
import type { AnalysisDepth, EngineDepths } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';
import {
  deepenChoices,
  formatSeconds,
  isTimeMode,
  storedSatisfiesTarget,
  targetTimeMs,
  type DeepenChoice,
  type LimitSettings,
} from './timedAnalysis';

/**
 * Pure logic for batch analysis: which games a batch action covers, how deep a request goes, and
 * how long the queue still needs. Everything the queue panel and the library toolbar say is
 * computed here, so it is tested without a DOM.
 */

export const LADDER: readonly AnalysisDepth[] = ['fast', 'deep', 'maximum'];

/** Index of a target's last rung in the ladder (fast 0, deep 1, maximum 2). */
export function rungOf(target: AnalysisDepth): number {
  return LADDER.indexOf(target);
}

/** The search depth of each rung, in ladder order. */
export function ladderDepths(depths?: EngineDepths | null): number[] {
  const d = depths ?? DEFAULT_DEPTHS;
  return [d.fast, d.deep, d.maximum];
}

/** The depth a request with `target` ends at. */
export function targetDepth(target: AnalysisDepth, depths?: EngineDepths | null): number {
  return ladderDepths(depths)[rungOf(target)] ?? DEFAULT_DEPTHS.maximum;
}

export interface DeepenOption {
  target: AnalysisDepth;
  depth: number;
}

/**
 * The depths Deepen can take an analysis of `stored` to, shallowest first: Deep and Maximum, as far
 * as each is deeper than what is stored. Two rungs set to the same depth are one option.
 */
export function deepenOptions(stored: number | null | undefined, depths?: EngineDepths | null): DeepenOption[] {
  if (stored == null) return [];
  const options: DeepenOption[] = [];
  for (const target of ['deep', 'maximum'] as const) {
    const depth = targetDepth(target, depths);
    if (depth > stored && !options.some((option) => option.depth === depth)) options.push({ target, depth });
  }
  return options;
}

/** The selected analysed games, grouped by where Deepen can take them; each with the games below it. */
export function batchDeepenOptions(
  view: readonly BatchRow[],
  selected: ReadonlySet<string>,
  depths?: EngineDepths | null,
): (DeepenOption & { ids: string[] })[] {
  const rows = view.filter((row) => selected.has(row.id) && row.analysed && row.analysis_depth != null);
  const shallowest = rows.reduce((least, row) => Math.min(least, row.analysis_depth!), Infinity);
  return deepenOptions(shallowest, depths)
    .map((option) => ({ ...option, ids: rows.filter((row) => row.analysis_depth! < option.depth).map((row) => row.id) }));
}

/** Mode-aware variant of `batchDeepenOptions`, supporting both Depth and Time per position modes. */
export function batchDeepenChoices(
  view: readonly BatchRow[],
  selected: ReadonlySet<string>,
  settings?: LimitSettings | null,
): (DeepenChoice & { ids: string[] })[] {
  const rows = view.filter((row) => selected.has(row.id) && row.analysed && row.analysis_depth != null);
  if (rows.length === 0) return [];
  if (!isTimeMode(settings)) {
    return batchDeepenOptions(view, selected, settings?.engine_depths).map((o) => ({
      target: o.target,
      mode: 'depth' as const,
      depth: o.depth,
      ids: o.ids,
    }));
  }
  const byTarget = new Map<AnalysisDepth, { choice: DeepenChoice; ids: string[] }>();
  for (const row of rows) {
    for (const choice of deepenChoices(row.analysis_depth, row.analysis_search_ms, settings)) {
      const existing = byTarget.get(choice.target);
      if (existing) existing.ids.push(row.id);
      else byTarget.set(choice.target, { choice, ids: [row.id] });
    }
  }
  return (['deep', 'maximum'] as const)
    .map((target) => byTarget.get(target))
    .filter((entry): entry is { choice: DeepenChoice; ids: string[] } => entry != null)
    .map(({ choice, ids }) => ({ ...choice, ids }));
}

/** A game an "analyse" action would still do something for at the chosen target. */
export function needsAnalysis(
  row: Pick<LibraryRow, 'analysed' | 'analysis_depth' | 'analysis_search_ms'>,
  target: AnalysisDepth,
  depths?: EngineDepths | null,
  settings?: LimitSettings | null,
): boolean {
  if (!row.analysed) return true;
  if (settings && isTimeMode(settings)) {
    return !storedSatisfiesTarget(row.analysis_depth, row.analysis_search_ms, target, settings);
  }
  return row.analysis_depth != null && row.analysis_depth < targetDepth(target, depths ?? settings?.engine_depths);
}

/* ------------------------------------------------------------------- selection */

/** Ids between two indexes, both ends included, whichever comes first. */
export function rangeIds(ids: readonly string[], from: number, to: number): string[] {
  if (ids.length === 0) return [];
  const lo = Math.max(0, Math.min(from, to));
  const hi = Math.min(ids.length - 1, Math.max(from, to));
  return ids.slice(lo, hi + 1);
}

/** Toggle one id in a selection without touching the original set. */
export function toggled(selection: ReadonlySet<string>, id: string, on?: boolean): Set<string> {
  const next = new Set(selection);
  const want = on ?? !next.has(id);
  if (want) next.add(id);
  else next.delete(id);
  return next;
}

export interface BatchRow {
  id: string;
  analysed: boolean;
  analysis_depth?: number | null;
  analysis_search_ms?: number | null;
}

export interface BatchFacts {
  /** Selected games that are not analysed at all, or below the chosen target. */
  analyse: string[];
  /** Every game in the view that is not analysed at all. */
  unanalysed: string[];
}

/** What each batch button would act on, for the current view and selection. */
export function batchFacts(
  view: readonly BatchRow[],
  selected: ReadonlySet<string>,
  target: AnalysisDepth,
  depths?: EngineDepths | null,
  settings?: LimitSettings | null,
): BatchFacts {
  const facts: BatchFacts = { analyse: [], unanalysed: [] };
  for (const row of view) {
    if (!row.analysed) facts.unanalysed.push(row.id);
    if (!selected.has(row.id)) continue;
    if (needsAnalysis(row, target, depths, settings)) facts.analyse.push(row.id);
  }
  return facts;
}

/* -------------------------------------------------------------------- the queue */

type Live = ReadonlyMap<string, AnalysisProgress>;

/** Positions assumed for a game whose size the backend did not say. */
const DEFAULT_POSITIONS = 80;

function msFor(snapshot: QueueSnapshot, rung: number, settings?: LimitSettings | null): number | null {
  const ms = snapshot.msPerPosition[rung];
  if (typeof ms === 'number' && ms > 0) return ms;
  if (settings && isTimeMode(settings)) {
    const target = LADDER[rung];
    if (target) return targetTimeMs(target, settings.engine_time_limits);
  }
  return null;
}

/** Time a game still needs: `fromRung..=last` over `positions` positions. Null when a rung is untimed. */
function rungsCost(snapshot: QueueSnapshot, from: number, last: number, positions: number, settings?: LimitSettings | null): number | null {
  let total = 0;
  for (let rung = from; rung <= last; rung++) {
    const ms = msFor(snapshot, rung, settings);
    if (ms == null) return null;
    total += ms * positions;
  }
  return total;
}

function entryCost(snapshot: QueueSnapshot, entry: QueueEntry, settings?: LimitSettings | null): number | null {
  return rungsCost(snapshot, entry.firstRung, rungOf(entry.target), entry.positions || DEFAULT_POSITIONS, settings);
}

/** Time the game being analysed still needs, from the live event of its pass. */
function activeCost(snapshot: QueueSnapshot, entry: QueueEntry, live: Live, settings?: LimitSettings | null): number | null {
  const last = rungOf(entry.target);
  const p = live.get(entry.id);
  if (!p || p.status === 'queued' || p.total <= 0) return entryCost(snapshot, entry, settings);
  const rung = Math.min(Math.max(p.pass, entry.firstRung), last);
  const done = p.index != null ? p.index + 1 : p.status === 'running' ? 0 : p.total;
  const here = msFor(snapshot, rung, settings);
  if (here == null) return null;
  const rest = rung < last ? rungsCost(snapshot, rung + 1, last, p.total, settings) : 0;
  if (rest == null) return null;
  return here * Math.max(0, p.total - done) + rest;
}

/** Active entries running right now, supporting both single-worker and multi-worker snapshots. */
export function activeEntries(snapshot: QueueSnapshot): QueueEntry[] {
  if (snapshot.activeGames && snapshot.activeGames.length > 0) return snapshot.activeGames;
  return snapshot.active ? [snapshot.active] : [];
}

/** Whether the pause applies to this game; one the user prioritised meanwhile runs all the same. */
export function heldByPause(snapshot: QueueSnapshot | null | undefined, id: string): boolean {
  return snapshot?.paused === true && !snapshot.letThrough?.includes(id);
}

/** Milliseconds the whole queue still needs; null while any needed rung has not been timed yet. */
export function etaMs(snapshot: QueueSnapshot, live: Live, settings?: LimitSettings | null): number | null {
  const active = activeEntries(snapshot);
  let total = 0;
  for (const entry of active) {
    const cost = activeCost(snapshot, entry, live, settings);
    if (cost == null) return null;
    total += cost;
  }
  for (const entry of snapshot.queued) {
    const cost = entryCost(snapshot, entry, settings);
    if (cost == null) return null;
    total += cost;
  }
  // Games beyond the snapshot's list are priced like the average listed one.
  const hidden = snapshot.queuedCount - snapshot.queued.length;
  if (hidden > 0 && snapshot.queued.length > 0) {
    total += (total / (snapshot.queued.length + active.length)) * hidden;
  }
  const concurrency = Math.max(1, snapshot.workers ?? 1, active.length);
  return total / concurrency;
}

/** "under a minute", "about 4 min", "about 1 h 20 min". */
export function formatEta(ms: number): string {
  const minutes = ms / 60_000;
  if (minutes < 0.75) return 'under a minute';
  if (minutes < 59.5) return `about ${Math.max(1, Math.round(minutes))} min`;
  const h = Math.floor(minutes / 60);
  const m = Math.round(minutes - h * 60);
  if (m === 60) return `about ${h + 1} h`;
  return m === 0 ? `about ${h} h` : `about ${h} h ${m} min`;
}

/** Share of the active game's own plan that is done, 0..1. */
export function activeFraction(entry: QueueEntry, p: AnalysisProgress | undefined): number {
  if (!p || p.total <= 0) return 0;
  const last = rungOf(entry.target);
  const rungs = Math.max(1, last - entry.firstRung + 1);
  const within = p.index != null ? (p.index + 1) / p.total : p.status === 'running' ? 0 : 1;
  const done = Math.max(0, Math.min(p.pass - entry.firstRung, rungs - 1));
  return Math.min(1, (done + within) / rungs);
}

export interface QueueView {
  /** Games this run covers: finished, running and waiting. */
  total: number;
  /** 1-based number of the game being analysed. */
  position: number;
  /** Number of games currently running in parallel. */
  running: number;
  paused: boolean;
  /** Games being searched: while the queue is paused, only those let through. */
  searching: number;
  /** The game being searched when it is just one, also while the rest of the queue is paused. */
  current: string | null;
  /** Share of the whole run that is done, 0..1. */
  fraction: number;
  etaMs: number | null;
  /** "pass 2 of 2 · depth 18 · 43%", or empty before the first position lands. */
  detail: string;
}

/**
 * What the queue panel shows. `finished` is how many games ended since the queue was last idle.
 * Null when there is nothing to show.
 */
export function queueView(snapshot: QueueSnapshot | null, live: Live, finished: number, settings?: LimitSettings | null): QueueView | null {
  if (!snapshot) return null;
  const active = activeEntries(snapshot);
  if (active.length === 0 && snapshot.queuedCount === 0) return null;
  const waiting = snapshot.queuedCount;
  const running = active.length;
  const total = finished + running + waiting;
  const share = active.reduce((sum, entry) => sum + activeFraction(entry, live.get(entry.id)), 0);
  // While the queue is paused, only the games let through are searched.
  const searched = active.filter((entry) => !heldByPause(snapshot, entry.id));
  const shown = searched.length > 0 ? searched : active;
  const budgetLabel = (p: AnalysisProgress | undefined): string => {
    if (!p) return '';
    if (p.searchMs != null && p.searchMs > 0) {
      return p.depth ? `${formatSeconds(p.searchMs)} · d${p.depth}` : formatSeconds(p.searchMs);
    }
    return p.depth ? `depth ${p.depth}` : '';
  };
  let detail = '';
  if (shown.length > 1) {
    const first = shown[0]!;
    const p = live.get(first.id);
    detail = [`${shown.length} in parallel`, budgetLabel(p)].filter(Boolean).join(' · ');
  } else if (shown.length === 1) {
    const first = shown[0]!;
    const p = live.get(first.id);
    if (p && p.status !== 'queued') {
      const last = rungOf(first.target);
      const rungs = Math.max(1, last - first.firstRung + 1);
      const pass = Math.min(rungs, Math.max(1, p.pass - first.firstRung + 1));
      const pct = p.index != null && p.total > 0 ? Math.round(((p.index + 1) / p.total) * 100) : null;
      detail = [`pass ${pass} of ${rungs}`, budgetLabel(p), pct != null ? `${pct}%` : ''].filter(Boolean).join(' · ');
    }
  }
  return {
    total,
    position: Math.min(total, finished + (running > 0 ? 1 : 0)),
    running,
    paused: snapshot.paused,
    searching: searched.length,
    current: searched.length === 1 ? searched[0]!.id : null,
    fraction: total > 0 ? Math.min(1, (finished + share) / total) : 0,
    etaMs: etaMs(snapshot, live, settings),
    detail,
  };
}
