import { describe, expect, it, vi } from 'vitest';
import type { AnalysisProgress, QueueEntry, QueueSnapshot } from '../data/appTypes';
import { LiveModel } from './live';
import { QueueModel } from './queue';

const entry = (id: string): QueueEntry => ({ id, target: 'deep', positions: 60, firstRung: 0 });
const snap = (over: Partial<QueueSnapshot> = {}): QueueSnapshot => ({
  paused: false,
  active: null,
  queued: [],
  queuedCount: over.queued?.length ?? 0,
  msPerPosition: [null, null, null],
  ...over,
});
const ev = (over: Partial<AnalysisProgress>): AnalysisProgress => ({ gameId: 'a', pass: 1, total: 60, depth: 18, status: 'complete', target: 'deep', ...over });

function setup(initial: QueueSnapshot = snap()) {
  let push: (s: QueueSnapshot) => void = () => undefined;
  const off = vi.fn();
  const source = {
    analysisQueue: vi.fn(async () => initial),
    onAnalysisQueue: vi.fn(async (h: (s: QueueSnapshot) => void) => {
      push = h;
      return off;
    }),
    pauseAnalysis: vi.fn(async () => undefined),
    resumeAnalysis: vi.fn(async () => undefined),
    cancelAllAnalysis: vi.fn(async () => 4),
  };
  const live = new LiveModel({ onAnalysisProgress: async () => () => undefined });
  const model = new QueueModel(source, live);
  return { model, live, source, off, push: (s: QueueSnapshot) => push(s) };
}

describe('QueueModel', () => {
  it('reads the queue at startup and follows the shell\'s events', async () => {
    const { model, push } = setup(snap({ active: entry('a'), queued: [entry('b')] }));
    await vi.waitFor(() => expect(model.snapshot?.active?.id).toBe('a'));
    expect(model.count).toBe(2);
    const seen: (number | undefined)[] = [];
    model.subscribe((s) => seen.push(s?.queuedCount));
    push(snap({ active: entry('b') }));
    expect(model.count).toBe(1);
    expect(seen).toEqual([0]);
  });

  it('lets a newer event win over a slower first read', async () => {
    let resolve: (s: QueueSnapshot) => void = () => undefined;
    const slow = new Promise<QueueSnapshot>((r) => (resolve = r));
    let push: (s: QueueSnapshot) => void = () => undefined;
    const model = new QueueModel(
      {
        analysisQueue: () => slow,
        onAnalysisQueue: async (h) => {
          push = h;
          return () => undefined;
        },
        pauseAnalysis: async () => undefined,
        resumeAnalysis: async () => undefined,
        cancelAllAnalysis: async () => 0,
      },
      new LiveModel({ onAnalysisProgress: async () => () => undefined }),
    );
    await Promise.resolve();
    push(snap({ active: entry('fresh') }));
    resolve(snap({ active: entry('stale') }));
    await slow;
    await Promise.resolve();
    expect(model.snapshot?.active?.id).toBe('fresh');
  });

  it('counts the games that ended during a run and starts over when the queue is idle', async () => {
    const { model, live, push } = setup();
    push(snap({ active: entry('a'), queued: [entry('b'), entry('c')] }));
    live.push(ev({ gameId: 'a' }));
    expect(model.finished).toBe(1);
    // Pass-level partials and position events are not game endings.
    live.push(ev({ gameId: 'b', status: 'partial' }));
    live.push(ev({ gameId: 'b', status: 'running', index: 4 }));
    expect(model.finished).toBe(1);
    live.push(ev({ gameId: 'b', status: 'failed' }));
    expect(model.finished).toBe(2);
    push(snap({ active: entry('c') }));
    expect(model.view()?.total).toBe(3);
    expect(model.view()?.position).toBe(3);
    push(snap());
    expect(model.finished).toBe(0);
    expect(model.view()).toBeNull();
  });

  it('forwards pause, resume and cancel all to the shell', async () => {
    const { model, source } = setup();
    await model.pause();
    await model.resume();
    expect(await model.cancelAll()).toBe(4);
    expect(source.pauseAnalysis).toHaveBeenCalledTimes(1);
    expect(source.resumeAnalysis).toHaveBeenCalledTimes(1);
    expect(source.cancelAllAnalysis).toHaveBeenCalledTimes(1);
  });

  it('keeps why the queue could not be read, until it can be', async () => {
    const live = new LiveModel({ onAnalysisProgress: async () => () => undefined });
    let push: (s: QueueSnapshot) => void = () => undefined;
    const model = new QueueModel(
      {
        analysisQueue: async () => {
          throw new Error('archive locked');
        },
        onAnalysisQueue: async (h) => {
          push = h;
          return () => undefined;
        },
        pauseAnalysis: async () => undefined,
        resumeAnalysis: async () => undefined,
        cancelAllAnalysis: async () => 0,
      },
      live,
    );
    await model.refresh();
    expect(model.snapshot).toBeNull();
    expect(model.count).toBe(0);
    expect(model.paused).toBe(false);
    expect(model.error).toEqual(new Error('archive locked'));
    push(snap());
    expect(model.error).toBeNull();
  });

  it('counts all concurrent active games alongside waiting games', () => {
    const { model, push } = setup();
    push(snap({ active: entry('a'), activeGames: [entry('a'), entry('b')], queued: [entry('c')], queuedCount: 1, workers: 2 }));
    expect(model.count).toBe(3);
    expect(model.view()?.running).toBe(2);
  });

  it('unsubscribes everywhere on dispose', async () => {
    const { model, off } = setup();
    await Promise.resolve();
    await Promise.resolve();
    model.dispose();
    expect(off).toHaveBeenCalled();
  });
});
