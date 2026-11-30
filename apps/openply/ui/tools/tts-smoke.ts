/**
 * Synthesise a coach sentence with every downloaded neural voice model and write WAV files, to hear
 * (or transcribe) what the app's runtime produces without starting the app.
 *
 *   npx tsx tools/tts-smoke.ts <voices dir> <out dir> [model id ...]
 *
 * <voices dir> holds catalogue files at their `path`, as the desktop shell stores them.
 */
import { mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import * as ort from 'onnxruntime-web';
import { phonemize } from 'phonemizer';
import { CATALOG } from '../src/tts/catalog';
import { loadVoiceModel } from '../src/tts/runtime';
import { splitForSynthesis } from '../src/tts/engines';

const TEXT = 'Knight takes e5 is a blunder. It leaves the queen on d8 undefended, and after bishop takes f7, check, Black loses the queen.';

function wav(samples: Float32Array, rate: number): Buffer {
  const b = Buffer.alloc(44 + samples.length * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + samples.length * 2, 4); b.write('WAVE', 8); b.write('fmt ', 12);
  b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate * 2, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((s, i) => b.writeInt16LE(Math.round(Math.max(-1, Math.min(1, s)) * 32767), 44 + i * 2));
  return b;
}

const [dir, out, ...only] = process.argv.slice(2);
if (!dir || !out) throw new Error('usage: tts-smoke.ts <voices dir> <out dir> [model id ...]');
mkdirSync(out, { recursive: true });
ort.env.wasm.numThreads = 1;
for (const model of CATALOG.models) {
  if (only.length && !only.includes(model.id)) continue;
  if (!model.files.every((f) => existsSync(join(dir, f.path)))) continue;
  const read = async (p: string) => {
    const b = readFileSync(join(dir, p));
    return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;
  };
  const t0 = performance.now();
  const loaded = await loadVoiceModel(model, read, ort, phonemize);
  const t1 = performance.now();
  const parts: Float32Array[] = [];
  for (const piece of splitForSynthesis(TEXT)) parts.push(await loaded.synthesize(piece, model.defaultVoice, 1));
  const t2 = performance.now();
  const n = parts.reduce((a, p) => a + p.length, 0);
  const all = new Float32Array(n);
  let o = 0;
  for (const p of parts) { all.set(p, o); o += p.length; }
  writeFileSync(join(out, `${model.id}.wav`), wav(all, loaded.sampleRate));
  const secs = n / loaded.sampleRate;
  console.log(`${model.id}: load ${((t1 - t0) / 1000).toFixed(1)}s, ${secs.toFixed(1)}s of audio in ${((t2 - t1) / 1000).toFixed(1)}s (${(secs / ((t2 - t1) / 1000)).toFixed(2)}x real time, 1 thread)`);
  await loaded.release();
}
