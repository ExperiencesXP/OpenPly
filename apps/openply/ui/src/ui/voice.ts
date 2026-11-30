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

const SAMPLE = 'Knight takes e5 is a blunder. It leaves the queen on d8 undefended, and after bishop takes f7, check, Black loses the queen.';

/**
 * Read-aloud via the platform speech synthesis. Silent no-op where it is unavailable.
 *
 * Moves and scores are spelled out ("knight takes e5, check"), text is spoken a sentence or two at
 * a time so long cards are not cut off, and the voice is the one the user chose, or else the most
 * natural English voice the system has.
 */
export class Voice {
  private idleCallbacks: (() => void)[] = [];
  private voicesListeners: (() => void)[] = [];
  private speaking = false;
  /** Bumped on every new speech or cancel, so callbacks of an older utterance do nothing. */
  private generation = 0;
  private cache: SpeechSynthesisVoice[] = [];

  constructor() {
    if (!this.supported) return;
    this.cache = window.speechSynthesis.getVoices();
    // Most engines load their voice list asynchronously and announce it with this event.
    window.speechSynthesis.addEventListener?.('voiceschanged', () => {
      this.cache = window.speechSynthesis.getVoices();
      for (const fn of this.voicesListeners) fn();
    });
  }

  get supported(): boolean {
    return typeof window !== 'undefined' && 'speechSynthesis' in window && 'SpeechSynthesisUtterance' in window;
  }

  /** English voices, best first. Empty until the platform has loaded its list. */
  voices(): SpeechSynthesisVoice[] {
    if (!this.supported) return [];
    if (!this.cache.length) this.cache = window.speechSynthesis.getVoices();
    return rankVoices(this.cache, preferredLang());
  }

  /** Everything the settings' voice section shows. */
  menu(): VoiceMenu {
    const voices = this.voices();
    return { supported: this.supported, voices, auto: voices[0] ?? null };
  }

  /** Called when the platform's voice list arrives or changes. */
  onVoicesChanged(fn: () => void): () => void {
    this.voicesListeners.push(fn);
    return () => {
      this.voicesListeners = this.voicesListeners.filter((f) => f !== fn);
    };
  }

  /** The voice that will actually speak with these options. */
  resolvedVoice(options: VoiceOptions | null | undefined): SpeechSynthesisVoice | null {
    if (!this.supported) return null;
    return pickVoice(this.cache.length ? this.cache : window.speechSynthesis.getVoices(), options?.name ?? null, preferredLang());
  }

  speakNote(note: CoachNote, settings: ReviewSettings): void {
    const cls = note.class;
    const parts = [note.headline, note.why, note.better, note.time].map((s) => spansToSpeech(s, cls, settings));
    this.speak(joinSentences(parts), settings.voice_options);
  }

  /** Read a short sample with these options, for the settings' Test button. */
  preview(options: VoiceOptions | null | undefined): void {
    this.speak(SAMPLE, options);
  }

  speak(text: string, options?: VoiceOptions | null): void {
    if (!this.supported || !text) return this.flushIdle();
    const synth = window.speechSynthesis;
    synth.cancel();
    const gen = ++this.generation;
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

  cancel(): void {
    this.generation++;
    if (this.supported) window.speechSynthesis.cancel();
    this.speaking = false;
    this.idleCallbacks = [];
  }

  private flushIdle(): void {
    const cbs = this.idleCallbacks;
    this.idleCallbacks = [];
    for (const cb of cbs) cb();
  }
}

function preferredLang(): string {
  return typeof navigator !== 'undefined' && navigator.language ? navigator.language : 'en-US';
}
