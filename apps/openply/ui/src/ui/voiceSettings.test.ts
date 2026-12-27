import { afterEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
import { DEFAULT_SETTINGS, type CoachNote, type ReviewSettings } from '../data/types';
import type { Controller } from '../state/actions';
import type { NeuralSpeaker } from '../tts/speaker';
import type { VoiceModelStore, VoiceModelsStatus } from '../tts/store';
import { modelsFor } from '../tts/catalog';
import { IDLE_DOWNLOAD } from '../tts/store';
import { handleSettingsAction } from './settings';
import { Voice, withVoice, type NeuralMenu } from './voice';
import { voiceSection, type FullVoiceMenu } from './voiceSettings';

const status = (over: Partial<VoiceModelsStatus> = {}): VoiceModelsStatus => ({
  installed: [],
  present_files: [],
  download: { ...IDLE_DOWNLOAD },
  disk_bytes: 0,
  folder: '/data/voices',
  ...over,
});

const neural = (over: Partial<NeuralMenu> = {}): NeuralMenu => ({
  status: status(),
  runtime: null,
  error: null,
  storeKind: 'tauri',
  gpuAvailable: false,
  warming: false,
  ...over,
});

const menu = (n: Partial<NeuralMenu> = {}): FullVoiceMenu => ({ supported: true, voices: [], auto: null, neural: neural(n) });
const settings = (voice_options: ReviewSettings['voice_options']): ReviewSettings => ({ ...DEFAULT_SETTINGS, voice: true, voice_options });

describe('voice settings', () => {
  it.each(['de', 'es'] as const)('translates engine and voice descriptions in %s', language => {
    setLanguage(language);
    try {
      const html = voiceSection(settings({ name: null, rate: 1, pitch: 1, model: 'kokoro-q8' }),
        menu({ status: status({ installed: ['kokoro-q8'] }) }));
      expect(html).toContain('vm-blurb');
      expect(html).not.toMatch(/most natural open voice|reference weights|Smallest Kokoro|\b(women|men|female|male)\b/);
      expect(html).toContain(language === 'de' ? 'Frauenstimmen' : 'voces femeninas');
      const model = modelsFor('en').find(m => m.engine === 'piper')!.id;
      const piper = voiceSection(settings({ name: null, rate: 1, pitch: 1, model }),
        menu({ status: status({ installed: [model] }) }));
      expect(piper).toContain('CC BY-NC-SA 4.0');
      expect(piper).toContain(language === 'de' ? 'gemeinfrei' : 'dominio público');
      expect(piper).not.toMatch(/Voice data|high quality|medium quality/);
    } finally {
      setLanguage('en');
    }
  });

  it('shows the four engines with the system voice in use by default', () => {
    const html = voiceSection(settings(null), menu());
    for (const p of ['system', 'kokoro', 'kitten', 'piper']) expect(html).toContain(`data-panel="${p}"`);
    expect(html).toMatch(/vm-tab is-active" data-action="voicePanel" data-panel="system"/);
    expect(html).toContain('id="voiceName"');
  });

  it('lists downloads with sizes, and what is in use, once a model is chosen', () => {
    const html = voiceSection(
      settings({ name: null, rate: 1, pitch: 1, model: 'kokoro-q8', neural_voice: 'bf_emma' }),
      menu({ status: status({ installed: ['kokoro-q8'], present_files: [] }) }),
    );
    // The panel follows the engine in use.
    expect(html).toMatch(/data-panel="kokoro" aria-selected="true"/);
    expect(html).toContain('data-model-row="kokoro-q8"');
    expect(html).toMatch(/data-model-row="kokoro-q8"[\s\S]*In use/);
    expect(html).toMatch(/data-action="voiceDownload" data-model="kokoro-fp32"[^>]*>[\s\S]*?Download 3\d\d MB/);
    // The voice list is Kokoro's, grouped, with the saved voice selected.
    expect(html).toContain('<optgroup label="British women">');
    expect(html).toMatch(/<option value="bf_emma" selected>/);
    expect(html).toContain('Apache-2.0');
  });

  it('shows a running download with progress and a cancel button', () => {
    const html = voiceSection(
      settings({ name: null, rate: 1, pitch: 1, model: 'kitten-mini' }),
      menu({ status: status({ download: { model_id: 'kitten-mini', phase: 'downloading', downloaded_bytes: 40_000_000, total_bytes: 81_500_000, file: null, error: null } }) }),
    );
    // Not installed yet, so the system voice is still the one in use.
    expect(html).toMatch(/vm-tab is-active" data-action="voicePanel" data-panel="system"/);
  });

  it('shows how the model runs and any error', () => {
    const opts = { name: null, rate: 1, pitch: 1, model: 'kitten-nano-int8' };
    const html = voiceSection(
      settings(opts),
      menu({ status: status({ installed: ['kitten-nano-int8'] }), runtime: { model: 'kitten-nano-int8', backend: 'wasm', threads: 3, loadMs: 900, speedFactor: 2.7 }, error: 'the voice model produced silence' }),
    );
    expect(html).toContain('Running on the processor, 3 threads');
    expect(html).toContain('2.7× faster than real time');
    expect(html).toContain('the voice model produced silence. The system voice read the card instead.');
  });

  it('keeps the drawer compact: voice, speed, Test and a link to the rest', () => {
    const html = voiceSection(settings({ name: null, rate: 1.2, pitch: 1, model: 'kokoro-q8' }), menu({ status: status({ installed: ['kokoro-q8'] }) }), true);
    expect(html).not.toContain('vm-tabs');
    expect(html).toContain('data-voice="neural"');
    expect(html).toContain('data-action="goSettings" data-section="voice"');
    expect(html).toContain('1.2×');
  });

  it('toggles better-move narration from the review drawer', () => {
    const st = settings(null);
    const selector = /aria-checked="(true|false)" aria-label="Skip “was better”" data-action="toggleSetting" data-key="voice_skip_better"/;
    const updateSettings = vi.fn();
    const ctl = { store: { state: { settings: st } }, updateSettings } as unknown as Controller;
    const button = { dataset: { action: 'toggleSetting', key: 'voice_skip_better' } } as unknown as HTMLElement;
    expect(voiceSection(st, menu(), true).match(selector)?.[1]).toBe('false');
    expect(handleSettingsAction(ctl, button, {} as ParentNode)).toBe(true);
    expect(updateSettings).toHaveBeenLastCalledWith({ voice_skip_better: true });

    st.voice_skip_better = true;
    expect(voiceSection(st, menu(), true).match(selector)?.[1]).toBe('true');
    expect(voiceSection(st, menu()).match(selector)?.[1]).toBe('true');
    expect(handleSettingsAction(ctl, button, {} as ParentNode)).toBe(true);
    expect(updateSettings).toHaveBeenLastCalledWith({ voice_skip_better: false });
  });

  it('says when the system has no voice of its own', () => {
    const html = voiceSection(settings(null), { supported: false, voices: [], auto: null, neural: neural() });
    expect(html).toMatch(/data-panel="system"[^>]*><b>System<\/b><small>Unavailable/);
    expect(html).toContain('Download a voice above to read aloud');
  });

  it('escapes system voice names', () => {
    const html = voiceSection(settings(null), { supported: true, voices: [{ name: '<img src=x>', lang: 'en-US', localService: true, default: false }], auto: null });
    expect(html).not.toContain('<img src=x>');
  });
});

describe('Voice routing', () => {
  function fakeStore(installed: string[]): VoiceModelStore {
    return {
      kind: 'browser',
      status: async () => status({ installed }),
      download: async () => status({ installed }),
      cancel: async () => false,
      delete: async () => 0,
      source: () => ({ kind: 'cache', cacheName: 'test' }),
    };
  }

  function fakeSpeaker(impl: () => Promise<void>) {
    return { speak: vi.fn(impl), cancel: vi.fn(), preload: vi.fn(), unload: vi.fn(), info: null, onInfo: null } as unknown as NeuralSpeaker & { speak: ReturnType<typeof vi.fn> };
  }

  it('speaks with the chosen neural model once it is installed, and goes idle after', async () => {
    const speaker = fakeSpeaker(async () => undefined);
    const voice = new Voice({ neural: speaker, store: Promise.resolve(fakeStore(['kitten-mini'])) });
    await voice.refreshModels();
    const idle = vi.fn();
    voice.speak('Hello.', { name: null, rate: 1.1, pitch: 1, model: 'kitten-mini', neural_voice: 'Leo' });
    voice.onIdle(idle);
    await vi.waitFor(() => expect(idle).toHaveBeenCalled());
    expect(speaker.speak).toHaveBeenCalledWith('Hello.', expect.objectContaining({ model: 'kitten-mini', voice: 'Leo', speed: 1.1 }));
  });

  it.each([
    [undefined, 'That was a mistake. You left the queen hanging. Knight h6 was better. You had plenty of time.'],
    [true, 'That was a mistake. You left the queen hanging. You had plenty of time.'],
  ])('reads the coach card with voice_skip_better=%s', async (skipBetter, expected) => {
    const speaker = fakeSpeaker(async () => undefined);
    const voice = new Voice({ neural: speaker, store: Promise.resolve(fakeStore(['kokoro-q8'])) });
    await voice.refreshModels();
    const note: CoachNote = {
      ply: 1,
      class: 'mistake',
      headline: [{ kind: 'text', text: 'That was a mistake.' }],
      why: [{ kind: 'text', text: 'You left the queen hanging.' }],
      better: [{ kind: 'move', san: 'Nh6', uci: 'g8h6' }, { kind: 'text', text: ' was better.' }],
      time: [{ kind: 'text', text: 'You had plenty of time.' }],
      deeper: [],
      arrows: [],
      buttons: [],
      retry_available: false,
    };
    const st = settings({ name: null, rate: 1, pitch: 1, model: 'kokoro-q8' });
    if (skipBetter !== undefined) st.voice_skip_better = skipBetter;
    else delete st.voice_skip_better;
    voice.speakNote(note, st);
    expect(speaker.speak).toHaveBeenCalledWith(expected, expect.objectContaining({ model: 'kokoro-q8' }));
  });

  it('falls back to the default voice of the model for an unknown voice id', async () => {
    const speaker = fakeSpeaker(async () => undefined);
    const voice = new Voice({ neural: speaker, store: Promise.resolve(fakeStore(['kokoro-q8'])) });
    await voice.refreshModels();
    voice.speak('Hi.', { name: null, rate: 1, pitch: 1, model: 'kokoro-q8', neural_voice: 'Leo' });
    expect(speaker.speak).toHaveBeenCalledWith('Hi.', expect.objectContaining({ voice: 'af_heart' }));
  });

  it('does not use a model that is not downloaded', async () => {
    const speaker = fakeSpeaker(async () => undefined);
    const voice = new Voice({ neural: speaker, store: Promise.resolve(fakeStore([])) });
    await voice.refreshModels();
    voice.speak('Hi.', { name: null, rate: 1, pitch: 1, model: 'kokoro-q8' });
    expect(speaker.speak).not.toHaveBeenCalled();
  });

  it('reports a neural failure and still finishes (system voice takes over)', async () => {
    const speaker = fakeSpeaker(async () => {
      throw new Error('the voice model produced silence');
    });
    const voice = new Voice({ neural: speaker, store: Promise.resolve(fakeStore(['kitten-mini'])) });
    await voice.refreshModels();
    const idle = vi.fn();
    voice.speak('Hello.', { name: null, rate: 1, pitch: 1, model: 'kitten-mini' });
    voice.onIdle(idle);
    await vi.waitFor(() => expect(idle).toHaveBeenCalled());
    expect(voice.menu().neural.error).toBe('the voice model produced silence');
  });
});

describe('reading Spanish and German aloud', () => {
  afterEach(() => {
    setLanguage('en');
    vi.unstubAllGlobals();
  });

  /** The system's speech with these voices, and what it was asked to say. */
  function system(...voices: { name: string; lang: string }[]) {
    const said: { text: string; voice: string | undefined }[] = [];
    class Utterance {
      voice?: { name: string };
      onend?: () => void;
      constructor(readonly text: string) {}
    }
    vi.stubGlobal('SpeechSynthesisUtterance', Utterance);
    vi.stubGlobal('window', {
      SpeechSynthesisUtterance: Utterance,
      speechSynthesis: {
        getVoices: () => voices.map((x) => ({ localService: true, default: false, ...x })),
        cancel: () => undefined,
        speak: (u: Utterance) => { said.push({ text: u.text, voice: u.voice?.name }); u.onend?.(); },
      },
    });
    return said;
  }

  async function voiceWithKokoro(installed = ['kokoro-q8']) {
    const neuralSpeaker = { speak: vi.fn(async () => undefined), cancel: vi.fn(), preload: vi.fn(), unload: vi.fn(), info: null, onInfo: null };
    const store = { kind: 'browser', status: async () => status({ installed }), source: () => ({ kind: 'cache', cacheName: 'test' }) } as unknown as VoiceModelStore;
    const voice = new Voice({ neural: neuralSpeaker as unknown as NeuralSpeaker, store: Promise.resolve(store) });
    await voice.refreshModels();
    return { voice, neuralSpeaker };
  }
  const options = { name: 'Aria', rate: 1, pitch: 1, model: 'kokoro-q8' };

  it('uses the system voice of the language, not the downloaded English one', async () => {
    const said = system({ name: 'Aria', lang: 'en-US' }, { name: 'Katja', lang: 'de-DE' });
    const { voice, neuralSpeaker } = await voiceWithKokoro();
    setLanguage('de');
    expect(voice.canSpeak(options)).toBe(true);
    voice.speak('Der Springer steht gut.', options);
    voice.preview(options);
    expect(said.every((x) => x.voice === 'Katja')).toBe(true);
    expect(said[0]!.text).toBe('Der Springer steht gut.');
    expect(said[1]!.text).toContain('Springer schlägt e5');
    expect(neuralSpeaker.speak).not.toHaveBeenCalled();
    const html = voiceSection(settings(options), voice.menu());
    expect(html).toContain('Katja');
    // The English choice is not offered here, and stays.
    expect(html).not.toContain('Aria');
    expect(withVoice(options, 'de', { name: 'Katja' })).toMatchObject({ name: 'Aria', model: 'kokoro-q8', by_language: { de: { name: 'Katja', model: null } } });
  });

  it('reads each language with the voice downloaded for it', async () => {
    system({ name: 'Aria', lang: 'en-US' });
    const { voice, neuralSpeaker } = await voiceWithKokoro(['kokoro-q8', 'piper-de_DE-thorsten-medium']);
    const both = withVoice(options, 'de', { model: 'piper-de_DE-thorsten-medium' });
    // The page stays English.
    voice.speak('Der Springer steht gut.', both, 'de');
    expect(neuralSpeaker.speak).toHaveBeenLastCalledWith('Der Springer steht gut.', expect.objectContaining({ model: 'piper-de_DE-thorsten-medium', voice: 'de_DE-thorsten-medium' }));
    voice.speak('The knight stands well.', both);
    expect(neuralSpeaker.speak).toHaveBeenLastCalledWith('The knight stands well.', expect.objectContaining({ model: 'kokoro-q8' }));
    expect([voice.canSpeak(both, 'de'), voice.canSpeak(both, 'fr')]).toEqual([true, false]);

    const html = voiceSection(settings(both), voice.menu('de'));
    expect(html).toContain('<option value="de" selected>Deutsch</option>');
    expect(html).toMatch(/data-model-row="piper-de_DE-thorsten-medium"[\s\S]*In use/);
    for (const english of ['data-panel="kokoro"', 'piper-en_', 'no voice for this language']) expect(html).not.toContain(english);
    expect(voiceSection(settings(both), voice.menu('fr'))).toContain('Download one below');
  });

  it('reads English text on a German page with the downloaded voice', async () => {
    const said = system({ name: 'Katja', lang: 'de-DE' });
    const { voice, neuralSpeaker } = await voiceWithKokoro();
    setLanguage('de');
    expect(voice.canSpeak(options, 'en')).toBe(true);
    voice.speak('The knight stands well.', options, 'en');
    expect(neuralSpeaker.speak).toHaveBeenCalledWith('The knight stands well.', expect.objectContaining({ model: 'kokoro-q8' }));
    // Without that voice only a German one is left, which must not read English.
    expect(voice.canSpeak({ ...options, model: null }, 'en')).toBe(false);
    expect(said).toEqual([]);
  });

  it('says once when a speech ended, was replaced or stopped', async () => {
    system();
    const { voice, neuralSpeaker } = await voiceWithKokoro();
    const ends = [vi.fn(), vi.fn(), vi.fn()] as const;
    neuralSpeaker.speak.mockImplementation(() => new Promise<undefined>(() => undefined));
    voice.speak('One.', options, 'en', ends[0]);
    expect([voice.busy, voice.loading]).toEqual([true, true]);
    voice.speak('Two.', options, 'en', ends[1]);
    expect(ends.map((f) => f.mock.calls.length)).toEqual([1, 0, 0]);
    voice.cancel();
    expect([voice.busy, voice.loading]).toEqual([false, false]);
    neuralSpeaker.speak.mockImplementation(async () => undefined);
    voice.speak('Three.', options, 'en', ends[2]);
    await vi.waitFor(() => expect(ends[2]).toHaveBeenCalled());
    voice.cancel();
    expect(ends.map((f) => f.mock.calls.length)).toEqual([1, 1, 1]);
  });

  it('stays silent without one, says so once and does not block autoplay', async () => {
    const said = system({ name: 'Aria', lang: 'en-US' });
    const { voice, neuralSpeaker } = await voiceWithKokoro();
    const told = vi.fn();
    voice.onSilent = told;
    setLanguage('es');
    expect(voice.canSpeak(options)).toBe(false);
    const idle = vi.fn();
    voice.speak('El caballo está bien.', options);
    voice.onIdle(idle);
    voice.speak('Otra vez.', options);
    expect(said).toEqual([]);
    expect(neuralSpeaker.speak).not.toHaveBeenCalled();
    expect(told.mock.calls).toEqual([['es']]);
    expect(idle).toHaveBeenCalled();
    const html = voiceSection(settings(options), voice.menu());
    expect(html).toContain('Este sistema no tiene ninguna voz para este idioma');
    expect(html).toContain('data-panel="piper"');
    expect(html).not.toContain('id="voiceName"');
    setLanguage('en');
    expect(voiceSection(settings(options), voice.menu())).not.toContain('no voice for this language');
  });
});
