import { afterEach, expect, it, vi } from 'vitest';
import type { ReviewSource } from '../data/source';
import type { PositionEvaluation } from '../data/types';
import { LiveSearch, liveSearchRunning, onLiveSearch } from './liveSearch';

afterEach(() => { vi.unstubAllGlobals(); });

it('follows the board, ignores stale replies even after undo, and stops on exit', () => {
  const requests: { send: (ev: PositionEvaluation) => void; signal: AbortSignal }[] = [];
  const source = {
    analyseInfinite(_fen: string, send: (ev: PositionEvaluation) => void, signal: AbortSignal) {
      requests.push({ send, signal });
      return new Promise<void>(() => {});
    },
  } as ReviewSource;
  const refresh = vi.fn();
  const live = new LiveSearch();
  let paint = () => {};
  vi.stubGlobal('requestAnimationFrame', (callback: () => void) => {
    paint = callback;
    return 1;
  });
  vi.stubGlobal('cancelAnimationFrame', vi.fn());
  live.follow(source, 'A', refresh);
  live.follow(source, 'A', refresh);
  expect(requests.length).toBe(1);
  requests[0]!.send({ fen: 'A', depth: 12, lines: [] });
  requests[0]!.send({ fen: 'A', depth: 11, lines: [] });
  paint();
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(live.evaluation?.depth).toBe(12);
  live.follow(source, 'B', refresh);
  expect(requests[0]!.signal.aborted).toBe(true);
  expect(live.evaluation).toBeNull();
  live.follow(source, 'A', refresh);
  requests[0]!.send({ fen: 'A', depth: 30, lines: [] });
  requests[2]!.send({ fen: 'B', depth: 31, lines: [] });
  expect(live.evaluation).toBeNull();
  requests[2]!.send({ fen: 'A', depth: 3, lines: [] });
  expect(live.evaluation?.depth).toBe(3);
  live.stop();
  expect(requests[2]!.signal.aborted).toBe(true);
  expect(live.running).toBe(false);
});

it('tells the engine light when a search starts, ends by itself, or is stopped', async () => {
  let finish = () => {};
  const source = {
    analyseInfinite: () => new Promise<void>((resolve) => { finish = resolve; }),
  } as unknown as ReviewSource;
  const seen: boolean[] = [];
  const off = onLiveSearch(() => seen.push(liveSearchRunning()));
  const live = new LiveSearch();
  live.follow(source, 'A', () => {});
  finish();
  await vi.waitFor(() => expect(live.running).toBe(false));
  live.follow(source, 'B', () => {});
  live.stop();
  live.stop();
  off();
  expect(seen).toEqual([true, false, true, false]);
});
