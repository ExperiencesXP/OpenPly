import modelUrl from '../assets/board.onnx?url';
import wasmUrl from 'onnxruntime-web/ort-wasm-simd-threaded.wasm?url';
import { decodeScores, type Guess } from './boardRecognition';

// tools/train-board.py builds this asset. The desktop package serves the same
// immutable file offline that the browser downloads from its own origin.
const SHA256 = '86ce7a83c6cd103c358ce45a3777c9b8d59896501836800bcb2159647c80bbe0';

export async function verifyModel(bytes: ArrayBuffer): Promise<void> {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  if (Array.from(digest, n => n.toString(16).padStart(2, '0')).join('') !== SHA256) {
    throw new Error('Board model checksum mismatch');
  }
}

async function loadModel() {
  const response = await fetch(modelUrl, { credentials: 'omit', redirect: 'error' });
  if (!response.ok) throw new Error('Board model unavailable');
  const bytes = await response.arrayBuffer();
  await verifyModel(bytes);
  const ort = await import('onnxruntime-web/wasm');
  ort.env.wasm.numThreads = 1;
  ort.env.wasm.wasmPaths = { wasm: new URL(wasmUrl, location.href).href };
  const session = await ort.InferenceSession.create(bytes, { executionProviders: ['wasm'] });
  return async (features: Float32Array) => {
    const result = await session.run({ tiles: new ort.Tensor('float32', features, [64, 256]) });
    return decodeScores(result.scores.data as Float32Array);
  };
}

let model: ReturnType<typeof loadModel> | undefined;
export async function classify(features: Float32Array): Promise<Guess[]> {
  model ??= loadModel();
  try {
    return await (await model)(features);
  } catch (error) {
    model = undefined;
    throw error;
  }
}
