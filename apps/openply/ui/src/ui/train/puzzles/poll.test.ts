import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startPoll } from './poll';

describe('startPoll (puzzle download progress)', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('never overlaps ticks: a slow call skips the intervals that come round meanwhile', async () => {
    let calls = 0;
    let release: (() => void) | null = null;
    const poll = startPoll(() => {
      calls++;
      return new Promise<boolean>((resolve) => {
        release = () => resolve(true);
      });
    }, 500, () => undefined);
    await vi.advanceTimersByTimeAsync(500);
    expect(calls).toBe(1);
    await vi.advanceTimersByTimeAsync(2000);
    expect(calls).toBe(1);
    release!();
    await vi.advanceTimersByTimeAsync(500);
    expect(calls).toBe(2);
    poll.stop();
  });

  it('reports a failing tick instead of leaving an unhandled rejection, and keeps polling', async () => {
    const errors: unknown[] = [];
    let calls = 0;
    const poll = startPoll(async () => {
      calls++;
      if (calls === 1) throw new Error('status unavailable');
      return true;
    }, 500, (error) => errors.push(error));
    await vi.advanceTimersByTimeAsync(1000);
    expect(errors).toHaveLength(1);
    expect((errors[0] as Error).message).toBe('status unavailable');
    expect(calls).toBe(2);
    poll.stop();
  });

  it('stops when the tick says the download is over, or on stop()', async () => {
    let calls = 0;
    const done = startPoll(async () => {
      calls++;
      return false;
    }, 500, () => undefined);
    await vi.advanceTimersByTimeAsync(3000);
    expect(calls).toBe(1);
    expect(done.stopped).toBe(true);

    let other = 0;
    const stopped = startPoll(async () => {
      other++;
      return true;
    }, 500, () => undefined);
    stopped.stop();
    await vi.advanceTimersByTimeAsync(3000);
    expect(other).toBe(0);
  });
});
