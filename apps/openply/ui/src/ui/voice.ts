import type { CoachNote, ReviewSettings } from '../data/types';
import { spansToPlain } from './format';

/** Read-aloud via the platform speech synthesis. Silent no-op where it is unavailable. */
export class Voice {
  private idleCallbacks: (() => void)[] = [];
  private speaking = false;

  get supported(): boolean {
    return typeof window !== 'undefined' && 'speechSynthesis' in window && 'SpeechSynthesisUtterance' in window;
  }

  speakNote(note: CoachNote, settings: ReviewSettings): void {
    const cls = note.class;
    const parts = [note.headline, note.why, note.better, note.time].map((s) => spansToPlain(s, cls, settings)).filter(Boolean);
    this.speak(parts.join('. ').replace(/\.\./g, '.'));
  }

  speak(text: string): void {
    if (!this.supported || !text) return this.flushIdle();
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(text);
    u.rate = 1.02;
    this.speaking = true;
    const done = () => {
      this.speaking = false;
      this.flushIdle();
    };
    u.onend = done;
    u.onerror = done;
    window.speechSynthesis.speak(u);
  }

  /** Run `fn` when nothing is being spoken (immediately when idle). */
  onIdle(fn: () => void): void {
    if (!this.speaking) fn();
    else this.idleCallbacks.push(fn);
  }

  cancel(): void {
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
