import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  addResult, connectTrainingResults, emptyTotals, loadTrainingTotals, recordTraining, resetTrainingResults,
  type TrainingBaseline, type TrainingResult, type TrainingSection, type TrainingTotals,
} from './trainingResults';

const CLOCK = 'openply.train.clock.stats.v1';
const PENDING = 'openply.train.results.pending.v1';
const earlierClock = { completed: 10, totalCombined: 700, totalMoveScore: 600, totalTimeScore: 800, bestCombined: 95 };

/** The archive's rules: an id counts once, a baseline counts once, deleted games are not stored. */
class FakeArchive {
  results = new Map<string, TrainingResult>();
  baselines = new Map<TrainingSection, TrainingBaseline>();
  deleted = new Set<string>();
  down = false;
  reject = new Set<string>();

  recordTrainingResult = async (result: TrainingResult): Promise<boolean> => {
    if (this.down || this.reject.has(result.id)) throw new Error('database is locked');
    if (result.game_id && this.deleted.has(result.game_id)) return false;
    if (!this.results.has(result.id)) this.results.set(result.id, result);
    return true;
  };

  importTrainingBaseline = async (section: TrainingSection, baseline: TrainingBaseline): Promise<boolean> => {
    if (this.down) throw new Error('database is locked');
    if (this.baselines.has(section)) return false;
    this.baselines.set(section, baseline);
    return true;
  };

  trainingTotals = async (section: TrainingSection): Promise<TrainingTotals> => {
    if (this.down) throw new Error('database is locked');
    const base = this.baselines.get(section);
    const start = base ? { ...emptyTotals(), ...base, undated: base.completed } : emptyTotals();
    return [...this.results.values()].filter((r) => r.section === section).reduce(addResult, start);
  };
}

function result(id: string, score = 50, game_id: string | null = null): TrainingResult {
  return {
    id, section: 'clock', drill_id: `drill:${id}`, game_id, ply: game_id ? 12 : null, solved: null, score,
    elapsed_ms: null, details: { move: score, time: 40 }, finished_at: 1_000,
  };
}

let stored: Map<string, string>;
beforeEach(() => {
  resetTrainingResults();
  stored = new Map();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => void stored.set(key, value),
    removeItem: (key: string) => void stored.delete(key),
  });
});
afterEach(() => vi.unstubAllGlobals());

describe('training results', () => {
  it('carries the earlier totals over once, however often it starts', async () => {
    stored.set(CLOCK, JSON.stringify(earlierClock));
    const archive = new FakeArchive();
    await connectTrainingResults(archive);
    await connectTrainingResults(archive);
    await recordTraining(archive, result('a', 100));
    expect(await loadTrainingTotals(archive, 'clock')).toEqual({
      completed: 11, undated: 10, solved: 0, score_sum: 800, best_score: 100, details: { move: 700, time: 840 },
    });
    // An archive restored from an older backup takes them again.
    expect(await loadTrainingTotals(new FakeArchive(), 'clock')).toMatchObject({ completed: 10, undated: 10 });
  });

  it.each(['not json', 'null', '[]', '{"completed":0}', '{"completed":-3}', '{"completed":"x"}'])(
    'ignores unusable earlier totals: %s', async (raw) => {
      stored.set(CLOCK, raw);
      const archive = new FakeArchive();
      await connectTrainingResults(archive);
      expect(archive.baselines.size).toBe(0);
    });

  it('keeps a result the archive did not take, counts it, and sends it on the next start', async () => {
    const archive = new FakeArchive();
    archive.down = true;
    await expect(recordTraining(archive, result('a'))).rejects.toThrow('locked');
    await expect(loadTrainingTotals(archive, 'clock')).rejects.toThrow('locked');
    resetTrainingResults(); // the app closes
    archive.down = false;
    await connectTrainingResults(archive);
    expect([...archive.results.keys()]).toEqual(['a']);
    expect(stored.has(PENDING)).toBe(false);
    expect((await loadTrainingTotals(archive, 'clock')).completed).toBe(1);
  });

  it('counts a result once when the reply was lost after it was stored', async () => {
    const archive = new FakeArchive();
    const save = archive.recordTrainingResult;
    archive.recordTrainingResult = async (r) => { await save(r); throw new Error('connection lost'); };
    await expect(recordTraining(archive, result('a'))).rejects.toThrow('lost');
    archive.recordTrainingResult = save;
    expect((await loadTrainingTotals(archive, 'clock')).completed).toBe(1);
  });

  it('does not report a good save as failed because an older one still fails', async () => {
    const archive = new FakeArchive();
    archive.reject.add('stuck');
    await expect(recordTraining(archive, result('stuck'))).rejects.toThrow();
    await expect(recordTraining(archive, result('fine'))).resolves.toBeUndefined();
    expect((await loadTrainingTotals(archive, 'clock')).completed).toBe(2);
  });

  it('neither misses nor doubles a result recorded while the totals load', async () => {
    const archive = new FakeArchive();
    const loading = loadTrainingTotals(archive, 'clock');
    const saving = recordTraining(archive, result('a'));
    expect((await loading).completed).toBe(1);
    await saving;
    expect((await loadTrainingTotals(archive, 'clock')).completed).toBe(1);
  });

  it('drops a waiting result whose game was deleted', async () => {
    const archive = new FakeArchive();
    archive.down = true;
    await expect(recordTraining(archive, result('a', 50, 'chesscom:42'))).rejects.toThrow();
    archive.down = false;
    archive.deleted.add('chesscom:42');
    expect((await loadTrainingTotals(archive, 'clock')).completed).toBe(0);
    expect(stored.has(PENDING)).toBe(false);
  });

  it('keeps results in the browser when there is no archive, or for the session without storage', async () => {
    stored.set(CLOCK, JSON.stringify(earlierClock));
    await recordTraining({}, result('a', 100));
    resetTrainingResults();
    expect(await loadTrainingTotals({}, 'clock')).toMatchObject({ completed: 11, undated: 10, best_score: 100 });

    vi.stubGlobal('localStorage', undefined);
    await recordTraining({}, result('b'));
    expect((await loadTrainingTotals({}, 'clock')).completed).toBe(1);
  });
});
