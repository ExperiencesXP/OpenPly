import { t as tr } from '../i18n';

/** The puzzle modes with a Rated switch. The mode called Rated has none: it always counts. */
export type SwitchedMode = 'rush' | 'themes' | 'daily' | 'mistakes' | 'today';

const key = (mode: SwitchedMode) => `openply.puzzles.rated.${mode}`;

/** Whether the next attempt in this mode changes the puzzle rating. Off until switched on. */
export function ratedIn(mode: SwitchedMode): boolean {
  try { return localStorage.getItem(key(mode)) === 'on'; } catch { return false; }
}

export function toggleRated(mode: SwitchedMode): void {
  try { localStorage.setItem(key(mode), ratedIn(mode) ? 'off' : 'on'); } catch { /* It stays unrated. */ }
}

export function ratedLabel(rated: boolean): string {
  return rated ? tr('training.puzzles.rated') : tr('training.puzzles.notRated');
}

/** `action` is the screen's own click attribute. A locked switch shows what the running attempt does. */
export function ratedSwitch(on: boolean, action: string, locked = false): string {
  return `<button class="switch" role="switch" aria-checked="${on}" ${action}${locked ? ` disabled title="${tr('training.puzzles.ratedLocked')}"` : ''}>${tr('training.puzzles.rated')}<span class="switch-track"><span class="switch-thumb"></span></span></button>`;
}
