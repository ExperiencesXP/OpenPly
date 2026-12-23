import { t as tr } from '../i18n';
import { richNoteKey } from '../state/noteRewriter';
import type { AppState } from '../state/store';
import { segmentHtml } from './coachChat';
import { escapeHtml } from './icons';

/** The model's wording of the current note, and the line that says so and offers the original back. */
export function richNote(s: AppState): { body: string; footer: string } {
  const key = richNoteKey(s);
  const note = key ? s.richNotes[key] : undefined;
  const hidden = s.richNotesHidden;
  // Hidden notes are not asked for, so the way back is offered on every card, not only rewritten ones.
  if (!key || (!note && !hidden)) return { body: '', footer: '' };
  const toggle = `<button class="link" data-action="toggleRichNote" data-rich-note>${escapeHtml(tr(hidden ? 'coachChat.showRewrite' : 'coachChat.showOriginal'))}</button>`;
  return {
    body: hidden || !note ? '' : `<p class="why">${note.segments.map((seg, i) => segmentHtml(seg, i, 0, false)).join('')}</p>`,
    footer: `<p class="muted small">${hidden || !note ? '' : `${escapeHtml(tr('coachChat.rewrittenBy', { model: note.model }))} `}${toggle}</p>`,
  };
}
