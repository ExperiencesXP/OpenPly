import { describe, expect, it } from 'vitest';
import type { AppSource, GradingStatus, RegradeReport } from '../data/appTypes';
import { regradeAll, shouldShowGradingNotice } from './gradingUpdate';

const status = (over: Partial<GradingStatus> = {}): GradingStatus => ({
  current_version: 'openply-grading-14',
  stale_count: 3,
  oldest_version: 'openply-grading-13',
  notes: [],
  notice_seen: false,
  ...over,
});

const report = (over: Partial<RegradeReport>): RegradeReport => ({
  updated: 0, skipped: 0, failed: 0, changed_plies: 0, class_deltas: {}, remaining: 0, unreachable: 0, ...over,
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
    const calls: Array<[number, number]> = [];
    const batches = [
      report({ updated: 2, changed_plies: 3, class_deltas: { brilliant: 2, good: -2 }, remaining: 1 }),
      report({ updated: 1, class_deltas: { brilliant: 1 }, remaining: 0 }),
    ];
    const source = {
      regradeStaleGames: async (limit: number, skip: number) => {
        calls.push([limit, skip]);
        return batches.shift()!;
      },
    } as unknown as AppSource;
    const progress: number[] = [];
    const summary = await regradeAll(source, 3, (done) => progress.push(done), 2);
    expect(calls).toEqual([[2, 0], [2, 0]]);
    expect(progress).toEqual([0, 2, 3]);
    expect(summary.updated).toBe(3);
    expect(summary.brilliantDelta).toBe(3);
    expect(summary.changedPlies).toBe(3);
  });

  it('passes unreachable games back as skip and stops when a batch does no work', async () => {
    const seen: number[] = [];
    const source = {
      regradeStaleGames: async (_limit: number, skip: number) => {
        seen.push(skip);
        return skip === 0 ? report({ skipped: 1, unreachable: 1, remaining: 1 }) : report({ remaining: 1, unreachable: 1 });
      },
    } as unknown as AppSource;
    const summary = await regradeAll(source, 2);
    expect(seen).toEqual([0, 1]);
    expect(summary.skipped).toBe(1);
  });
});
