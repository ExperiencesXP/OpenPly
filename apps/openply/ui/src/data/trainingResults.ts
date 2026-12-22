import type { AppSource } from './appTypes';

/** Results of the Clock, Calculation and Blunder Shield drills, stored in the archive. */

export type TrainingSection = 'clock' | 'calculation' | 'blunder_shield';

export interface TrainingResult {
  /** Sending the same id again does not count it twice. */
  id: string;
  section: TrainingSection;
  drill_id: string;
  game_id: string | null;
  ply: number | null;
  /** null for drills that are scored rather than passed or failed. */
  solved: boolean | null;
  /** 0 to 100; null for drills that are only passed or failed. */
  score: number | null;
  elapsed_ms: number | null;
  details: Record<string, number>;
  finished_at: number;
}

/** Totals a section kept in localStorage before results were stored one by one. */
export interface TrainingBaseline {
  completed: number;
  score_sum: number;
  best_score: number;
  details: Record<string, number>;
}

export interface TrainingTotals extends TrainingBaseline {
  /** How many of `completed` come from the earlier totals and so have no date. */
  undated: number;
  solved: number;
}

type TrainingStore = Pick<AppSource, 'recordTrainingResult' | 'importTrainingBaseline' | 'trainingTotals'>;

/** Results the archive has not confirmed yet. Without the commands (the browser preview) all of them. */
const PENDING_KEY = 'openply.train.results.pending.v1';

const EARLIER: Partial<Record<TrainingSection, { key: string; sum: string; best: string; details: Record<string, string> }>> = {
  clock: {
    key: 'openply.train.clock.stats.v1', sum: 'totalCombined', best: 'bestCombined',
    details: { move: 'totalMoveScore', time: 'totalTimeScore' },
  },
  calculation: {
    key: 'openply.train.calculation.stats.v1', sum: 'totalScore', best: 'bestScore',
    details: { accurate_plies: 'totalDepth', legality: 'totalLegality' },
  },
};

let memory: TrainingResult[] = [];
/** One archive call at a time, so totals never miss or double a result that is being saved. */
let queue: Promise<unknown> = Promise.resolve();

function inOrder<T>(task: () => Promise<T>): Promise<T> {
  const run = queue.then(task);
  queue = run.catch(() => undefined);
  return run;
}

function readPending(): TrainingResult[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(PENDING_KEY) ?? '[]');
    const kept = Array.isArray(stored) ? stored.filter((r): r is TrainingResult => typeof r?.id === 'string') : [];
    return [...kept, ...memory.filter((r) => !kept.some((k) => k.id === r.id))];
  } catch {
    return memory.slice();
  }
}

function writePending(items: TrainingResult[]): void {
  try {
    if (items.length) localStorage.setItem(PENDING_KEY, JSON.stringify(items));
    else localStorage.removeItem(PENDING_KEY);
    memory = [];
  } catch {
    // No storage: keep them for this session.
    memory = items;
  }
}

export function emptyTotals(): TrainingTotals {
  return { completed: 0, undated: 0, solved: 0, score_sum: 0, best_score: 0, details: {} };
}

export function addResult(totals: TrainingTotals, result: TrainingResult): TrainingTotals {
  const details = { ...totals.details };
  for (const [key, value] of Object.entries(result.details)) details[key] = (details[key] ?? 0) + value;
  return {
    completed: totals.completed + 1,
    undated: totals.undated,
    solved: totals.solved + (result.solved ? 1 : 0),
    score_sum: totals.score_sum + (result.score ?? 0),
    best_score: Math.max(totals.best_score, result.score ?? 0),
    details,
  };
}

function earlierTotals(section: TrainingSection): TrainingBaseline | null {
  const shape = EARLIER[section];
  if (!shape) return null;
  let stored: Record<string, unknown>;
  try {
    stored = JSON.parse(localStorage.getItem(shape.key) ?? 'null') as Record<string, unknown>;
  } catch {
    return null;
  }
  if (!stored || typeof stored !== 'object') return null;
  const number = (field: string) => {
    const value = Number(stored[field]);
    return Number.isFinite(value) && value > 0 ? value : 0;
  };
  const completed = Math.min(Math.floor(number('completed')), 0xffff_ffff);
  if (completed === 0) return null;
  return {
    completed,
    score_sum: number(shape.sum),
    best_score: number(shape.best),
    details: Object.fromEntries(Object.entries(shape.details).map(([key, field]) => [key, number(field)])),
  };
}

/** Send everything that is waiting. Returns what failed, by result id; those stay in the queue. */
async function savePending(source: TrainingStore): Promise<Map<string, unknown>> {
  const failed = new Map<string, unknown>();
  if (!source.recordTrainingResult) return failed;
  for (const result of readPending()) {
    try {
      // `false` means its game was deleted: nothing is left to save either way.
      await source.recordTrainingResult(result);
      writePending(readPending().filter((r) => r.id !== result.id));
    } catch (error) {
      failed.set(result.id, error);
    }
  }
  return failed;
}

/** The archive takes the earlier totals once per section. They stay in localStorage: they are never
 *  added to again, and an archive restored from an older backup can then take them again. */
async function carryOver(source: TrainingStore): Promise<void> {
  if (!source.importTrainingBaseline) return;
  for (const section of Object.keys(EARLIER) as TrainingSection[]) {
    const earlier = earlierTotals(section);
    if (earlier) await source.importTrainingBaseline(section, earlier);
  }
}

/** On start: carry over the earlier totals and send what an earlier session could not save. */
export function connectTrainingResults(source: TrainingStore): Promise<void> {
  return inOrder(async () => {
    await carryOver(source);
    for (const error of (await savePending(source)).values()) throw error;
  });
}

/** Everything recorded for a section, results that are still waiting to be saved included. */
export function loadTrainingTotals(source: TrainingStore, section: TrainingSection): Promise<TrainingTotals> {
  return inOrder(async () => {
    let totals: TrainingTotals;
    if (source.trainingTotals) {
      await carryOver(source);
      await savePending(source);
      totals = await source.trainingTotals(section);
    } else {
      const earlier = earlierTotals(section);
      totals = earlier ? { ...emptyTotals(), ...earlier, undated: earlier.completed } : emptyTotals();
    }
    return readPending().filter((r) => r.section === section).reduce(addResult, totals);
  });
}

/** Save one finished drill. Rejects when the archive did not take it; it is then sent again later. */
export function recordTraining(source: TrainingStore, result: TrainingResult): Promise<void> {
  writePending([...readPending(), result]);
  return inOrder(async () => {
    const failed = await savePending(source);
    if (failed.has(result.id)) throw failed.get(result.id);
  });
}

export function resetTrainingResults(): void {
  memory = [];
  queue = Promise.resolve();
}
