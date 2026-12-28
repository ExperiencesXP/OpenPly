/**
 * Shared helpers for the onnxruntime-web workers (`maia/worker.ts` and `tts/worker.ts`).
 */
import type * as OrtNamespace from 'onnxruntime-web';
import plainWasm from 'onnxruntime-web/ort-wasm-simd-threaded.wasm?url';
import gpuWasm from 'onnxruntime-web/ort-wasm-simd-threaded.jsep.wasm?url';

export type Ort = Pick<typeof OrtNamespace, 'InferenceSession' | 'Tensor'>;
export type ModelFileSource =
  | { kind: 'url'; base: string }
  | { kind: 'cache'; cacheName: string };

declare const self: DedicatedWorkerGlobalScope;

// WebView2 hangs while initialising multi-threaded WebAssembly (onnxruntime-web 1.31.1): with
// numThreads > 1 the init promise never settles. Keep one thread; these models are fast enough
// without a pthread pool, and correctness beats a marginal speed-up.
export const threads = 1;

/**
 * Two builds of onnxruntime-web ship with the app: the plain CPU one (15 MB of WebAssembly) and the
 * one that can also drive WebGPU (30 MB). The CPU build is the default; the GPU build is loaded only
 * when a GPU adapter is actually there. JavaScriptCore (macOS and Linux webviews) takes minutes and
 * gigabytes to compile the larger module, so it must never be loaded where it would not be used.
 */
let cpuOrt: Promise<Ort> | null = null;
let gpuOrt: Promise<Ort> | null = null;

export function cpuRuntime(): Promise<Ort> {
  cpuOrt ??= import('onnxruntime-web/wasm').then((ort) => {
    ort.env.wasm.wasmPaths = { wasm: new URL(plainWasm, self.location.href).href };
    ort.env.wasm.numThreads = threads;
    ort.env.logLevel = 'error';
    return ort;
  });
  return cpuOrt;
}

export function gpuRuntime(): Promise<Ort> {
  gpuOrt ??= import('onnxruntime-web').then((ort) => {
    ort.env.wasm.wasmPaths = { wasm: new URL(gpuWasm, self.location.href).href };
    ort.env.wasm.numThreads = threads;
    ort.env.logLevel = 'error';
    return ort;
  });
  return gpuOrt;
}

export async function hasGpuAdapter(): Promise<boolean> {
  const gpu = (navigator as unknown as { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  if (!gpu) return false;
  try {
    return !!(await gpu.requestAdapter());
  } catch {
    return false;
  }
}

export async function readModelFile(source: ModelFileSource, path: string, url: string): Promise<ArrayBuffer> {
  if (source.kind === 'cache') {
    const cache = await caches.open(source.cacheName);
    const hit = await cache.match(url);
    if (!hit) throw new Error(`${path} is not downloaded`);
    return hit.arrayBuffer();
  }
  const res = await fetch(`${source.base}${path.split('/').map(encodeURIComponent).join('/')}`);
  if (!res.ok) throw new Error(`${path}: ${res.status}`);
  return res.arrayBuffer();
}
