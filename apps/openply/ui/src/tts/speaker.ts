/**
 * Plays neural speech: text is split into sentences, each is synthesised in the worker and queued
 * on a Web Audio timeline the moment it is ready, so the first words play while later ones are
 * still being generated.
 */
import { splitForSynthesis } from './engines';
import type { FileSource, WorkerRequest, WorkerResponse } from './protocol';

export interface SpeakOptions {
  model: string;
  voice: string;
  speed: number;
  gpu: boolean;
  source: FileSource;
}

/** How the model is running on this computer, for the settings to show. */
export interface RuntimeInfo {
  model: string;
  backend: string;
  threads: number;
  loadMs: number;
  /** Seconds of speech per second of compute, over everything said so far; >1 is faster than real time. */
  speedFactor: number | null;
}

/** A request without its id; distributes over the union so each variant keeps its fields. */
type Request = WorkerRequest extends infer R ? (R extends WorkerRequest ? Omit<R, 'id'> : never) : never;

type Pending = { resolve: (r: WorkerResponse) => void; reject: (e: Error) => void };

/** Gap between sentences, seconds. */
const GAP = 0.12;
/** Fade at each end of a clip, seconds, so clips never click. */
const FADE = 0.006;

export class NeuralSpeaker {
  private worker: Worker | null = null;
  private ctx: AudioContext | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private playing: AudioBufferSourceNode[] = [];
  private gen = 0;
  private audioSecs = 0;
  private computeSecs = 0;
  info: RuntimeInfo | null = null;
  onInfo: ((info: RuntimeInfo) => void) | null = null;

  constructor(private readonly makeWorker: () => Worker = () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })) {}

  private request(msg: Request): Promise<WorkerResponse> {
    if (!this.worker) {
      this.worker = this.makeWorker();
      this.worker.onmessage = (e: MessageEvent<WorkerResponse>) => {
        const p = this.pending.get(e.data.id);
        if (!p) return;
        this.pending.delete(e.data.id);
        if (e.data.type === 'error') p.reject(new Error(e.data.message));
        else p.resolve(e.data);
      };
      this.worker.onerror = (e) => {
        for (const p of this.pending.values()) p.reject(new Error(e.message || 'the speech worker failed'));
        this.pending.clear();
        this.worker?.terminate();
        this.worker = null;
      };
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker!.postMessage({ ...msg, id } as WorkerRequest);
    });
  }

  /** Load a model ahead of time so the first sentence does not wait for it. */
  async preload(opts: Omit<SpeakOptions, 'voice' | 'speed'>): Promise<RuntimeInfo> {
    const r = await this.request({ type: 'load', model: opts.model, source: opts.source, gpu: opts.gpu });
    if (r.type !== 'loaded') throw new Error('unexpected reply from the speech worker');
    if (this.info?.model !== opts.model) {
      this.audioSecs = 0;
      this.computeSecs = 0;
    }
    this.info = { model: opts.model, backend: r.backend, threads: r.threads, loadMs: r.ms, speedFactor: this.info?.model === opts.model ? this.info.speedFactor : null };
    this.onInfo?.(this.info);
    return this.info;
  }

  private audio(): AudioContext {
    if (!this.ctx || this.ctx.state === 'closed') this.ctx = new AudioContext();
    void this.ctx.resume();
    return this.ctx;
  }

  /** Synthesise and play `text`. Resolves when it has been said, or at once when cancelled. */
  async speak(text: string, opts: SpeakOptions): Promise<void> {
    this.stopPlayback();
    const gen = ++this.gen;
    const pieces = splitForSynthesis(text);
    if (!pieces.length) return;
    await this.preload(opts);
    if (gen !== this.gen) return;
    const ctx = this.audio();
    let at = ctx.currentTime + 0.05;
    let last: Promise<void> = Promise.resolve();
    // Ask for every piece up front; the worker answers them in order, so later sentences are
    // ready by the time the earlier ones finish playing.
    const results = pieces.map((piece) =>
      this.request({ type: 'synth', model: opts.model, source: opts.source, gpu: opts.gpu, text: piece, voice: opts.voice, speed: opts.speed }),
    );
    for (const r of results) {
      const res = await r;
      if (gen !== this.gen) return;
      if (res.type !== 'audio') continue;
      this.audioSecs += res.samples.length / res.sampleRate;
      this.computeSecs += res.ms / 1000;
      if (this.info) {
        this.info = { ...this.info, speedFactor: this.computeSecs > 0 ? this.audioSecs / this.computeSecs : null };
        this.onInfo?.(this.info);
      }
      fade(res.samples, Math.round(FADE * res.sampleRate));
      const buffer = ctx.createBuffer(1, res.samples.length, res.sampleRate);
      buffer.copyToChannel(res.samples as Float32Array<ArrayBuffer>, 0);
      const src = ctx.createBufferSource();
      src.buffer = buffer;
      src.connect(ctx.destination);
      at = Math.max(at, ctx.currentTime + 0.02);
      src.start(at);
      at += buffer.duration + GAP;
      this.playing.push(src);
      last = new Promise<void>((resolve) => {
        src.onended = () => {
          this.playing = this.playing.filter((s) => s !== src);
          resolve();
        };
      });
    }
    await last;
  }

  private stopPlayback(): void {
    for (const s of this.playing) {
      s.onended = null;
      try {
        s.stop();
      } catch {
        /* not started yet */
      }
    }
    this.playing = [];
  }

  cancel(): void {
    this.gen++;
    this.stopPlayback();
  }

  /** Free the model's memory (switching to the system voice, or deleting the model). */
  async unload(): Promise<void> {
    this.cancel();
    if (this.worker) await this.request({ type: 'unload' }).catch(() => undefined);
    this.info = null;
  }
}

function fade(samples: Float32Array, n: number): void {
  const len = Math.min(n, Math.floor(samples.length / 2));
  for (let i = 0; i < len; i++) {
    const g = i / len;
    samples[i]! *= g;
    samples[samples.length - 1 - i]! *= g;
  }
}
