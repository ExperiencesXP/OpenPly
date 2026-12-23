import type { CoachNote, ReviewSettings, VoiceOptions } from '../data/types';
import {
  chunkForSpeech,
  clampPitch,
  clampRate,
  joinSentences,
  pickVoice,
  rankVoices,
  spansToSpeech,
  type VoiceMenu,
} from '../logic/speech';
import { findModel } from '../tts/catalog';
import { NeuralSpeaker, type RuntimeInfo } from '../tts/speaker';
import { IDLE_DOWNLOAD, createVoiceStore, type VoiceModelStore, type VoiceModelsStatus } from '../tts/store';

const SAMPLE = 'Knight takes e5 is a blunder. It leaves the queen on d8 undefended, and after bishop takes f7, check, Black loses the queen.';

/** Everything the voice settings show about neural voices. */
export interface NeuralMenu {
  /** Null until the store has answered once. */
  status: VoiceModelsStatus | null;
  runtime: RuntimeInfo | null;
  /** The last thing that went wrong with a neural voice, in words. */
  error: string | null;
  /** `browser` in the preview build, where files live in the browser's storage. */
  storeKind: 'tauri' | 'browser' | null;
  gpuAvailable: boolean;
  /** A model is being loaded into memory (first use or after switching). */
  warming: boolean;
}

/**
 * Read-aloud. Two kinds of voice:
 *
 * - **Neural** (Kokoro, Kitten, Piper): downloaded once, run on this computer in a worker. Used
 *   when the settings name a model and it is on disk; if it fails, the system voice takes over so
 *   the coach is never silent.
 * - **System**: the platform's speech synthesis, best English voice first.
 *
 * Moves and scores are spelled out for both ("knight takes e5, check").
 */
export class Voice {
  private idleCallbacks: (() => void)[] = [];
  private listeners: (() => void)[] = [];
  private speaking = false;
  /** Bumped on every new speech or cancel, so callbacks of an older utterance do nothing. */
  private generation = 0;
  private cache: SpeechSynthesisVoice[] = [];
  private readonly neural: NeuralSpeaker;
  private store: VoiceModelStore | null = null;
  private storeReady: Promise<VoiceModelStore | null>;
  private modelStatus: VoiceModelsStatus | null = null;
  private neuralError: string | null = null;
  private warming = false;
  private poll: number | null = null;

  constructor(opts: { neural?: NeuralSpeaker; store?: Promise<VoiceModelStore | null> } = {}) {
    this.neural = opts.neural ?? new NeuralSpeaker();
    this.neural.onInfo = () => this.emit();
    this.storeReady = (opts.store ?? (typeof window !== 'undefined' && typeof Worker !== 'undefined' ? createVoiceStore() : Promise.resolve(null)))
      .then((s) => {
        this.store = s;
        void this.refreshModels();
        return s;
      })
      .catch(() => null);
    if (!this.supported) return;
    this.cache = window.speechSynthesis.getVoices();
    // Most engines load their voice list asynchronously and announce it with this event.
    window.speechSynthesis.addEventListener?.('voiceschanged', () => {
      this.cache = window.speechSynthesis.getVoices();
      this.emit();
    });
  }

  get supported(): boolean {
    return typeof window !== 'undefined' && 'speechSynthesis' in window && 'SpeechSynthesisUtterance' in window;
  }

  /** Anything voices can play: a system voice, or a neural one once downloaded. */
  get available(): boolean {
    return this.supported || !!this.modelStatus?.installed.length;
  }

  /** English system voices, best first. Empty until the platform has loaded its list. */
  voices(): SpeechSynthesisVoice[] {
    if (!this.supported) return [];
    if (!this.cache.length) this.cache = window.speechSynthesis.getVoices();
    return rankVoices(this.cache, preferredLang());
  }

  /** Everything the settings' voice section shows. */
  menu(): VoiceMenu & { neural: NeuralMenu } {
    const voices = this.voices();
    return {
      supported: this.supported,
      voices,
      auto: voices[0] ?? null,
      neural: {
        status: this.modelStatus,
        runtime: this.neural.info,
        error: this.neuralError,
        storeKind: this.store?.kind ?? null,
        gpuAvailable: typeof navigator !== 'undefined' && 'gpu' in navigator,
        warming: this.warming,
      },
    };
  }

  /** Called when voices, downloads or the neural runtime change. */
  onVoicesChanged(fn: () => void): () => void {
    this.listeners.push(fn);
    return () => {
      this.listeners = this.listeners.filter((f) => f !== fn);
    };
  }

  private emit(): void {
    for (const fn of this.listeners) fn();
  }

  /* ---------------------------------------------------------------- models */

  async refreshModels(): Promise<VoiceModelsStatus | null> {
    const store = this.store ?? (await this.storeReady);
    if (!store) return null;
    try {
      this.modelStatus = await store.status();
    } catch (e) {
      this.neuralError = errorText(e);
    }
    this.emit();
    return this.modelStatus;
  }

  /** Download a model's missing files, reporting progress through `menu()` while it runs. */
  async downloadModel(id: string): Promise<boolean> {
    const store = this.store ?? (await this.storeReady);
    if (!store) return false;
    this.neuralError = null;
    // Show the download at once rather than after the first poll.
    const model = findModel(id);
    this.modelStatus = {
      ...(this.modelStatus ?? { installed: [], present_files: [], disk_bytes: 0, folder: '' }),
      download: { ...IDLE_DOWNLOAD, model_id: id, phase: 'downloading', total_bytes: model?.files.reduce((n, f) => n + f.size, 0) ?? 0 },
    };
    this.emit();
    this.startPolling();
    try {
      this.modelStatus = await store.download(id);
      return true;
    } catch {
      // The download row shows why (status.download.error); this is not a speech failure.
      return false;
    } finally {
      this.stopPolling();
      await this.refreshModels();
    }
  }

  async cancelDownload(): Promise<void> {
    await this.store?.cancel();
    await this.refreshModels();
  }

  async deleteModel(id: string): Promise<void> {
    if (this.neural.info?.model === id) await this.neural.unload();
    await this.store?.delete(id);
    await this.refreshModels();
  }

  private startPolling(): void {
    this.stopPolling();
    this.poll = window.setInterval(() => void this.refreshModels(), 400);
  }

  private stopPolling(): void {
    if (this.poll != null) window.clearInterval(this.poll);
    this.poll = null;
  }

  /** The neural model these options would speak with now: chosen, known and on disk. */
  activeModel(options: VoiceOptions | null | undefined): string | null {
    const id = options?.model;
    if (!id || !findModel(id)) return null;
    return this.modelStatus?.installed.includes(id) ? id : null;
  }

  /** Load the chosen model into memory now, so the first card does not wait for it. */
  async warm(options: VoiceOptions | null | undefined): Promise<void> {
    const model = this.activeModel(options);
    const store = this.store;
    if (!model || !store) return;
    this.warming = true;
    this.emit();
    try {
      await this.neural.preload({ model, gpu: options?.gpu !== false, source: store.source() });
      this.neuralError = null;
    } catch (e) {
      this.neuralError = errorText(e);
    } finally {
      this.warming = false;
      this.emit();
    }
  }

  /* ---------------------------------------------------------------- speech */

  /** The system voice that will speak with these options. */
  resolvedVoice(options: VoiceOptions | null | undefined): SpeechSynthesisVoice | null {
    if (!this.supported) return null;
    return pickVoice(this.cache.length ? this.cache : window.speechSynthesis.getVoices(), options?.name ?? null, preferredLang());
  }

  speakNote(note: CoachNote, settings: ReviewSettings): void {
    const better = settings.voice_skip_better ? [] : note.better;
    const parts = [note.headline, note.why, better, note.aside ?? [], note.time].map((s) => spansToSpeech(s, note.class, settings));
    this.speak(joinSentences(parts), settings.voice_options);
  }

  /** Read a short sample with these options, for the settings' Test button. */
  preview(options: VoiceOptions | null | undefined): void {
    this.speak(SAMPLE, options);
  }

  speak(text: string, options?: VoiceOptions | null): void {
    this.stopAll();
    const gen = ++this.generation;
    if (!text) return this.flushIdle();
    const model = this.activeModel(options);
    if (model && this.store) {
      this.speaking = true;
      const m = findModel(model)!;
      const voice = options?.neural_voice && m.voices.some((v) => v.id === options.neural_voice) ? options.neural_voice : m.defaultVoice;
      this.neural
        .speak(text, { model, voice, speed: clampRate(options?.rate ?? 1), gpu: options?.gpu !== false, source: this.store.source() })
        .then(() => {
          if (gen !== this.generation) return;
          this.neuralError = null;
          this.speaking = false;
          this.flushIdle();
        })
        .catch((e) => {
          if (gen !== this.generation) return;
          // Never leave the coach silent: say it with the system voice and report why.
          this.neuralError = errorText(e);
          this.emit();
          this.speakSystem(text, options, gen);
        });
      return;
    }
    this.speakSystem(text, options, gen);
  }

  private speakSystem(text: string, options: VoiceOptions | null | undefined, gen: number): void {
    if (!this.supported) {
      this.speaking = false;
      return this.flushIdle();
    }
    const synth = window.speechSynthesis;
    synth.cancel();
    const chunks = chunkForSpeech(text);
    if (!chunks.length) return this.flushIdle();
    const voice = this.resolvedVoice(options);
    const rate = clampRate(options?.rate ?? 1);
    const pitch = clampPitch(options?.pitch ?? 1);
    this.speaking = true;
    const done = () => {
      if (gen !== this.generation) return;
      this.speaking = false;
      this.flushIdle();
    };
    chunks.forEach((chunk, i) => {
      const u = new SpeechSynthesisUtterance(chunk);
      if (voice) {
        u.voice = voice;
        u.lang = voice.lang;
      }
      u.rate = rate;
      u.pitch = pitch;
      if (i === chunks.length - 1) u.onend = done;
      u.onerror = (e) => {
        // A cancel() from a newer speech reports "interrupted"/"canceled"; that one owns idle.
        if (e.error === 'interrupted' || e.error === 'canceled') return done();
        synth.cancel();
        done();
      };
      synth.speak(u);
    });
  }

  /** Run `fn` when nothing is being spoken (immediately when idle). */
  onIdle(fn: () => void): void {
    if (!this.speaking) fn();
    else this.idleCallbacks.push(fn);
  }

  private stopAll(): void {
    this.neural.cancel();
    if (this.supported) window.speechSynthesis.cancel();
  }

  cancel(): void {
    this.generation++;
    this.stopAll();
    this.speaking = false;
    this.idleCallbacks = [];
  }

  private flushIdle(): void {
    const cbs = this.idleCallbacks;
    this.idleCallbacks = [];
    for (const cb of cbs) cb();
  }
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function preferredLang(): string {
  return typeof navigator !== 'undefined' && navigator.language ? navigator.language : 'en-US';
}
