import { describe, expect, it } from 'vitest';
import type { AppSource, GradingStatus, RegradeReport } from '../data/appTypes';
import { regradeAll, shouldShowGradingNotice } from './gradingUpdate';

const status = (over: Partial<GradingStatus> = {}): GradingStatus => ({
  current_version: 'openply-grading-14',
  stale_count: 3,
  regradable_count: 3,
  oldest_version: 'openply-grading-13',
  notes: [],
  notice_seen: false,
  ...over,
});

const report = (over: Partial<RegradeReport>): RegradeReport => ({
  updated: 0,
  skipped: 0,
  failed: 0,
  failed_keys: [],
  changed_plies: 0,
  class_deltas: {},
  remaining: 0,
  ...over,
});

describe('shouldShowGradingNotice', () => {
  it('only opens for stale games whose notice has not been seen', () => {
    expect(shouldShowGradingNotice(status())).toBe(true);
    expect(shouldShowGradingNotice(status({ stale_count: 0 }))).toBe(false);
    expect(shouldShowGradingNotice(status({ notice_seen: true }))).toBe(false);
    expect(shouldShowGradingNotice(null)).toBe(false);
  });
});

describe('regradeAll', () => {
  it('loops until nothing regradable remains and sums the deltas', async () => {
    const calls: number[] = [];
    const batches = [
      report({ updated: 2, changed_plies: 3, class_deltas: { brilliant: 2, good: -2 }, remaining: 1 }),
      report({ updated: 1, class_deltas: { brilliant: 1 }, remaining: 0 }),
    ];
    const source = {
      regradeStaleGames: async (limit: number) => {
        calls.push(limit);
        return batches.shift()!;
      },
    } as unknown as AppSource;
    const progress: number[] = [];
    const summary = await regradeAll(source, 3, (done) => progress.push(done), 2);
    expect(calls).toEqual([2, 2]);
    expect(progress).toEqual([0, 2, 3]);
    expect(summary.updated).toBe(3);
    expect(summary.brilliantDelta).toBe(3);
    expect(summary.changedPlies).toBe(3);
    expect(summary.elapsedMs).toBeGreaterThanOrEqual(0);
  });

  it('reports games without evals without repeating a no-op update', async () => {
    let calls = 0;
    const source = {
      regradeStaleGames: async () => {
        calls += 1;
        return report({ skipped: 1, remaining: 0 });
      },
    } as unknown as AppSource;
    const progress: number[] = [];
    const summary = await regradeAll(source, 1, (done) => progress.push(done));
    expect(calls).toBe(1);
    expect(progress).toEqual([0, 0]);
    expect(summary.skipped).toBe(1);
    expect(summary.updated).toBe(0);
  });

  it('excludes a failed game once and continues with the remaining archive', async () => {
    const seen: Array<Array<[string, string]>> = [];
    const batches = [
      report({ failed: 1, failed_keys: [['bad-game', 'stockfish']], remaining: 2 }),
      report({ updated: 2, remaining: 0 }),
    ];
    const source = {
      regradeStaleGames: async (_limit: number, exclude: Array<[string, string]>) => {
        seen.push(exclude.map((key): [string, string] => [...key]));
        return batches.shift()!;
      },
    } as unknown as AppSource;
    const progress: number[] = [];
    const summary = await regradeAll(source, 3, (done) => progress.push(done));
    expect(seen).toEqual([[], [['bad-game', 'stockfish']]]);
    expect(progress).toEqual([0, 1, 3]);
    expect(summary.failed).toBe(1);
    expect(summary.updated).toBe(2);
  });

  it('does not call the backend when no game is regradable', async () => {
    let calls = 0;
    const source = {
      regradeStaleGames: async () => {
        calls += 1;
        return report({ skipped: 2 });
      },
    } as unknown as AppSource;
    const summary = await regradeAll(source, 0);
    expect(calls).toBe(0);
    expect(summary.updated).toBe(0);
  });
});
