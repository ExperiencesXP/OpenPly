import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_TIME_LIMITS,
  deepenChoices,
  formatDeepenChoice,
  formatSeconds,
  storedSatisfiesTarget,
  timeCeilingMs,
  validateTimeLimits,
} from './timedAnalysis';
import { batchDeepenChoices, batchFacts, etaMs, needsAnalysis, queueView } from './queue';
import { analysisRev, analysisSummary, needsContinuing } from './refine';
import { rowAnalysis } from './library';
import type { AnalysisProgress, ContinuousStatus, LibraryRow, QueueSnapshot } from '../data/appTypes';
import type { ReviewSettings } from '../data/types';
import { DEFAULT_SETTINGS } from '../data/types';

const timeSettings = (overrides: Partial<ReviewSettings> = {}): ReviewSettings => ({
  ...DEFAULT_SETTINGS,
  analysis_limit_mode: 'time',
  engine_time_limits: { ...DEFAULT_TIME_LIMITS },
  ...overrides,
});

describe('timedAnalysis helpers', () => {
  it('validates seconds per position and minimum depth', () => {
    expect(validateTimeLimits('0.5', '2', '8', '12')).toEqual({
      ok: true,
      limits: { fast_ms: 500, deep_ms: 2000, maximum_ms: 8000, min_depth: 12 },
    });
    expect(validateTimeLimits('0,5', '1,5', '6', '14')).toEqual({
      ok: true,
      limits: { fast_ms: 500, deep_ms: 1500, maximum_ms: 6000, min_depth: 14 },
    });
    expect(validateTimeLimits('0.05', '2', '8', '12').ok).toBe(false);
    expect(validateTimeLimits('0.5', '2', '90', '12').ok).toBe(false);
    expect(validateTimeLimits('3', '2', '8', '12').ok).toBe(false);
    expect(validateTimeLimits('0.5', '2', '8', '4').ok).toBe(false);
    expect(validateTimeLimits('0.5', '2', '8', '31').ok).toBe(false);
  });

  it('decides completion and deepen options in Time mode vs Depth mode', () => {
    const s = timeSettings();
    // Depth-only game (no search_ms) below depth 30 does not satisfy Time mode rungs.
    expect(storedSatisfiesTarget(18, null, 'fast', s)).toBe(false);
    // Position already >= 30 plies satisfies any timed rung without re-searching.
    expect(storedSatisfiesTarget(30, null, 'maximum', s)).toBe(true);
    // Timed game at 2 s with min depth 12 satisfies fast and deep, not maximum.
    expect(storedSatisfiesTarget(14, 2000, 'fast', s)).toBe(true);
    expect(storedSatisfiesTarget(14, 2000, 'deep', s)).toBe(true);
    expect(storedSatisfiesTarget(14, 2000, 'maximum', s)).toBe(false);
    // Below min_depth does not satisfy even if time was spent.
    expect(storedSatisfiesTarget(10, 8000, 'fast', s)).toBe(false);

    const choices = deepenChoices(14, 500, s);
    expect(choices.map((c) => c.target)).toEqual(['deep', 'maximum']);
    expect(choices.map(formatDeepenChoice)).toEqual([
      'Deepen: 2 s per position',
      'Deepen: 8 s per position',
    ]);
    expect(deepenChoices(15, 8000, s)).toEqual([]);
    expect(deepenChoices(30, null, s)).toEqual([]);

    // Depth mode stays unchanged.
    const depthChoices = deepenChoices(12, null, DEFAULT_SETTINGS);
    expect(depthChoices.map(formatDeepenChoice)).toEqual([
      'Deepen to depth 18',
      'Deepen to depth 24',
    ]);
    expect(formatSeconds(500)).toBe('0.5 s');
    expect(formatSeconds(2000)).toBe('2 s');
  });

  it('supports Time mode in queue ETA, batch selection, library rows and review summary', () => {
    const s = timeSettings();
    const rowFast: LibraryRow = {
      id: 'g1',
      title: 'A vs B',
      subtitle: 'Game · 1-0',
      platform: 'lichess',
      result: '1-0',
      speed: 'blitz',
      started_at: 1000,
      accuracy: 85,
      analysed: true,
      analysis_depth: 15,
      analysis_search_ms: 500,
    };
    const rowMax: LibraryRow = {
      ...rowFast,
      id: 'g2',
      analysis_depth: 19,
      analysis_search_ms: 8000,
    };

    expect(needsAnalysis(rowFast, 'deep', null, s)).toBe(true);
    expect(needsAnalysis(rowMax, 'maximum', null, s)).toBe(false);
    const facts = batchFacts([rowFast, rowMax], new Set(['g1', 'g2']), 'deep', null, s);
    expect(facts.analyse).toEqual(['g1']);
    const batchDeepen = batchDeepenChoices([rowFast, rowMax], new Set(['g1', 'g2']), s);
    expect(batchDeepen.map((o) => [o.target, o.ids])).toEqual([
      ['deep', ['g1']],
      ['maximum', ['g1']],
    ]);

    const rFast = rowAnalysis(rowFast, new Map(), 24, s);
    expect(rFast).toMatchObject({ state: 'complete', depth: 15, searchMs: 500, deepen: true });
    const rMax = rowAnalysis(rowMax, new Map(), 24, s);
    expect(rMax).toMatchObject({ state: 'complete', depth: 19, searchMs: 8000, deepen: false });

    // Queue ETA uses configured rung time before msPerPosition is measured.
    const snap: QueueSnapshot = {
      paused: false,
      active: { id: 'g1', target: 'deep', positions: 40, firstRung: 0 },
      queued: [],
      queuedCount: 0,
      msPerPosition: [null, null, null],
    };
    const live = new Map<string, AnalysisProgress>([
      ['g1', { gameId: 'g1', pass: 0, index: 19, total: 40, depth: 12, searchMs: 500, status: 'running', target: 'deep', passes: 2 }],
    ]);
    // 20 positions left at 500ms + 40 positions at 2000ms = 90_000 ms
    expect(etaMs(snap, live, s)).toBe(90_000);
    expect(queueView(snap, live, 0, s)?.detail).toContain('0.5 s');

    // Review analysisSummary reports honest guaranteed depth + time budget and continuous status.
    const sum = analysisSummary(null, { status: 'complete', depth: 15, search_ms: 2000 }, 24, 18, s, null, 'deep');
    expect(sum.text).toBe('Depth 15 · 2 s');
    expect(sum.deepenTo).toBe(12);

    const cont: ContinuousStatus = {
      phase: 'running',
      gameId: 'g1',
      currentDepth: 15,
      targetDepth: 17,
      targetMs: 4000,
      index: 19,
      total: 40,
      passCompleted: false,
    };
    const contSum = analysisSummary(null, { status: 'complete', depth: 15, search_ms: 2000 }, 24, 18, s, cont, 'deep');
    expect(contSum.busy).toBe(true);
    expect(contSum.continuousBusy).toBe(true);
    expect(contSum.text).toBe('Deepening to d17 (4 s) · 50%');

    expect(
      analysisRev({ status: 'complete', depth: 15, search_ms: 500, created_at: 1 }),
    ).not.toBe(
      analysisRev({ status: 'complete', depth: 15, search_ms: 2000, created_at: 1 }),
    );
    expect(needsContinuing({ status: 'partial', depth: 14, search_ms: 500 }, 18, s, 'fast')).toBe(false);
    expect(needsContinuing({ status: 'partial', depth: 14, search_ms: 500 }, 18, s, 'deep')).toBe(true);
  });

  it('recognises ceiling-capped positions below min_depth as covered', () => {
    const s = timeSettings();
    expect(timeCeilingMs(500)).toBe(30_000);
    expect(timeCeilingMs(2000)).toBe(30_000);
    expect(timeCeilingMs(8000)).toBe(48_000);

    // Below min_depth (12) and below ceiling: not satisfied.
    expect(storedSatisfiesTarget(10, 8000, 'fast', s)).toBe(false);
    // Hit 30 s ceiling: satisfies fast (0.5 s) and deep (2 s), still offers maximum (8 s / 48 s ceiling).
    expect(storedSatisfiesTarget(10, 30_000, 'fast', s)).toBe(true);
    expect(storedSatisfiesTarget(10, 30_000, 'deep', s)).toBe(true);
    expect(storedSatisfiesTarget(10, 30_000, 'maximum', s)).toBe(false);
    expect(deepenChoices(10, 30_000, s).map((c) => c.target)).toEqual(['maximum']);
    // Hit maximum ceiling (48 s): satisfies maximum and offers no redundant deepen options.
    expect(storedSatisfiesTarget(10, 48_000, 'maximum', s)).toBe(true);
    expect(deepenChoices(10, 48_000, s)).toEqual([]);
  });

  it('parses the shared Rust/TypeScript ContinuousStatus wire contract verbatim', () => {
    const raw = readFileSync(
      resolve(__dirname, '../../../../../spec/continuous-status-contract.json'),
      'utf8',
    );
    const fixture = JSON.parse(raw) as Record<string, ContinuousStatus>;
    const expectedKeys = [
      'currentDepth',
      'gameId',
      'index',
      'passCompleted',
      'phase',
      'targetDepth',
      'targetMs',
      'total',
    ];
    expect(Object.keys(fixture).sort()).toEqual([
      'idle',
      'maxReached',
      'off',
      'passCompletedTime',
      'runningDepth',
      'runningTime',
      'yielded',
    ]);
    for (const [name, entry] of Object.entries(fixture)) {
      expect(Object.keys(entry).sort(), `keys of ${name}`).toEqual(expectedKeys);
    }

    const depthSum = analysisSummary(
      null,
      { status: 'complete', depth: 18, search_ms: null },
      24,
      18,
      DEFAULT_SETTINGS,
      fixture['runningDepth']!,
      'deep',
    );
    expect(depthSum.busy).toBe(true);
    expect(depthSum.continuousBusy).toBe(true);
    expect(depthSum.text).toBe('Deepening to d20 · 38%');

    const timeSum = analysisSummary(
      null,
      { status: 'complete', depth: 15, search_ms: 2000 },
      24,
      18,
      timeSettings(),
      fixture['runningTime']!,
      'deep',
    );
    expect(timeSum.busy).toBe(true);
    expect(timeSum.continuousBusy).toBe(true);
    expect(timeSum.text).toBe('Deepening to d17 (4 s) · 50%');

    expect(fixture['passCompletedTime']!.passCompleted).toBe(true);
    expect(fixture['passCompletedTime']!.targetMs).toBe(4000);
    expect(fixture['maxReached']!.phase).toBe('max_reached');
    expect(fixture['yielded']!.phase).toBe('yielded');
  });
});
