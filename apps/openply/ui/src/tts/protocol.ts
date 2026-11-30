/** Messages between the main thread and the speech worker. */

/** Where the worker reads model files: an HTTP-like base (desktop) or the browser cache (preview). */
export type FileSource = { kind: 'url'; base: string } | { kind: 'cache'; cacheName: string };

export type WorkerRequest =
  | { type: 'load'; id: number; model: string; source: FileSource; gpu: boolean }
  | { type: 'synth'; id: number; model: string; source: FileSource; gpu: boolean; text: string; voice: string; speed: number }
  | { type: 'unload'; id: number };

export type WorkerResponse =
  | { type: 'loaded'; id: number; backend: string; threads: number; sampleRate: number; ms: number }
  | { type: 'audio'; id: number; samples: Float32Array; sampleRate: number; ms: number }
  | { type: 'unloaded'; id: number }
  | { type: 'error'; id: number; message: string };
