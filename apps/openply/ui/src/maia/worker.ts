/// <reference lib="webworker" />
/**
 * Maia-2 inference worker: loads verified local Maia-2 ONNX weights with `onnxruntime-web`
 * off the main thread and returns human move probability distributions.
 *
 * Mirrors `apps/openply/ui/src/tts/worker.ts` (bundled WASM, single thread for WebView2 safety,
 * optional WebGPU when available).
 */
import type * as OrtNamespace from 'onnxruntime-web';
import plainWasm from 'onnxruntime-web/ort-wasm-simd-threaded.wasm?url';
import gpuWasm from 'onnxruntime-web/ort-wasm-simd-threaded.jsep.wasm?url';
import { findMaiaModel } from './catalog';
import { decodeLegalMoves, eloCategory, encodePosition } from './codec';
import type { MaiaFileSource, MaiaWorkerRequest, MaiaWorkerResponse } from './protocol';

declare const self: DedicatedWorkerGlobalScope;

type Ort = Pick<typeof OrtNamespace, 'InferenceSession' | 'Tensor'>;

const threads = 1;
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

interface LoadedMaia {
  modelId: string;
  backend: string;
  ort: Ort;
  session: OrtNamespace.InferenceSession;
}

let loaded: LoadedMaia | null = null;
let loadedKey = '';

async function readFile(source: MaiaFileSource, path: string, url: string): Promise<ArrayBuffer> {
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

async function createSession(
  ort: Ort,
  bytes: ArrayBuffer,
  providers: string[],
): Promise<{ session: OrtNamespace.InferenceSession; backend: string }> {
  let lastError: unknown = null;
  for (const ep of providers) {
    try {
      const session = await ort.InferenceSession.create(new Uint8Array(bytes), {
        executionProviders: [ep],
        graphOptimizationLevel: 'all',
      });
      return { session, backend: ep };
    } catch (e) {
      lastError = e;
    }
  }
  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}

async function ensureLoaded(modelId: string, source: MaiaFileSource, gpu: boolean): Promise<LoadedMaia> {
  const key = `${modelId}|${gpu}`;
  if (loaded && loadedKey === key) return loaded;
  const model = findMaiaModel(modelId);
  if (!model) throw new Error(`unknown Maia model ${modelId}`);
  const onnxFile = model.files.find((f) => f.path.endsWith('.onnx'));
  if (!onnxFile) throw new Error(`${modelId}: no .onnx file in catalogue`);
  await loaded?.session.release?.();
  loaded = null;
  loadedKey = key;

  const wantsGpu = gpu && (await hasGpuAdapter());
  const ort = wantsGpu ? await gpuRuntime() : await cpuRuntime();
  const bytes = await readFile(source, onnxFile.path, onnxFile.url);
  const { session, backend } = await createSession(ort, bytes, wantsGpu ? ['webgpu', 'wasm'] : ['wasm']);
  loaded = { modelId, backend, ort, session };
  return loaded;
}

function post(msg: MaiaWorkerResponse): void {
  self.postMessage(msg);
}

async function handle(msg: MaiaWorkerRequest): Promise<void> {
  try {
    switch (msg.type) {
      case 'load': {
        const t0 = performance.now();
        const m = await ensureLoaded(msg.model, msg.source, msg.gpu);
        post({ type: 'loaded', id: msg.id, backend: m.backend, ms: performance.now() - t0 });
        break;
      }
      case 'predict': {
        const m = await ensureLoaded(msg.model, msg.source, msg.gpu);
        const t0 = performance.now();
        const encoded = encodePosition(msg.fen);
        const boards = new m.ort.Tensor('float32', encoded.planes, [1, 18, 8, 8]);
        const eloSelf = new m.ort.Tensor('int64', BigInt64Array.from([BigInt(eloCategory(msg.eloSelf))]), [1]);
        const eloOppo = new m.ort.Tensor('int64', BigInt64Array.from([BigInt(eloCategory(msg.eloOppo))]), [1]);
        const outputs = await m.session.run({ boards, elo_self: eloSelf, elo_oppo: eloOppo });
        const moveOut = (outputs['logits_move'] ?? outputs['logits_maia'] ?? outputs[m.session.outputNames[0] as string]) as OrtNamespace.Tensor | undefined;
        if (!moveOut) throw new Error('Maia model returned no move logits');
        const valueOut = (outputs['logits_value'] ?? outputs[m.session.outputNames[1] as string]) as OrtNamespace.Tensor | undefined;
        const valueLogit = valueOut ? Number((valueOut.data as ArrayLike<number>)[0]) : null;
        const prediction = decodeLegalMoves(
          moveOut.data as ArrayLike<number>,
          valueLogit,
          msg.fen,
          msg.eloSelf,
          'maia_onnx',
        );
        post({ type: 'prediction', id: msg.id, prediction, ms: performance.now() - t0 });
        break;
      }
      case 'unload':
        await loaded?.session.release?.();
        loaded = null;
        loadedKey = '';
        post({ type: 'unloaded', id: msg.id });
        break;
    }
  } catch (err) {
    post({ type: 'error', id: msg.id, message: err instanceof Error ? err.message : String(err) });
  }
}

let queue = Promise.resolve();
self.onmessage = ({ data }: MessageEvent<MaiaWorkerRequest>) => {
  queue = queue.then(() => handle(data));
};
