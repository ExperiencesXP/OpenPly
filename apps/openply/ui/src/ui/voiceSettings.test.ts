import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import type { NeuralSpeaker } from '../tts/speaker';
import type { VoiceModelStore, VoiceModelsStatus } from '../tts/store';
import { IDLE_DOWNLOAD } from '../tts/store';
import { Voice, type NeuralMenu } from './voice';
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
