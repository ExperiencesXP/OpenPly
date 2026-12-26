import { createHash } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { phonemize } from 'phonemizer';
import { CATALOG, filesOnlyIn, findModel, formatMB, missingBytes, modelBytes } from './catalog';
import {
  kittenIds,
  kittenText,
  kokoroIds,
  kokoroPhonemes,
  kokoroStyle,
  normalizeText,
  phonemizeKeepingPunctuation,
  piperIds,
  piperScales,
  splitForSynthesis,
  type PiperConfig,
} from './engines';
import { parseNpy, parseNpz } from './npz';
import { checkAudio } from './runtime';
import { BrowserVoiceStore } from './store';

describe('catalogue', () => {
  it('pins every file and names a default voice it has', () => {
    expect(CATALOG.models.length).toBeGreaterThanOrEqual(10);
    for (const m of CATALOG.models) {
      expect(m.files.length).toBeGreaterThan(0);
      expect(m.voices.some((v) => v.id === m.defaultVoice)).toBe(true);
      expect(m.files.filter((f) => f.path.endsWith('.onnx'))).toHaveLength(1);
      for (const f of m.files) {
        expect(f.sha256).toMatch(/^[0-9a-f]{64}$/);
        expect(f.url.startsWith('https://huggingface.co/')).toBe(true);
        expect(f.path).not.toMatch(/\.\.|^\//);
      }
    }
  });

  it('downloads from fixed commits, so a voice replaced upstream still matches its checksum', () => {
    for (const f of CATALOG.models.flatMap((m) => m.files)) {
      expect(f.url).toMatch(/^https:\/\/huggingface\.co\/[\w.-]+\/[\w.-]+\/resolve\/[0-9a-f]{40}\//);
    }
  });

  it('describes a shared path identically wherever it appears', () => {
    const seen = new Map<string, string>();
    for (const m of CATALOG.models)
      for (const f of m.files) {
        const sig = `${f.url}|${f.size}|${f.sha256}`;
        expect(seen.get(f.path) ?? sig).toBe(sig);
        seen.set(f.path, sig);
      }
  });

  it('offers all three engines, with Kokoro sharing voices between precisions', () => {
    const engines = new Set(CATALOG.models.map((m) => m.engine));
    expect([...engines].sort()).toEqual(['kitten', 'kokoro', 'piper']);
    const fp32 = findModel('kokoro-fp32')!;
    const q8 = findModel('kokoro-q8')!;
    expect(fp32.voices.length).toBeGreaterThanOrEqual(28);
    // With q8 on disk, fp32 only needs its own weights.
    const present = new Set(q8.files.map((f) => f.path));
    expect(missingBytes(fp32, present)).toBe(fp32.files.find((f) => f.path.endsWith('model.onnx'))!.size);
    expect(missingBytes(fp32, present)).toBeLessThan(modelBytes(fp32));
    // Deleting q8 while fp32 is installed keeps the shared voices.
    const only = filesOnlyIn(q8, ['kokoro-q8', 'kokoro-fp32']);
    expect(only.map((f) => f.path)).toEqual(['kokoro-82m-v1.0/model_quantized.onnx']);
  });

  it('formats sizes for people', () => {
    expect(formatMB(340_200_000)).toBe('340 MB');
    expect(formatMB(27_600_000)).toBe('28 MB');
    expect(formatMB(3_278_902)).toBe('3.3 MB');
  });
});

describe('text front end', () => {
  const fake = async (t: string) => [t.toUpperCase()];

  it('keeps punctuation where it was and phonemizes the words between', async () => {
    expect(await phonemizeKeepingPunctuation('takes f7, check. Black', 'en-us', fake)).toBe('TAKES F7, CHECK. BLACK');
  });

  it('normalises typography espeak would misread', () => {
    expect(normalizeText('“quoted” it’s −1.2 vs. Black')).toBe('"quoted" it\'s minus 1.2 versus Black');
  });

  it('splits for synthesis with a short first piece so playback starts early', () => {
    const text = 'Knight takes e5 is a blunder. It leaves the queen on d8 undefended, and after bishop takes f7, check, Black loses the queen. Next time look first.';
    const pieces = splitForSynthesis(text);
    expect(pieces[0]).toBe('Knight takes e5 is a blunder.');
    expect(pieces.join(' ')).toBe(text);
    const long = Array.from({ length: 40 }, (_, i) => `word${i}`).join(', ');
    expect(splitForSynthesis(long).every((p) => p.length <= 260)).toBe(true);
  });

  it('produces espeak IPA for coach text with the real phonemizer', async () => {
    const ipa = await phonemizeKeepingPunctuation('Knight takes e5, check.', 'en-us', phonemize);
    expect(ipa).toMatch(/^nˈaɪt tˈeɪks/);
    expect(ipa).toContain(', ');
    expect(ipa.endsWith('.')).toBe(true);
  });
});

describe('Kokoro inputs', () => {
  const vocab: Record<string, number> = { a: 1, b: 2, ɹ: 3, ' ': 4, '.': 5 };

  it('pads with id 0, drops unknown characters and caps at 510 tokens', () => {
    expect(kokoroIds('ab?a.', vocab)).toEqual([0, 1, 2, 1, 5, 0]);
    const ids = kokoroIds('a'.repeat(700), vocab);
    expect(ids).toHaveLength(512);
    expect(ids[0]).toBe(0);
    expect(ids[511]).toBe(0);
  });

  it('applies kokoro-js phoneme fix-ups', () => {
    expect(kokoroPhonemes('r x ɬ', false)).toBe('ɹ k l');
  });

  it('picks the style row by token count', () => {
    const voice = new Float32Array(510 * 256).map((_, i) => Math.floor(i / 256));
    expect(kokoroStyle(voice, 12)[0]).toBe(10);
    expect(kokoroStyle(voice, 2)[0]).toBe(0);
    expect(kokoroStyle(voice, 9999)[0]).toBe(509);
    expect(kokoroStyle(voice, 12)).toHaveLength(256);
  });
});

describe('Kitten inputs', () => {
  it('pads as KittenTTS does and maps IPA to its symbol table', () => {
    const ids = kittenIds('nˈaɪt.');
    expect(ids[0]).toBe(0);
    expect(ids.slice(-2)).toEqual([10, 0]);
    expect(ids.length).toBeGreaterThan(5);
  });

  it('makes sure a chunk ends in punctuation', () => {
    expect(kittenText('check')).toBe('check,');
    expect(kittenText('check.')).toBe('check.');
  });
});

describe('Piper inputs', () => {
  const config: PiperConfig = {
    audio: { sample_rate: 22050 },
    inference: { noise_scale: 0.667, length_scale: 1, noise_w: 0.8 },
    phoneme_id_map: { _: [0], '^': [1], $: [2], a: [10], b: [11] },
  };

  it('interleaves the pad between phonemes between BOS and EOS', () => {
    expect(piperIds('ab?', config)).toEqual([1, 0, 10, 0, 11, 0, 2]);
  });

  it('turns speed into a shorter length scale', () => {
    expect(piperScales(config, 1)).toEqual([0.667, 1, 0.8]);
    expect(piperScales(config, 2)[1]).toBeCloseTo(0.5);
  });
});

describe('npz voices', () => {
  function npy(shape: number[], values: number[]): Uint8Array {
    let header = `{'descr': '<f4', 'fortran_order': False, 'shape': (${shape.join(', ')}${shape.length === 1 ? ',' : ''}), }`;
    while ((10 + header.length + 1) % 64) header += ' ';
    header += '\n';
    const out = new Uint8Array(10 + header.length + values.length * 4);
    out.set([0x93, ...'NUMPY'.split('').map((c) => c.charCodeAt(0)), 1, 0, header.length & 0xff, header.length >> 8]);
    out.set(new TextEncoder().encode(header), 10);
    new Float32Array(out.buffer, 10 + header.length).set(values);
    return out;
  }

  function zipStored(files: Record<string, Uint8Array>): ArrayBuffer {
    const parts: Uint8Array[] = [];
    const central: Uint8Array[] = [];
    let offset = 0;
    for (const [name, data] of Object.entries(files)) {
      const n = new TextEncoder().encode(name);
      const local = new Uint8Array(30 + n.length);
      const lv = new DataView(local.buffer);
      lv.setUint32(0, 0x04034b50, true);
      lv.setUint32(18, data.length, true);
      lv.setUint32(22, data.length, true);
      lv.setUint16(26, n.length, true);
      local.set(n, 30);
      const c = new Uint8Array(46 + n.length);
      const cv = new DataView(c.buffer);
      cv.setUint32(0, 0x02014b50, true);
      cv.setUint32(20, data.length, true);
      cv.setUint32(24, data.length, true);
      cv.setUint16(28, n.length, true);
      cv.setUint32(42, offset, true);
      c.set(n, 46);
      parts.push(local, data);
      central.push(c);
      offset += local.length + data.length;
    }
    const cdSize = central.reduce((a, c) => a + c.length, 0);
    const end = new Uint8Array(22);
    const ev = new DataView(end.buffer);
    ev.setUint32(0, 0x06054b50, true);
    ev.setUint16(10, central.length, true);
    ev.setUint32(12, cdSize, true);
    ev.setUint32(16, offset, true);
    const all = new Uint8Array(offset + cdSize + 22);
    let p = 0;
    for (const x of [...parts, ...central, end]) {
      all.set(x, p);
      p += x.length;
    }
    return all.buffer;
  }

  it('reads float32 arrays and their shapes', () => {
    const a = parseNpy(npy([2, 3], [1, 2, 3, 4, 5, 6]));
    expect(a.shape).toEqual([2, 3]);
    expect([...a.data]).toEqual([1, 2, 3, 4, 5, 6]);
  });

  it('reads every member of a stored zip', async () => {
    const voices = await parseNpz(zipStored({ 'expr-voice-2-f.npy': npy([1, 2], [0.5, -0.5]), 'expr-voice-2-m.npy': npy([1, 2], [1, 2]) }));
    expect(Object.keys(voices).sort()).toEqual(['expr-voice-2-f', 'expr-voice-2-m']);
    expect([...voices['expr-voice-2-f']!.data]).toEqual([0.5, -0.5]);
  });
});

describe('audio check', () => {
  it('passes speech and refuses NaN or silence', () => {
    expect(checkAudio(Float32Array.from([0, 0.2, -0.3]))).toHaveLength(3);
    expect(() => checkAudio(Float32Array.from([0.1, Number.NaN]))).toThrow(/invalid audio/);
    expect(() => checkAudio(new Float32Array(100))).toThrow(/silence/);
  });
});

describe('browser store', () => {
  /** A Cache Storage stand-in keyed by URL. */
  function fakeCaches() {
    const store = new Map<string, Map<string, ArrayBuffer>>();
    const open = async (name: string) => {
      const m = store.get(name) ?? new Map<string, ArrayBuffer>();
      store.set(name, m);
      return {
        keys: async () => [...m.keys()].map((url) => ({ url })),
        match: async (url: string) => (m.has(url) ? new Response(m.get(url)!) : undefined),
        put: async (url: string, res: Response) => void m.set(url, await res.arrayBuffer()),
        delete: async (url: string) => m.delete(url),
      };
    };
    (globalThis as unknown as { caches: unknown }).caches = { open };
    return store;
  }

  it('downloads a model, verifies each file and reports it installed', async () => {
    const model = findModel('kitten-nano-int8')!;
    const body = new Uint8Array([1, 2, 3, 4]);
    const sha = createHash('sha256').update(body).digest('hex');
    // Pretend the catalogue pinned these bytes for every file of the model.
    const files = model.files.map((f) => ({ ...f }));
    for (const f of model.files) Object.assign(f, { size: body.length, sha256: sha });
    try {
      fakeCaches();
      const store = new BrowserVoiceStore(async () => new Response(body.slice()));
      const st = await store.download(model.id);
      expect(st.installed).toContain(model.id);
      expect(st.download.phase).toBe('complete');
      expect(await store.delete(model.id)).toBe(body.length * model.files.length);
      expect((await store.status()).installed).not.toContain(model.id);
    } finally {
      model.files.forEach((f, i) => Object.assign(f, files[i]));
    }
  });

  it('discards a file whose checksum does not match', async () => {
    fakeCaches();
    const model = findModel('kitten-nano-int8')!;
    const store = new BrowserVoiceStore(async (input) => {
      const f = model.files.find((x) => x.url === String(input))!;
      return new Response(new Uint8Array(f.size));
    });
    await expect(store.download(model.id)).rejects.toThrow(/checksum/);
    const st = await store.status();
    expect(st.installed).not.toContain(model.id);
    expect(st.download.phase).toBe('failed');
  });
});
