import { documentLanguage, t } from '../i18n';
import {
  DEFAULT_CLASS_LABELS,
  type MoveClass,
  type ReviewSettings,
  type Span,
} from '../data/types';
import { escapeHtml } from './icons';

/** The user's label for a class (custom text as typed, otherwise chess.com's default). */
export function classLabel(settings: Pick<ReviewSettings, 'class_labels'>, cls: MoveClass): string {
  const custom = settings.class_labels[cls]?.trim();
  return custom || t(`class.${cls}`);
}

function indefinite(word: string): string {
  return /^[aeiou]/i.test(word) ? 'an' : 'a';
}

/**
 * Substitute class tokens in coach text: `{class}` -> label (lower-case when it is still the
 * default so sentences read naturally), `{a:class}` -> "a blunder" / "an inaccuracy" / "a Clown".
 */
export function resolveClassTokens(
  text: string,
  cls: MoveClass,
  settings: Pick<ReviewSettings, 'class_labels'>,
): string {
  const custom = settings.class_labels[cls]?.trim();
  // Desktop and preview headlines can split the connector and class across text spans.
  if (documentLanguage() !== 'en' && /^ is (?:\{(?:a:)?class\})?$/.test(text)) {
    return t('coach.headline', { label: text.endsWith('}') ? classLabel(settings, cls) : '' });
  }
  if (documentLanguage() !== 'en' && /^\{(?:a:)?class\}$/.test(text)) return classLabel(settings, cls);
  const word = custom ? custom : DEFAULT_CLASS_LABELS[cls].toLowerCase();
  return text
    .replace(/\{a:class\}/g, `${indefinite(word)} ${word}`)
    .replace(/\{class\}/g, word);
}

/** Spans to HTML. Moves and squares carry data attributes so hovering draws their arrow. */
export function spansToHtml(spans: Span[], cls: MoveClass, settings: ReviewSettings): string {
  return spans
    .map((s) => {
      switch (s.kind) {
        case 'text':
          return escapeHtml(resolveClassTokens(s.text, cls, settings));
        case 'move':
          return s.uci
            ? `<span class="sp sp-move" tabindex="0" data-hover-uci="${s.uci}">${escapeHtml(s.san)}</span>`
            : `<span class="sp sp-move">${escapeHtml(s.san)}</span>`;
        case 'square':
          return `<span class="sp sp-square" tabindex="0" data-hover-square="${s.square}">${escapeHtml(s.text)}</span>`;
        case 'eval':
          return `<span class="sp sp-eval">${escapeHtml(s.text)}</span>`;
      }
    })
    .join('');
}

/** Plain text, class tokens resolved (read-aloud, aria labels). */
export function spansToPlain(spans: Span[], cls: MoveClass, settings: ReviewSettings): string {
  return spans
    .map((s) => (s.kind === 'text' ? resolveClassTokens(s.text, cls, settings) : s.kind === 'move' ? s.san : s.text))
    .join('')
    .replace(/\u2212/g, 'minus ');
}

export function fmtAcc(n: number | null | undefined): string {
  return n == null ? '\u2013' : n.toFixed(1);
}
