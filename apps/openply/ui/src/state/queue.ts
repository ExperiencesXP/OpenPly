import type { AppSource, QueueSnapshot, Unsubscribe } from '../data/appTypes';
import { activeEntries, queueView, type QueueView } from '../logic/queue';
import type { LimitSettings } from '../logic/timedAnalysis';
import type { LiveModel } from './live';

type Listener = (snapshot: QueueSnapshot | null) => void;
type QueueSource = Pick<AppSource, 'analysisQueue' | 'onAnalysisQueue' | 'pauseAnalysis' | 'resumeAnalysis' | 'cancelAllAnalysis'>;

/**
 * The analysis queue as the desktop shell reports it: what is running, what waits, whether it is
 * paused. Shared by the library's queue panel and the nav indicator. Progress inside the running
 * game still comes from {@link LiveModel}; this adds the queue around it.
 */
export class QueueModel {
  snapshot: QueueSnapshot | null = null;
  /** Why the queue could not be read; null once it could. An unread queue is not an empty one. */
  error: unknown = null;
  /** Games that ended (analysed or failed) since the queue was last idle: the "N of M" numerator. */
  finished = 0;
  private readonly listeners = new Set<Listener>();
  private unlisten: Unsubscribe | null = null;
  private unlive: Unsubscribe;
  private disposed = false;
  private version = 0;

  constructor(
    private readonly source: QueueSource,
    private readonly live: LiveModel,
    private readonly getSettings?: () => LimitSettings,
  ) {
    this.unlive = live.on((p) => {
      // A pass-level event with the target reached, or a failure, closes one game of the run.
      if ((p.status === 'complete' && p.index == null) || p.status === 'failed') {
        this.finished++;
        this.emit();
      }
    });
    void source.onAnalysisQueue((s) => this.apply(s)).then((off) => {
      if (this.disposed) off();
      else this.unlisten = off;
    });
    void this.refresh();
  }

  /** Read the queue once (startup, or after a missed event). A newer event always wins. */
  async refresh(): Promise<void> {
    const version = this.version;
    try {
      const snapshot = await this.source.analysisQueue();
      if (version === this.version) this.apply(snapshot);
    } catch (error) {
      if (version !== this.version) return;
      this.error = error;
      this.emit();
    }
  }

  private apply(snapshot: QueueSnapshot): void {
    this.version++;
    this.snapshot = snapshot;
    this.error = null;
    if (activeEntries(snapshot).length === 0 && snapshot.queuedCount === 0) this.finished = 0;
    this.emit();
  }

  /** What the panel shows; null when the queue is idle. */
  view(): QueueView | null {
    return queueView(this.snapshot, this.live.map, this.finished, this.getSettings?.());
  }

  /** Games running or waiting. */
  get count(): number {
    return this.snapshot ? this.snapshot.queuedCount + activeEntries(this.snapshot).length : 0;
  }

  get paused(): boolean {
    return this.snapshot?.paused ?? false;
  }

  subscribe(listener: Listener): Unsubscribe {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private emit(): void {
    for (const l of this.listeners) l(this.snapshot);
  }

  pause(): Promise<void> {
    return this.source.pauseAnalysis();
  }

  resume(): Promise<void> {
    return this.source.resumeAnalysis();
  }

  cancelAll(): Promise<number> {
    return this.source.cancelAllAnalysis();
  }

  dispose(): void {
    this.disposed = true;
    this.unlisten?.();
    this.unlive();
    this.listeners.clear();
  }
}
