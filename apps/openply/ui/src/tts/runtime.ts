/**
 * Load a catalogue model and turn text into audio samples. Independent of where the bytes come from
 * (`read`) and of which onnxruntime build runs them (`ort`), so the same code runs in the app's
 * worker and in the Node test harness.
 */
import type * as OrtNamespace from 'onnxruntime-web';
import type { VoiceModel } from './catalog';
import {
  KITTEN_TRIM,
  kittenIds,
  kittenStyle,
  kittenText,
  kokoroIds,
  kokoroPhonemes,
  kokoroStyle,
  normalizeText,
  phonemizeKeepingPunctuation,
  piperIds,
  piperPhonemes,
  piperScales,
  type Phonemize,
  type PiperConfig,
} from './engines';
import { parseNpz, type NpyArray } from './npz';

export type Ort = Pick<typeof OrtNamespace, 'InferenceSession' | 'Tensor'>;
export type ReadFile = (path: string) => Promise<ArrayBuffer>;

export interface LoadOptions {
  executionProviders?: string[];
}

export interface LoadedVoiceModel {
  model: VoiceModel;
  sampleRate: number;
  /** Which execution provider the session ended up on. */
  backend: string;
  synthesize(text: string, voice: string, speed: number): Promise<Float32Array>;
  release(): Promise<void>;
}

/**
 * Refuse output that is not speech: NaN or infinite samples (a reduced-precision model overflowing
 * on this backend) or near silence. Failing loudly lets the caller fall back to the system voice
 * instead of playing nothing.
 */
export function checkAudio(samples: Float32Array): Float32Array {
  let peak = 0;
  for (let i = 0; i < samples.length; i++) {
    const x = samples[i] as number;
    if (!Number.isFinite(x)) throw new Error('the voice model produced invalid audio on this computer');
    const a = x < 0 ? -x : x;
    if (a > peak) peak = a;
  }
  if (samples.length > 0 && peak < 1e-3) throw new Error('the voice model produced silence');
  return samples;
}

const file = (model: VoiceModel, suffix: string): string => {
  const f = model.files.find((x) => x.path.endsWith(suffix));
  if (!f) throw new Error(`${model.id}: no file ending in ${suffix}`);
  return f.path;
};

async function createSession(ort: Ort, bytes: ArrayBuffer, opts: LoadOptions): Promise<{ session: OrtNamespace.InferenceSession; backend: string }> {
  const providers = opts.executionProviders?.length ? opts.executionProviders : ['wasm'];
  let lastError: unknown = null;
  // Try each provider on its own so a GPU failure falls back to the CPU instead of failing.
  for (const ep of providers) {
    try {
      const session = await ort.InferenceSession.create(new Uint8Array(bytes), { executionProviders: [ep], graphOptimizationLevel: 'all' });
      return { session, backend: ep };
    } catch (e) {
      lastError = e;
    }
  }
  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}

export async function loadVoiceModel(model: VoiceModel, read: ReadFile, ort: Ort, phonemize: Phonemize, opts: LoadOptions = {}): Promise<LoadedVoiceModel> {
  const weights = await read(file(model, '.onnx'));
  const { session, backend } = await createSession(ort, weights, opts);
  const release = async () => {
    await session.release?.();
  };
  const run = async (feeds: Record<string, OrtNamespace.Tensor>): Promise<Float32Array> => {
    const out = await session.run(feeds);
    const first = out[session.outputNames[0] as string] as OrtNamespace.Tensor;
    return checkAudio(first.data as Float32Array);
  };
  const int64 = (ids: number[]) => new ort.Tensor('int64', BigInt64Array.from(ids.map((n) => BigInt(n))), [1, ids.length]);

  switch (model.engine) {
    case 'kokoro': {
      const tok = JSON.parse(new TextDecoder().decode(await read(file(model, 'tokenizer.json')))) as { model: { vocab: Record<string, number> } };
      const vocab = tok.model.vocab;
      const styles = new Map<string, Float32Array>();
      const style = async (voice: string) => {
        let s = styles.get(voice);
        if (!s) {
          s = new Float32Array(await read(file(model, `voices/${voice}.bin`)));
          styles.set(voice, s);
        }
        return s;
      };
      return {
        model,
        sampleRate: model.sampleRate,
        backend,
        release,
        async synthesize(text, voice, speed) {
          const british = voice.startsWith('b');
          const ipa = await phonemizeKeepingPunctuation(normalizeText(text), british ? 'en' : 'en-us', phonemize);
          const ids = kokoroIds(kokoroPhonemes(ipa, british), vocab);
          const s = kokoroStyle(await style(voice), ids.length);
          return run({
            input_ids: int64(ids),
            style: new ort.Tensor('float32', s, [1, 256]),
            speed: new ort.Tensor('float32', new Float32Array([speed]), [1]),
          });
        },
      };
    }
    case 'kitten': {
      const config = JSON.parse(new TextDecoder().decode(await read(file(model, 'config.json')))) as {
        voice_aliases?: Record<string, string>;
        speed_priors?: Record<string, number>;
      };
      const voices: Record<string, NpyArray> = await parseNpz(await read(file(model, 'voices.npz')));
      return {
        model,
        sampleRate: model.sampleRate,
        backend,
        release,
        async synthesize(text, voice, speed) {
          const key = config.voice_aliases?.[voice] ?? voice;
          const v = voices[key];
          if (!v) throw new Error(`unknown Kitten voice ${voice}`);
          const ipa = await phonemizeKeepingPunctuation(kittenText(normalizeText(text)), 'en-us', phonemize);
          const ids = kittenIds(ipa);
          const audio = await run({
            input_ids: int64(ids),
            style: new ort.Tensor('float32', kittenStyle(v, ids.length), [1, v.shape[1] as number]),
            speed: new ort.Tensor('float32', new Float32Array([speed * (config.speed_priors?.[key] ?? 1)]), [1]),
          });
          return audio.slice(0, Math.max(0, audio.length - KITTEN_TRIM));
        },
      };
    }
    case 'piper': {
      const config = JSON.parse(new TextDecoder().decode(await read(file(model, '.onnx.json')))) as PiperConfig;
      const lang = config.espeak?.voice ?? 'en-us';
      return {
        model,
        sampleRate: config.audio.sample_rate,
        backend,
        release,
        async synthesize(text, _voice, speed) {
          const ipa = await phonemizeKeepingPunctuation(normalizeText(text, model.language), lang, phonemize);
          const ids = piperIds(piperPhonemes(ipa, model.language), config);
          const feeds: Record<string, OrtNamespace.Tensor> = {
            input: int64(ids),
            input_lengths: new ort.Tensor('int64', BigInt64Array.from([BigInt(ids.length)]), [1]),
            scales: new ort.Tensor('float32', Float32Array.from(piperScales(config, speed)), [3]),
          };
          if ((config.num_speakers ?? 1) > 1) feeds['sid'] = new ort.Tensor('int64', BigInt64Array.from([0n]), [1]);
          return run(feeds);
        },
      };
    }
  }
}
