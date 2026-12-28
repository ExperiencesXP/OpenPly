import { t } from '../i18n';

const bestKey = 'openply.puzzleBest';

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
