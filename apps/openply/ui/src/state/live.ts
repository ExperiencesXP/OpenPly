import type { AnalysisProgress, AppSource, Unsubscribe } from '../data/appTypes';

type Handler = (progress: AnalysisProgress, all: ReadonlyMap<string, AnalysisProgress>) => void;

/**
 * The latest `analysis-progress` per game, shared by the library (row status) and the review
 * (refine in place). One subscription to the shell, any number of listeners.
 */
export class LiveModel {
  private readonly latest = new Map<string, AnalysisProgress>();
  private readonly handlers = new Set<Handler>();
  private unlisten: Unsubscribe | null = null;
  private disposed = false;

  constructor(source: Pick<AppSource, 'onAnalysisProgress'>) {
    void source.onAnalysisProgress((p) => this.push(p)).then((off) => {
      if (this.disposed) off();
      else this.unlisten = off;
    });
  }

  get map(): ReadonlyMap<string, AnalysisProgress> {
    return this.latest;
  }

  /** Feed one event (also used by tests and the preview). */
  push(progress: AnalysisProgress): void {
    // A cancelled game is simply not being analysed any more; the archive is the truth again.
    if (progress.status === 'cancelled') this.latest.delete(progress.gameId);
    else this.latest.set(progress.gameId, progress);
    for (const h of this.handlers) h(progress, this.latest);
  }

  /** Drop a finished entry so the archive's stored status shows again. */
  forget(id: string): void {
    this.latest.delete(id);
  }

  on(handler: Handler): Unsubscribe {
    this.handlers.add(handler);
    return () => this.handlers.delete(handler);
  }

  dispose(): void {
    this.disposed = true;
    this.unlisten?.();
    this.handlers.clear();
  }
}
