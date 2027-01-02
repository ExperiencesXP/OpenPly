import { localizeError } from '../i18n/errors';
import type { ReviewSource } from '../data/source';
import type { PositionEvaluation } from '../data/types';

const searching = new Set<LiveSearch>();
const listeners = new Set<() => void>();

/** Whether any board is being searched without a depth limit right now. */
export function liveSearchRunning(): boolean {
  return searching.size > 0;
}

/** Called whenever a board's search starts or ends. */
export function onLiveSearch(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** One subscription per visible board. Even A → B → A must reject the first A's messages. */
export class LiveSearch {
  private controller?: AbortController;
  private frame: number | null = null;
  private fen: string | null = null;
  evaluation: PositionEvaluation | null = null;
  error = '';

  get running(): boolean {
    return searching.has(this);
  }

  private setRunning(on: boolean): void {
    if (on === this.running) return;
    if (on) searching.add(this);
    else searching.delete(this);
    for (const listener of listeners) listener();
  }

  follow(source: ReviewSource, fen: string | null, refresh: () => void): void {
    if (this.fen === fen) return;
    this.stop();
    if (!fen || !source.analyseInfinite) return;
    this.fen = fen;
    this.setRunning(true);
    const controller = new AbortController();
    this.controller = controller;
    const { signal } = controller;
    void source.analyseInfinite(fen, (ev) => {
      if (signal.aborted || ev.fen !== fen || ev.depth < (this.evaluation?.depth ?? 0)) return;
      this.evaluation = ev;
      // Several MultiPV packets can arrive between two paints.
      this.frame ??= requestAnimationFrame(() => {
        this.frame = null;
        refresh();
      });
    }, signal).catch((error: unknown) => {
      if (!signal.aborted) this.error = localizeError(error);
    }).finally(() => {
      if (signal.aborted) return;
      this.setRunning(false);
      refresh();
    });
  }

  stop(): void {
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
    this.controller?.abort();
    this.fen = null;
    this.evaluation = null;
    this.setRunning(false);
    this.error = '';
  }
}
