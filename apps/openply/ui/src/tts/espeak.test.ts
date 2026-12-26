import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { speechSample } from '../logic/speechLanguage';
import { DICTIONARIES, ESPEAK_DATA_DIR } from '../../tools/espeak-data.mjs';
import { CATALOG } from './catalog';
import { piperPhonemes } from './engines';
import { assembleData, cleanIpa, createPhonemizer } from './espeak';

const read = async (name: string) => new Uint8Array(readFileSync(`${ESPEAK_DATA_DIR}/${name === 'index' ? 'index.json' : `${name}.bin`}`)).buffer as ArrayBuffer;

describe('eSpeak data', () => {
  it('goes back where eSpeak looks for it', () => {
    const data = assembleData({ size: 6, ranges: { base: [[0, 1], [4, 6]], de: [[2, 3]] } }, { base: Uint8Array.of(1, 5, 6), de: Uint8Array.of(3) });
    expect([...new Uint8Array(data)]).toEqual([1, 0, 3, 0, 5, 6]);
    expect(() => assembleData({ size: 6, ranges: { base: [[0, 1]] } }, { base: Uint8Array.of(1, 2) })).toThrow('damaged');
  });

  it('is there for every voice that is not English', () => {
    const needed = new Set(CATALOG.models.map((m) => m.language).filter((l) => l !== 'en'));
    expect([...needed].sort()).toEqual([...DICTIONARIES].sort());
  });
});

describe('pronunciation', () => {
  it('drops the marks between phonemes and around foreign words', () => {
    expect(cleanIpa('s_ˈɛ̃_k (en)_w_ˈiː_k_(fr)\n')).toBe('sˈɛ̃k wˈiːk');
  });

  it('reads every language of the downloadable voices', async () => {
    const phonemize = createPhonemizer(read);
    for (const voice of ['es', 'es-419', 'de', 'fr', 'it', 'pt-br', 'nl', 'pl', 'ru', 'uk']) {
      const ipa = (await phonemize(speechSample(voice.split('-')[0] as 'de'), voice)).join(' ');
      expect(ipa, voice).toMatch(/ˈ/);
      expect(ipa, voice).not.toMatch(/[_()\d]/);
    }
    expect((await phonemize('le cavalier prend', 'fr')).join(' ')).toBe('lə- kavaljˈe pʁˈɑ̃');
    await expect(phonemize('at alır', 'tr')).rejects.toThrow('no pronunciation data');
    // Starts eSpeak ten times.
  }, 30_000);

  it('spells German, Italian and Portuguese the way their voices learned it', () => {
    expect(piperPhonemes('ʃpɾˈɪŋɜ fɛɾlˈiːɾt', 'de')).toBe('ʃprˈɪŋɜ fɛɾlˈiːɾt');
    expect(piperPhonemes('problˈɛmɪ lalfiˈɛre nˈero', 'it')).toBe('pɾoblˈɛmɪ lalfiʲˈɛre nˈero');
    expect(piperPhonemes('pˌaɾətʃˈidæ sˈeɪŋtrʊ', 'pt')).toBe('pˌaɾtʃˈidɐ sˈe\u0303ntɾʊ');
    expect(piperPhonemes('ç', 'fr')).toBe('c\u0327');
  });
});
