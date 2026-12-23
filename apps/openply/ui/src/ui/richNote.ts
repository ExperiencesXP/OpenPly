import { t as tr } from '../i18n';
import { richNoteKey } from '../state/noteRewriter';
import type { AppState } from '../state/store';
import { segmentHtml } from './coachChat';
import { escapeHtml } from './icons';

/** The model's wording of the current note, and the line that says so and offers the original back. */
export function richNote(s: AppState): { body: string; footer: string } {
  const key = richNoteKey(s);
  const note = key ? s.richNotes[key] : undefined;
  if (!note) return { body: '', footer: '' };
  const hidden = s.richNotesHidden;
  const toggle = `<button class="link" data-action="toggleRichNote" data-rich-note>${escapeHtml(tr(hidden ? 'coachChat.showRewrite' : 'coachChat.showOriginal'))}</button>`;
  return {
    body: hidden ? '' : `<p class="why">${note.segments.map((seg, i) => segmentHtml(seg, i, 0, false)).join('')}</p>`,
    footer: `<p class="muted small">${hidden ? '' : `${escapeHtml(tr('coachChat.rewrittenBy', { model: note.model }))} `}${toggle}</p>`,
  };
}
