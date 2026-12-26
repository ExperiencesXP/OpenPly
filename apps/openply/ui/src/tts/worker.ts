/// <reference lib="webworker" />
/**
 * Speech worker: holds one loaded voice model and turns text into samples off the main thread.
 *
 * onnxruntime-web and its WebAssembly ship with the app (no CDN); model files are read from
 * wherever the store says (the desktop shell's `openply-voice` scheme, or the browser cache in the
 * preview build). WebGPU is used when the page has it and the model suits it, else multi-threaded
 * WebAssembly when the page is cross-origin isolated, else one thread.
 */
import plainWasm from 'onnxruntime-web/ort-wasm-simd-threaded.wasm?url';
import gpuWasm from 'onnxruntime-web/ort-wasm-simd-threaded.jsep.wasm?url';
import { phonemize as phonemizeEnglish } from 'phonemizer';
import { findModel } from './catalog';
import type { Phonemize } from './engines';
import { loadVoiceModel, type LoadedVoiceModel, type Ort } from './runtime';
import type { FileSource, WorkerRequest, WorkerResponse } from './protocol';

declare const self: DedicatedWorkerGlobalScope;

// WebView2 hangs while initialising multi-threaded WebAssembly (onnxruntime-web 1.31.1): with
// numThreads > 1 the init promise never settles. Keep one thread; these models are fast enough
// without a pthread pool, and correctness beats a marginal speed-up.
const threads = 1;

/**
 * Two builds of onnxruntime-web ship with the app: the plain CPU one (15 MB of WebAssembly) and the
 * one that can also drive WebGPU (30 MB). The CPU build is the default; the GPU build is loaded only
 * when a GPU adapter is actually there. JavaScriptCore (macOS and Linux webviews) takes minutes and
 * gigabytes to compile the larger module, so it must never be loaded where it would not be used.
 */
let cpuOrt: Promise<Ort> | null = null;
let gpuOrt: Promise<Ort> | null = null;

function cpuRuntime(): Promise<Ort> {
  cpuOrt ??= import('onnxruntime-web/wasm').then((ort) => {
    ort.env.wasm.wasmPaths = { wasm: new URL(plainWasm, self.location.href).href };
    ort.env.wasm.numThreads = threads;
    ort.env.logLevel = 'error';
    return ort;
  });
  return cpuOrt;
}

function gpuRuntime(): Promise<Ort> {
  gpuOrt ??= import('onnxruntime-web').then((ort) => {
    ort.env.wasm.wasmPaths = { wasm: new URL(gpuWasm, self.location.href).href };
    ort.env.wasm.numThreads = threads;
    ort.env.logLevel = 'error';
    return ort;
  });
  return gpuOrt;
}

async function hasGpuAdapter(): Promise<boolean> {
  const gpu = (navigator as unknown as { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  if (!gpu) return false;
  try {
    return !!(await gpu.requestAdapter());
  } catch {
    return false;
  }
}

let phonemizeOther: Promise<Phonemize> | null = null;

/** Other languages than English need a second, larger eSpeak, loaded with the first such voice. */
const phonemize: Phonemize = async (text, voice) => {
  if (/^en\b/.test(voice)) return phonemizeEnglish(text, voice);
  phonemizeOther ??= Promise.all([import('./espeak'), import('./espeakFiles')])
    .then(([{ createPhonemizer }, { readEspeakFile }]) => createPhonemizer(readEspeakFile));
  return (await phonemizeOther)(text, voice);
};

let loaded: LoadedVoiceModel | null = null;
let loadedKey = '';

async function readFrom(source: FileSource, path: string, url: string): Promise<ArrayBuffer> {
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

function post(msg: WorkerResponse, transfer: Transferable[] = []): void {
  self.postMessage(msg, transfer);
}

async function load(modelId: string, source: FileSource, gpu: boolean): Promise<LoadedVoiceModel> {
  const key = `${modelId}|${gpu}`;
  if (loaded && loadedKey === key) return loaded;
  const model = findModel(modelId);
  if (!model) throw new Error(`unknown voice model ${modelId}`);
  await loaded?.release();
  loaded = null;
  loadedKey = key;
  const urls = new Map(model.files.map((f) => [f.path, f.url]));
  // The GPU pays off for full-precision Kokoro; quantised and small models run as fast or faster on
  // the CPU, and some quantised operators are not implemented for WebGPU.
  const wantsGpu = gpu && model.engine === 'kokoro' && !model.id.endsWith('q8') && (await hasGpuAdapter());
  const ort = wantsGpu ? await gpuRuntime() : await cpuRuntime();
  loaded = await loadVoiceModel(model, (p) => readFrom(source, p, urls.get(p) ?? ''), ort, phonemize, {
    executionProviders: wantsGpu ? ['webgpu', 'wasm'] : ['wasm'],
  });
  return loaded;
}

async function handle(msg: WorkerRequest): Promise<void> {
  try {
    switch (msg.type) {
      case 'load': {
        const t0 = performance.now();
        const m = await load(msg.model, msg.source, msg.gpu);
        post({ type: 'loaded', id: msg.id, backend: m.backend, threads, sampleRate: m.sampleRate, ms: performance.now() - t0 });
        break;
      }
      case 'synth': {
        const m = await load(msg.model, msg.source, msg.gpu);
        const t0 = performance.now();
        const samples = await m.synthesize(msg.text, msg.voice, msg.speed);
        post({ type: 'audio', id: msg.id, samples, sampleRate: m.sampleRate, ms: performance.now() - t0 }, [samples.buffer]);
        break;
      }
      case 'unload':
        await loaded?.release();
        loaded = null;
        loadedKey = '';
        post({ type: 'unloaded', id: msg.id });
        break;
    }
  } catch (err) {
    post({ type: 'error', id: msg.id, message: err instanceof Error ? err.message : String(err) });
  }
}

// ONNX Runtime shares inference state across awaits. Loads and releases must also
// wait until the current sentence has finished using the session.
let idle = Promise.resolve();
self.onmessage = ({ data }: MessageEvent<WorkerRequest>) => {
  idle = idle.then(() => handle(data));
};
