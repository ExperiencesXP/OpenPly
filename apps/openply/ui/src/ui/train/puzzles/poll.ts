export interface Poller {
  stop(): void;
  readonly stopped: boolean;
}

/**
 * Run `tick` every `ms` until it resolves `false` or `stop()` is called.
 *
 * One tick at a time: an interval that comes round while the previous tick is still waiting (a slow
 * IPC call) is skipped, so answers can never land out of order. A tick that throws is reported to
 * `onError` and polling carries on; nothing is left as an unhandled rejection.
 */
export function startPoll(tick: () => Promise<boolean>, ms: number, onError: (error: unknown) => void): Poller {
  let stopped = false;
  let inFlight = false;
  const timer = setInterval(() => {
    if (stopped || inFlight) return;
    inFlight = true;
    Promise.resolve()
      .then(tick)
      .then((keepGoing) => {
        if (!keepGoing) poller.stop();
      })
      .catch((error: unknown) => {
        if (!stopped) onError(error);
      })
      .finally(() => {
        inFlight = false;
      });
  }, ms);
  const poller: Poller = {
    stop() {
      if (stopped) return;
      stopped = true;
      clearInterval(timer);
    },
    get stopped() {
      return stopped;
    },
  };
  return poller;
}
