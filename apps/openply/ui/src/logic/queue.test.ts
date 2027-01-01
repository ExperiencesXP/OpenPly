import { describe, expect, it } from 'vitest';
import type { AnalysisProgress, QueueEntry, QueueSnapshot } from '../data/appTypes';
import {
  activeFraction,
  batchFacts,
  batchDeepenOptions,
  deepenOptions,
  etaMs,
  formatEta,
  ladderDepths,
  needsAnalysis,
  queueView,
  rangeIds,
  rungOf,
  targetDepth,
  toggled,
  heldByPause,
} from './queue';

const entry = (id: string, over: Partial<QueueEntry> = {}): QueueEntry => ({ id, target: 'deep', positions: 60, firstRung: 0, ...over });
const snap = (over: Partial<QueueSnapshot> = {}): QueueSnapshot => ({
  paused: false,
  active: null,
  queued: [],
  queuedCount: over.queued?.length ?? 0,
  msPerPosition: [100, 400, 1500],
  ...over,
});
const ev = (over: Partial<AnalysisProgress> = {}): AnalysisProgress => ({ gameId: 'a', pass: 0, total: 60, depth: 12, status: 'running', index: 29, ...over });
const live = (...events: AnalysisProgress[]) => new Map(events.map((e) => [e.gameId, e]));

describe('depth targets', () => {
  it('maps a target to its rung and its search depth', () => {
    expect(rungOf('fast')).toBe(0);
    expect(rungOf('maximum')).toBe(2);
    expect(ladderDepths()).toEqual([12, 18, 24]);
    expect(targetDepth('deep')).toBe(18);
    expect(targetDepth('deep', { fast: 8, deep: 14, maximum: 20 })).toBe(14);
  });

  it('offers every deeper setting above the stored depth', () => {
    const depths = (stored: number | null, over?: { fast: number; deep: number; maximum: number }) =>
      deepenOptions(stored, over).map((option) => option.depth);
    expect(deepenOptions(12)).toEqual([{ target: 'deep', depth: 18 }, { target: 'maximum', depth: 24 }]);
    expect(deepenOptions(18)).toEqual([{ target: 'maximum', depth: 24 }]);
    expect(depths(24)).toEqual([]);
    expect(depths(30)).toEqual([]);
    expect(depths(null)).toEqual([]);
    expect(depths(12, { fast: 12, deep: 20, maximum: 30 })).toEqual([20, 30]);
    // Two settings at one depth are one choice.
    expect(depths(12, { fast: 12, deep: 18, maximum: 18 })).toEqual([18]);
  });

  it('analyses what has nothing stored or is shallower than the chosen depth', () => {
    expect(needsAnalysis({ analysed: false }, 'deep')).toBe(true);
    expect(needsAnalysis({ analysed: true, analysis_depth: 12 }, 'deep')).toBe(true);
    expect(needsAnalysis({ analysed: true, analysis_depth: 18 }, 'deep')).toBe(false);
    expect(needsAnalysis({ analysed: true, analysis_depth: 18 }, 'maximum')).toBe(true);
    expect(needsAnalysis({ analysed: true, analysis_depth: null }, 'deep')).toBe(false);
  });
});

describe('selection', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];

  it('selects a range in either direction, ends included', () => {
    expect(rangeIds(ids, 1, 3)).toEqual(['b', 'c', 'd']);
    expect(rangeIds(ids, 3, 1)).toEqual(['b', 'c', 'd']);
    expect(rangeIds(ids, 4, 99)).toEqual(['e']);
    expect(rangeIds([], 0, 3)).toEqual([]);
  });

  it('toggles without touching the original', () => {
    const base = new Set(['a']);
    expect([...toggled(base, 'b')]).toEqual(['a', 'b']);
    expect([...toggled(base, 'a')]).toEqual([]);
    expect([...toggled(base, 'a', true)]).toEqual(['a']);
    expect([...toggled(base, 'z', false)]).toEqual(['a']);
    expect([...base]).toEqual(['a']);
  });

  it('works out what each batch button would act on', () => {
    const view = [
      { id: 'a', analysed: false },
      { id: 'b', analysed: true, analysis_depth: 12 },
      { id: 'c', analysed: true, analysis_depth: 18 },
      { id: 'd', analysed: true, analysis_depth: 24 },
      { id: 'e', analysed: false },
    ];
    const facts = batchFacts(view, new Set(['a', 'b', 'c', 'd']), 'deep');
    expect(facts.unanalysed).toEqual(['a', 'e']);
    expect(facts.analyse).toEqual(['a', 'b']);
    expect(batchFacts(view, new Set(), 'deep')).toEqual({ analyse: [], unanalysed: ['a', 'e'] });
    expect(batchFacts(view, new Set(['c']), 'maximum').analyse).toEqual(['c']);
    // Each depth on offer covers the selected games that are still below it.
    expect(batchDeepenOptions(view, new Set(['a', 'b', 'c', 'd']))).toEqual([
      { target: 'deep', depth: 18, ids: ['b'] },
      { target: 'maximum', depth: 24, ids: ['b', 'c'] },
    ]);
    expect(batchDeepenOptions(view, new Set(['c', 'd']))).toEqual([{ target: 'maximum', depth: 24, ids: ['c'] }]);
    expect(batchDeepenOptions(view, new Set(['a', 'd']))).toEqual([]);
    expect(batchDeepenOptions(view, new Set())).toEqual([]);
  });
});

describe('queue time', () => {
  it('prices the waiting games by their rungs and the measured time per position', () => {
    // 60 positions x (100 + 400) ms = 30 s per deep game.
    const s = snap({ queued: [entry('x'), entry('y')] });
    expect(etaMs(s, live())).toBe(60_000);
    // A deepen from rung 1 to 2 costs only the missing rungs.
    expect(etaMs(snap({ queued: [entry('x', { target: 'maximum', firstRung: 1 })] }), live())).toBe(60 * (400 + 1500));
  });

  it('counts only what is left of the running game', () => {
    const s = snap({ active: entry('a') });
    // Pass 0 at position 30 of 60: 30 x 100 left there, then all of the deep pass.
    expect(etaMs(s, live(ev({ pass: 0, index: 29 })))).toBe(30 * 100 + 60 * 400);
    expect(etaMs(s, live(ev({ pass: 1, index: 9 })))).toBe(50 * 400);
    expect(etaMs(s, live())).toBe(60 * 100 + 60 * 400);
  });

  it('says nothing while a needed rung has never been timed', () => {
    const s = snap({ queued: [entry('x')], msPerPosition: [100, null, null] });
    expect(etaMs(s, live())).toBeNull();
    // A fast-only queue needs only the timed rung.
    expect(etaMs(snap({ queued: [entry('x', { target: 'fast' })], msPerPosition: [100, null, null] }), live())).toBe(6000);
  });

  it('prices games the list does not show like the average listed one', () => {
    const s = snap({ queued: [entry('x', { target: 'fast' })], queuedCount: 5 });
    expect(etaMs(s, live())).toBe(5 * 6000);
  });

  it('assumes a typical game size when the backend did not say', () => {
    const s = snap({ queued: [entry('x', { target: 'fast', positions: 0 })] });
    expect(etaMs(s, live())).toBe(80 * 100);
  });

  it('words a duration in minutes', () => {
    expect(formatEta(20_000)).toBe('under a minute');
    expect(formatEta(5 * 60_000)).toBe('about 5 min');
    expect(formatEta(59.7 * 60_000)).toBe('about 1 h');
    expect(formatEta(80 * 60_000)).toBe('about 1 h 20 min');
    expect(formatEta(120 * 60_000)).toBe('about 2 h');
  });
});

describe('queue panel', () => {
  it('has nothing to say for an idle queue', () => {
    expect(queueView(null, live(), 0)).toBeNull();
    expect(queueView(snap(), live(), 3)).toBeNull();
  });

  it('numbers the running game among the finished and the waiting', () => {
    const s = snap({ active: entry('a'), queued: [entry('x'), entry('y')] });
    const v = queueView(s, live(ev({ pass: 1, index: 29, depth: 18 })), 2)!;
    expect(v.total).toBe(5);
    expect(v.position).toBe(3);
    expect(v.detail).toBe('pass 2 of 2 · depth 18 · 50%');
    // 2 finished + half of the running game's plan (rung 0 done, rung 1 half) out of 5.
    expect(v.fraction).toBeCloseTo((2 + 0.75) / 5, 5);
    expect(v.paused).toBe(false);
  });

  it('counts passes of a deepen run from its first missing rung', () => {
    const s = snap({ active: entry('a', { target: 'maximum', firstRung: 2 }) });
    const v = queueView(s, live(ev({ pass: 2, index: 14, depth: 24 })), 0)!;
    expect(v.detail).toBe('pass 1 of 1 · depth 24 · 25%');
  });

  it('shows no detail before the first position lands and keeps the pause flag', () => {
    const s = snap({ paused: true, active: entry('a') });
    const v = queueView(s, live(ev({ status: 'queued', index: undefined, total: 0 })), 0)!;
    expect(v.detail).toBe('');
    expect(v.paused).toBe(true);
    expect(activeFraction(entry('a'), undefined)).toBe(0);
  });

  it('follows the game that runs while the rest of the queue is paused', () => {
    const s = snap({ paused: true, active: entry('a'), activeGames: [entry('a'), entry('b')], queued: [entry('x')] });
    expect(queueView(s, live(), 0)).toMatchObject({ paused: true, running: 2, searching: 0, current: null });
    const through = { ...s, letThrough: ['b'] };
    const v = queueView(through, live({ ...ev({ pass: 0, index: 29, depth: 12 }), gameId: 'b' }), 0)!;
    expect(v).toMatchObject({ paused: true, running: 2, searching: 1, current: 'b' });
    expect(queueView({ ...s, letThrough: ['a', 'b'] }, live(), 0)).toMatchObject({ searching: 2, current: null });
    expect(v.detail).toContain('depth 12');
    expect(heldByPause(through, 'a')).toBe(true);
    expect(heldByPause(through, 'b')).toBe(false);
    expect(heldByPause({ ...s, paused: false }, 'a')).toBe(false);
  });

  it('shows a queue that is only waiting (paused before the first game started)', () => {
    const v = queueView(snap({ paused: true, queued: [entry('x'), entry('y')] }), live(), 0)!;
    expect(v.total).toBe(2);
    expect(v.position).toBe(0);
    expect(v.fraction).toBe(0);
  });

  it('scales ETA by concurrent workers and aggregates progress across active games', () => {
    const a = entry('a', { target: 'deep', firstRung: 1 });
    const b = entry('b', { target: 'deep', firstRung: 1 });
    const c = entry('c', { target: 'deep', firstRung: 1 });
    const d = entry('d', { target: 'deep', firstRung: 1 });
    const s = snap({
      active: a,
      activeGames: [a, b],
      queued: [c, d],
      queuedCount: 2,
      workers: 2,
    });
    // a is 50% through rung 1 (30 left), b is 0% (60 left), c and d are 60 each -> 210 positions * 400ms / 2 workers = 42_000 ms
    const map = live(ev({ gameId: 'a', pass: 1, index: 29, depth: 18 }));
    expect(etaMs(s, map)).toBe(42_000);
    const v = queueView(s, map, 1)!;
    expect(v.total).toBe(5);
    expect(v.running).toBe(2);
    expect(v.detail).toBe('2 in parallel · depth 18');
    // 1 finished + 0.5 of a + 0 of b out of 5 games = 0.3
    expect(v.fraction).toBeCloseTo(1.5 / 5, 5);
  });
});
