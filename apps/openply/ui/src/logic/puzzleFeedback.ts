import { t } from '../i18n';

const soundKey = 'openply.puzzleSounds';
const bestKey = 'openply.puzzleBest';
let audio: AudioContext | undefined;

export function soundsOn(): boolean {
  try { return localStorage.getItem(soundKey) === 'on'; } catch { return false; }
}

export function toggleSounds(): void {
  try { localStorage.setItem(soundKey, soundsOn() ? 'off' : 'on'); } catch { return; }
  puzzleTone(true);
}

/** Short local cues, independent of the narration and of any downloaded assets. */
export function puzzleTone(correct: boolean): void {
  if (!soundsOn()) return;
  try {
    audio ??= new AudioContext();
    void audio.resume().catch(() => {});
    const tone = audio.createOscillator();
    const gain = audio.createGain();
    const now = audio.currentTime;
    tone.frequency.setValueAtTime(correct ? 440 : 330, now);
    tone.frequency.exponentialRampToValueAtTime(correct ? 660 : 247, now + 0.12);
    gain.gain.setValueAtTime(0.06, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.2);
    tone.connect(gain).connect(audio.destination);
    tone.start();
    tone.stop(now + 0.21);
  } catch { /* Audio is optional on embedded webviews. */ }
}

/** The archive counts consecutive solves across calendar days. */
export function comboLabel(streak: number): string {
  let best = streak;
  try {
    const stored = Number(localStorage.getItem(bestKey));
    // An unreadable value counts as no best yet, so the next streak replaces it.
    const saved = Number.isSafeInteger(stored) ? stored : 0;
    best = Math.max(saved, streak);
    if (best > saved) localStorage.setItem(bestKey, String(best));
  } catch { /* Keep the current streak visible if storage is disabled. */ }
  return t('training.puzzles.combo', { value: streak, value2: best });
}
