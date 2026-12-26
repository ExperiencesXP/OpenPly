/**
 * Text to model inputs for the three neural engines. Pure functions: phonemes come from an injected
 * espeak-ng (the `phonemizer` package in the app), model weights are run elsewhere (runtime.ts).
 *
 * All three engines were trained on espeak-ng IPA, so they share one front end: split the text at
 * punctuation, phonemize the words between, and put the punctuation back so the models still hear
 * pauses and sentence ends. They differ only in how phonemes become token ids and in the extra
 * inputs (a style vector for Kokoro and Kitten, noise and length scales for Piper).
 *
 * The Kokoro post-processing follows kokoro-js (Apache-2.0); the Kitten symbol table and padding
 * follow KittenTTS's onnx_model.py (Apache-2.0); Piper follows piper-phonemize (MIT).
 */

import type { SpeechLanguage } from '../logic/speechLanguage';

export type Phonemize = (text: string, lang: string) => Promise<string[]>;

const PUNCT = ';:,.!?¡¿—…"«»“”(){}[]';
const PUNCT_RUN = new RegExp(`(\\s*[${PUNCT.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}]+\\s*)+`, 'g');

/** espeak IPA with the original punctuation kept in place. */
export async function phonemizeKeepingPunctuation(text: string, lang: string, phonemize: Phonemize): Promise<string> {
  const parts: { punct: boolean; text: string }[] = [];
  let last = 0;
  for (const m of text.matchAll(PUNCT_RUN)) {
    if ((m.index ?? 0) > last) parts.push({ punct: false, text: text.slice(last, m.index) });
    parts.push({ punct: true, text: m[0] });
    last = (m.index ?? 0) + m[0].length;
  }
  if (last < text.length) parts.push({ punct: false, text: text.slice(last) });
  const out = await Promise.all(parts.map(async (p) => (p.punct ? p.text : (await phonemize(p.text, lang)).join(' '))));
  return out.join('').replace(/\s+/g, ' ').trim();
}

/** Light normalisation before phonemizing: quotes, dashes and a few abbreviations espeak misreads. */
export function normalizeText(text: string, language: SpeechLanguage = 'en'): string {
  const plain = text
    .replace(/[‘’]/g, "'")
    .replace(/[“”„]/g, '"')
    .replace(/\s+–\s+/g, ', ');
  if (language !== 'en') return plain.replace(/−/g, '-').replace(/\s*—\s*/g, '; ').replace(/\s+/g, ' ').trim();
  return plain
    .replace(/−/g, 'minus ')
    .replace(/\bvs\.?(?=\s)/gi, 'versus')
    .replace(/\be\.g\./gi, 'for example')
    .replace(/\bi\.e\./gi, 'that is')
    .replace(/\s+/g, ' ')
    .trim();
}

/* ------------------------------------------------------------------ Kokoro */

/** kokoro-js's fix-ups of espeak output toward the phoneme set Kokoro was trained on. */
export function kokoroPhonemes(ipa: string, british: boolean): string {
  let s = ipa
    .replace(/ʲ/g, 'j')
    .replace(/r/g, 'ɹ')
    .replace(/x/g, 'k')
    .replace(/ɬ/g, 'l')
    .replace(/(?<=[a-zɹː])(?=hˈʌndɹɪd)/g, ' ')
    .replace(/ z(?=[;:,.!?¡¿—…"«»“” ]|$)/g, 'z');
  if (!british) s = s.replace(/(?<=nˈaɪn)ti(?!ː)/g, 'di');
  return s.trim();
}

/** Token ids for Kokoro: one per known phoneme character, `$` (id 0) at both ends, at most 510 inside. */
export function kokoroIds(phonemes: string, vocab: Record<string, number>): number[] {
  const ids: number[] = [];
  for (const ch of phonemes) {
    const id = vocab[ch];
    if (id !== undefined) ids.push(id);
  }
  return [0, ...ids.slice(0, 510), 0];
}

/** Kokoro voice files hold 510 style vectors of 256 floats; the one used depends on the length. */
export function kokoroStyle(voice: Float32Array, idsWithPads: number): Float32Array {
  const row = Math.min(Math.max(idsWithPads - 2, 0), 509);
  return voice.slice(row * 256, row * 256 + 256);
}

/* ------------------------------------------------------------------ Kitten */

const KITTEN_SYMBOLS = [
  '$',
  ...';:,.!?¡¿—…"«»"" ',
  ...'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz',
  ..."ɑɐɒæɓʙβɔɕçɗɖðʤəɘɚɛɜɝɞɟʄɡɠɢʛɦɧħɥʜɨɪʝɭɬɫɮʟɱɯɰŋɳɲɴøɵɸθœɶʘɹɺɾɻʀʁɽʂʃʈʧʉʊʋⱱʌɣɤʍχʎʏʑʐʒʔʡʕʢǀǁǂǃˈˌːˑʼʴʰʱʲʷˠˤ˞↓↑→↗↘'̩'ᵻ",
];
const KITTEN_ID = new Map<string, number>();
KITTEN_SYMBOLS.forEach((s, i) => KITTEN_ID.set(s, i));

/** Kitten tokenises the IPA into words and punctuation, rejoined with single spaces. */
export function kittenIds(ipa: string): number[] {
  const words = ipa.match(/[\p{L}\p{M}\p{N}_]+|[^\p{L}\p{M}\p{N}_\s]/gu) ?? [];
  const ids: number[] = [];
  for (const ch of words.join(' ')) {
    const id = KITTEN_ID.get(ch);
    if (id !== undefined) ids.push(id);
  }
  return [0, ...ids, 10, 0];
}

/** Kitten wants each chunk to end in punctuation, or it trails off. */
export function kittenText(text: string): string {
  const t = text.trim();
  return t && !/[.!?,;:]$/.test(t) ? `${t},` : t;
}

export function kittenStyle(voice: { data: Float32Array; shape: number[] }, ids: number): Float32Array {
  const [rows, dim] = voice.shape as [number, number];
  const row = Math.min(ids, rows - 1);
  return voice.data.slice(row * dim, row * dim + dim);
}

/** Samples Kitten models emit as a tail of noise; KittenTTS trims the same amount. */
export const KITTEN_TRIM = 5000;

/* ------------------------------------------------------------------- Piper */

export interface PiperConfig {
  audio: { sample_rate: number };
  espeak?: { voice?: string };
  inference?: { noise_scale?: number; length_scale?: number; noise_w?: number };
  num_speakers?: number;
  phoneme_id_map: Record<string, number[]>;
}

/**
 * The Piper voices learned from another eSpeak release than the one the app ships, which writes a few
 * sounds of these languages differently. Compared word by word with Piper's own output.
 */
const PIPER_FIXES: Record<string, readonly (readonly [RegExp, string])[]> = {
  de: [[/(?<=[ptkbdɡ])ɾ/g, 'r']],
  it: [[/(?<![aeiouɛɔɪʊ])r(?![rɾ])|r(?![rɾˈˌaeiouɛɔɪʊ])/g, 'ɾ'], [/i(?=[ˈˌ]?[aeoɛɔ])/g, 'iʲ']],
  pt: [
    [/æ/g, 'ɐ'], [/y/g, 'ɪ'], [/r/g, 'ɾ'], [/ɾə(?=[^aeiouɐɛɔʊɪˈˌ\s])/g, 'ɾ'],
    [/ŋ(?=[tdszfvʃʒ])/g, 'n'], [/ŋ(?=[pb])/g, 'm'],
    [/eɪ(?=[nm][tdszfvʃʒpb])/g, 'e\u0303'], [/([oi])(?=[nm][tdszfvʃʒpb])/g, '$1\u0303'],
  ],
};

/** eSpeak's IPA in the spelling Piper's voices know, accents taken apart. */
export function piperPhonemes(ipa: string, language: SpeechLanguage): string {
  return (PIPER_FIXES[language] ?? []).reduce((s, [from, to]) => s.replace(from, to), ipa.normalize('NFD'));
}

/** piper-phonemize's layout: BOS, then each phoneme followed by the pad, then EOS. */
export function piperIds(ipa: string, config: PiperConfig): number[] {
  const map = config.phoneme_id_map;
  const pad = map['_'] ?? [0];
  const ids: number[] = [...(map['^'] ?? [1]), ...pad];
  for (const ch of ipa) {
    const id = map[ch];
    if (!id) continue;
    ids.push(...id, ...pad);
  }
  ids.push(...(map['$'] ?? [2]));
  return ids;
}

/** Noise, length and noise-width scales; a faster speed is a shorter length scale. */
export function piperScales(config: PiperConfig, speed: number): [number, number, number] {
  const inf = config.inference ?? {};
  return [inf.noise_scale ?? 0.667, (inf.length_scale ?? 1) / Math.max(0.25, speed), inf.noise_w ?? 0.8];
}

/* --------------------------------------------------------------- chunking */

/**
 * Split text into pieces each engine can say in one pass: sentences, merged while short (fewer
 * gaps), with long ones broken at commas. The first piece is kept short so playback starts quickly.
 */
export function splitForSynthesis(text: string, max = 260, firstMax = 120): string[] {
  const sentences = text.match(/[^.!?]+(?:[.!?]+["')\]]*|$)/g)?.map((s) => s.trim()).filter(Boolean) ?? [];
  const out: string[] = [];
  let cur = '';
  const limit = () => (out.length === 0 ? firstMax : max);
  const flush = () => {
    if (cur) out.push(cur);
    cur = '';
  };
  for (const s of sentences) {
    if (s.length > limit()) {
      flush();
      let rest = s;
      while (rest.length > limit()) {
        const lim = limit();
        const cut = Math.max(rest.lastIndexOf(', ', lim), rest.lastIndexOf('; ', lim));
        const at = cut > lim / 3 ? cut + 1 : Math.max(rest.lastIndexOf(' ', lim), Math.floor(lim / 2));
        out.push(rest.slice(0, at).trim());
        rest = rest.slice(at).trim();
      }
      cur = rest;
      continue;
    }
    if (cur && cur.length + 1 + s.length > limit()) flush();
    cur = cur ? `${cur} ${s}` : s;
  }
  flush();
  return out;
}
