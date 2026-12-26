/**
 * Pronunciation for the voices that are not English, from eSpeak NG.
 *
 * The `phonemizer` package the English voices use only holds English. This is a complete eSpeak NG,
 * shipped with the data of the languages in `tools/espeak-data.mjs` and loaded only once a voice
 * needs it. eSpeak reads its data at start, so each language gets its own instance.
 */
import createEspeak from '@echogarden/espeak-ng-emscripten';
import type { Phonemize } from './engines';

export interface EspeakIndex {
  size: number;
  ranges: Record<string, number[][]>;
}

/** `name` is `index`, `base` or a dictionary (`de`). */
export type ReadEspeak = (name: string) => Promise<ArrayBuffer>;

/** The data file eSpeak expects, with only the given pieces filled in. */
export function assembleData(index: EspeakIndex, pieces: Record<string, Uint8Array>): ArrayBuffer {
  const out = new Uint8Array(index.size);
  for (const [name, bytes] of Object.entries(pieces)) {
    let at = 0;
    for (const [start, end] of index.ranges[name] ?? []) {
      out.set(bytes.subarray(at, at + (end! - start!)), start!);
      at += end! - start!;
    }
    if (at !== bytes.length) throw new Error(`eSpeak data for ${name} is damaged`);
  }
  return out.buffer;
}

/**
 * eSpeak's IPA as the voices were trained on it: without the marks between phonemes, or the
 * `(en)` ... `(de)` around words it takes for another language.
 */
export function cleanIpa(ipa: string): string {
  return ipa.replace(/\([a-z]{2,3}(?:-[a-z0-9-]+)?\)/g, '').replace(/_/g, '').replace(/\s+/g, ' ').trim();
}

export function createPhonemizer(read: ReadEspeak): Phonemize {
  const load = async (voice: string) => {
    const dict = voice.split('-')[0]!;
    const index = JSON.parse(new TextDecoder().decode(await read('index'))) as EspeakIndex;
    if (!index.ranges[dict]) throw new Error(`no pronunciation data for ${voice}`);
    const [base, words] = await Promise.all([read('base'), read(dict)]);
    const data = assembleData(index, { base: new Uint8Array(base), [dict]: new Uint8Array(words) });
    const espeak = await createEspeak({ getPreloadedPackage: () => data });
    const worker = new espeak.eSpeakNGWorker();
    if (worker.set_voice(voice) !== 0) throw new Error(`eSpeak does not know the voice ${voice}`);
    return worker;
  };
  const loaded = new Map<string, ReturnType<typeof load>>();
  return async (text, voice) => {
    let worker = loaded.get(voice);
    if (!worker) {
      worker = load(voice);
      loaded.set(voice, worker);
      // A failed load may be tried again.
      worker.catch(() => loaded.delete(voice));
    }
    const { code, ipa } = (await worker).synthesize_ipa(text);
    if (code !== 0) throw new Error(`eSpeak could not read the text (${code})`);
    return ipa.split('\n').map(cleanIpa).filter(Boolean);
  };
}
