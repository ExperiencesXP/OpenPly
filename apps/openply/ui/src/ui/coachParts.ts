import type { CoachNote, PlyAnalysis, ReviewSettings } from '../data/types';
import { classLabel, spansToHtml } from './format';
import { classBadge } from './icons';

/** Parts of a coach note that the review and the analysis board show alike. */
export function missedHtml(settings: ReviewSettings, note: CoachNote): string {
  const label = classLabel(settings, 'great');
  return `<p class="missed is-great">${classBadge('great', 18, label)}<span>${spansToHtml(note.missed ?? [], 'great', settings)}</span></p>`;
}

export function deeperHtml(settings: ReviewSettings, p: PlyAnalysis, note: CoachNote): string {
  return `<ul class="deeper">${note.deeper.map((row) => `<li>${spansToHtml(row, p.class, settings)}</li>`).join('')}</ul>`;
}
