import { localizeError } from '../i18n/errors';
import { DEFAULT_VOICE_OPTIONS, type CoachNote, type ReviewSettings, type Span, type VoiceOptions } from '../data/types';
import {
  chunkForSpeech,
  clampPitch,
  clampRate,
  joinSentences,
  pickVoice,
  proseToSpeech,
  rankVoices,
  spansToSpeech,
  type VoiceMenu,
} from '../logic/speech';
import { SPEECH_LANGUAGES, speechLanguage, speechSample, type SpeechLanguage } from '../logic/speechLanguage';
import { documentLanguage } from '../i18n/locale';
import { findModel, modelsFor } from '../tts/catalog';
import { NeuralSpeaker, type RuntimeInfo } from '../tts/speaker';
import { IDLE_DOWNLOAD, createVoiceStore, type VoiceModelStore, type VoiceModelsStatus } from '../tts/store';

/** A note and the model's wording of it, if there is one. */
export interface NoteInFull {
  note: CoachNote;
  rewrite: string | null;
}

/** The voice chosen for `language`, as if it were the only one: settings keep one per language. */
export function optionsFor(options: VoiceOptions | null | undefined, language: SpeechLanguage): VoiceOptions {
  const all = { ...DEFAULT_VOICE_OPTIONS, ...options };
  if (language === 'en') return all;
  const own = all.by_language?.[language];
  // Before voices were kept by language, a German page saved its system voice as `name`.
  return { ...all, name: own?.name === undefined ? all.name : own.name, model: own?.model ?? null, neural_voice: null };
}

/** `options` with another voice for `language`; the other languages keep theirs. */
export function withVoice(options: VoiceOptions | null | undefined, language: SpeechLanguage, voice: { name?: string | null; model?: string | null }): VoiceOptions {
  const all = { ...DEFAULT_VOICE_OPTIONS, ...options };
  if (language === 'en') return { ...all, ...voice };
  const { name, model } = optionsFor(all, language);
  return { ...all, by_language: { ...all.by_language, [language]: { name, model, ...voice } } };
}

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
 * - **System**: the platform's speech synthesis, best voice first.
 *
 * Text is read in the language of the page unless the caller names another, and only by a voice of
 * that language; the settings keep a choice for each. Without a voice for the language nothing is
 * read, and `onSilent` says so.
 *
 * Moves and scores are spelled out for both ("knight takes e5, check").
 */
export class Voice {
  private idleCallbacks: (() => void)[] = [];
  private next: (() => void) | null = null;
  private listeners: (() => void)[] = [];
  private speaking = false;
  /** Told once when the current speech ends, is stopped or is replaced. */
  private ended: (() => void) | null = null;
  /** The neural model the current speech uses. */
  private speakingModel: string | null = null;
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
  /** Told when text could not be read because no voice speaks its language, once per language. */
  onSilent: ((language: SpeechLanguage) => void) | null = null;
  private readonly silentIn = new Set<SpeechLanguage>();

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
      this.silentIn.clear();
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

  /** The system's voices for a language, best first. Empty until the platform has loaded its list. */
  voices(language: SpeechLanguage = documentLanguage()): SpeechSynthesisVoice[] {
    if (!this.supported) return [];
    if (!this.cache.length) this.cache = window.speechSynthesis.getVoices();
    return rankVoices(this.cache, preferredLang(), language);
  }

  /** Languages something can be read in here: by a voice to download or one the system has. */
  private languages(): SpeechLanguage[] {
    const system = new Set(this.supported ? this.cache.map((v) => speechLanguage(v.lang)) : []);
    return SPEECH_LANGUAGES.filter((l) => l === documentLanguage() || system.has(l) || modelsFor(l).length > 0);
  }

  /** Everything the settings' voice section shows about one language. */
  menu(language: SpeechLanguage = documentLanguage()): VoiceMenu & { languages: SpeechLanguage[]; neural: NeuralMenu } {
    const voices = this.voices(language);
    return {
      supported: this.supported,
      language,
      languages: this.languages(),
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

  /** The neural model that would read `language` now: chosen for it, known and on disk. */
  activeModel(options: VoiceOptions | null | undefined, language: SpeechLanguage = documentLanguage()): string | null {
    const id = optionsFor(options, language).model;
    if (!id || findModel(id)?.language !== language) return null;
    return this.modelStatus?.installed.includes(id) ? id : null;
  }

  /** Load the chosen model into memory now, so the first card does not wait for it. */
  async warm(options: VoiceOptions | null | undefined, language: SpeechLanguage = documentLanguage()): Promise<void> {
    const model = this.activeModel(options, language);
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

  /** Something is being read, or about to be. */
  get busy(): boolean {
    return this.speaking;
  }

  /** The current speech still waits for its neural model to load. */
  get loading(): boolean {
    return this.speakingModel !== null && this.neural.info?.model !== this.speakingModel;
  }

  /** The system voice that will speak with these options. */
  resolvedVoice(options: VoiceOptions | null | undefined, language: SpeechLanguage = documentLanguage()): SpeechSynthesisVoice | null {
    if (!this.supported) return null;
    return pickVoice(this.cache.length ? this.cache : window.speechSynthesis.getVoices(), optionsFor(options, language).name, preferredLang(), language);
  }

  /** Whether text in `language` can be read aloud with these options. */
  canSpeak(options: VoiceOptions | null | undefined, language: SpeechLanguage = documentLanguage()): boolean {
    if (this.activeModel(options, language)) return true;
    return defaultVoiceSpeaks(language) ? this.supported : !!this.resolvedVoice(options, language);
  }

  /**
   * Read a note as its card shows it. `rewrite` is the model's wording of it, which stands in for the
   * note's own sentences. While that may still come only the headline is read, and the rest follows
   * from the note the card shows by then, or nothing (undefined) when it has left the screen.
   */
  speakNote(note: CoachNote, settings: ReviewSettings, rewrite: string | null | Promise<NoteInFull | undefined> = null): void {
    const headline = (of: CoachNote) => spansToSpeech(of.headline, of.class, settings);
    const rest = (of: CoachNote, rewritten: string | null) => {
      const say = (spans: Span[]) => spansToSpeech(spans, of.class, settings);
      return [
        ...(rewritten ? [proseToSpeech(rewritten)] : [say(of.why), settings.voice_skip_better ? '' : say(of.better)]),
        say(of.aside ?? []),
        say(of.time),
      ];
    };
    const options = settings.voice_options;
    if (!(rewrite instanceof Promise)) return this.speak(joinSentences([headline(note), ...rest(note, rewrite)]), options);
    this.speak(joinSentences([headline(note)]), options, documentLanguage(), null, () => {
      const gen = this.generation;
      void rewrite.then((full) => {
        if (gen !== this.generation) return;
        // A deeper search may have graded the move anew meanwhile.
        const anew = full && headline(full.note) !== headline(note) ? [headline(full.note)] : [];
        this.speak(full ? joinSentences([...anew, ...rest(full.note, full.rewrite)]) : '', options);
      });
    });
  }

  /** Read a short sample with these options, for the settings' Test button. */
  preview(options: VoiceOptions | null | undefined, language: SpeechLanguage = documentLanguage()): void {
    this.speak(speechSample(language), options, language);
  }

  /** `onEnd` runs once: when the text has been read, was stopped, or gave way to another. */
  speak(
    text: string,
    options?: VoiceOptions | null,
    language: SpeechLanguage = documentLanguage(),
    onEnd: (() => void) | null = null,
    /** More of the same speech follows: run instead of falling idle. */
    next: (() => void) | null = null,
  ): void {
    this.stopAll();
    const gen = ++this.generation;
    this.end();
    this.ended = onEnd;
    this.next = next;
    if (!text) {
      this.speaking = false;
      return this.flushIdle();
    }
    const model = this.activeModel(options, language);
    if (model && this.store) {
      this.speaking = true;
      this.speakingModel = model;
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
          this.speakingModel = null;
          this.emit();
          this.speakSystem(text, options, gen, language);
        });
      return;
    }
    this.speakSystem(text, options, gen, language);
  }

  private speakSystem(text: string, options: VoiceOptions | null | undefined, gen: number, language: SpeechLanguage): void {
    if (!this.supported && defaultVoiceSpeaks(language)) {
      this.speaking = false;
      return this.flushIdle();
    }
    const synth = window.speechSynthesis;
    synth?.cancel();
    const chunks = chunkForSpeech(text);
    if (!chunks.length) return this.flushIdle();
    const voice = this.resolvedVoice(options, language);
    // The platform's default voice would read another language as if it were its own.
    if (!voice && !defaultVoiceSpeaks(language)) {
      this.speaking = false;
      if (!this.silentIn.has(language)) {
        this.silentIn.add(language);
        this.onSilent?.(language);
      }
      return this.flushIdle();
    }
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
    this.next = null;
    this.idleCallbacks = [];
    this.end();
  }

  private end(): void {
    const { ended } = this;
    this.ended = null;
    this.speakingModel = null;
    ended?.();
  }

  private flushIdle(): void {
    const { next } = this;
    if (next) {
      this.next = null;
      this.speaking = true;
      return next();
    }
    this.end();
    const cbs = this.idleCallbacks;
    this.idleCallbacks = [];
    for (const cb of cbs) cb();
  }
}

/** English on an English page may use the platform's default voice, also before its list has loaded. */
function defaultVoiceSpeaks(language: SpeechLanguage): boolean {
  return language === 'en' && documentLanguage() === 'en';
}

function errorText(e: unknown): string {
  return localizeError(e);
}

function preferredLang(): string {
  return typeof navigator !== 'undefined' && navigator.language ? navigator.language : 'en-US';
}
