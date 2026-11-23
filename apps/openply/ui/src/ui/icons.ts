import type { MoveClass } from '../data/types';

/**
 * Drawn SVG icon set. No emoji, no icon font. Class badges are a filled circle with a white
 * glyph, coloured by the `--c-<class>` design token so light/dark themes stay in one place.
 */

const WHITE = '#fff';

const excl = (x: number, s = 1) =>
  `<g transform="translate(${x} 12) scale(${s}) translate(0 -12)"><path d="M0 6.3V13" stroke="${WHITE}" stroke-width="2.7" stroke-linecap="round" fill="none"/><circle cx="0" cy="17.2" r="1.45" fill="${WHITE}"/></g>`;

const ques = (x: number, s = 1) =>
  `<g transform="translate(${x} 12) scale(${s}) translate(0 -12)"><path d="M-2.7 9.6a2.9 2.9 0 1 1 4.4 2.5c-1 .6-1.7 1.2-1.7 2.4" stroke="${WHITE}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="0" cy="17.4" r="1.45" fill="${WHITE}"/></g>`;

const GLYPHS: Record<MoveClass, string> = {
  brilliant: excl(8.4, 0.92) + excl(15.6, 0.92),
  great: excl(12, 1.05),
  best: `<path d="M12 5.6l1.9 4.5 4.9.4-3.7 3.2 1.1 4.8-4.2-2.6-4.2 2.6 1.1-4.8-3.7-3.2 4.9-.4z" fill="${WHITE}" stroke="${WHITE}" stroke-width=".8" stroke-linejoin="round"/>`,
  excellent: `<path d="M6.2 11.2h2.7v7.2H6.2zM10.4 11.4l2.5-5c1.4 0 2.3 1 2 2.3l-.5 2h3.2c1 0 1.8.9 1.6 1.9l-.9 4.3c-.2.9-.9 1.5-1.8 1.5h-6.1z" fill="${WHITE}" stroke="${WHITE}" stroke-width=".7" stroke-linejoin="round"/>`,
  good: `<path d="M7.1 12.6l3.3 3.3 6.5-6.9" stroke="${WHITE}" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round" fill="none"/>`,
  book: `<path d="M5.4 8.2q3.4-1.1 6.6 1v8.4q-3.2-2.1-6.6-1zM18.6 8.2q-3.4-1.1-6.6 1v8.4q3.2-2.1 6.6-1z" fill="${WHITE}" stroke="${WHITE}" stroke-width=".8" stroke-linejoin="round"/>`,
  inaccuracy: ques(8.6, 0.88) + excl(16.1, 0.88),
  mistake: ques(12, 1.05),
  miss: `<path d="M8.4 8.4l7.2 7.2M15.6 8.4l-7.2 7.2" stroke="${WHITE}" stroke-width="2.7" stroke-linecap="round" fill="none"/>`,
  blunder: ques(8.4, 0.92) + ques(15.6, 0.92),
  forced: `<path d="M7 12h9.2M12.6 8l4 4-4 4" stroke="${WHITE}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>`,
};

/** Filled circle badge with a glyph. `size` is the rendered edge in px. */
export function classBadge(cls: MoveClass, size = 20, title?: string): string {
  const t = title ? `<title>${escapeHtml(title)}</title>` : '';
  return `<svg class="badge badge-${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" role="img" aria-label="${escapeHtml(title ?? cls)}">${t}<circle cx="12" cy="12" r="11.2" fill="var(--c-${cls})"/>${GLYPHS[cls]}</svg>`;
}

export function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c] as string);
}

const S = (inner: string, size = 20, cls = '') =>
  `<svg class="icon ${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${inner}</svg>`;

const F = (inner: string, size = 20, cls = '') =>
  `<svg class="icon ${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor" stroke="none" aria-hidden="true" focusable="false">${inner}</svg>`;

export const icons = {
  first: (s = 20) => F('<rect x="4.6" y="5.5" width="2.4" height="13" rx="1.1"/><path d="M19.5 6.3v11.4a.8.8 0 0 1-1.2.7L9.4 12.7a.8.8 0 0 1 0-1.4l8.9-5.7a.8.8 0 0 1 1.2.7z"/>', s),
  prev: (s = 20) => F('<path d="M17.2 6.1v11.8a.9.9 0 0 1-1.4.8l-8.4-5.9a.9.9 0 0 1 0-1.6l8.4-5.9a.9.9 0 0 1 1.4.8z"/>', s),
  next: (s = 20) => F('<path d="M6.8 6.1v11.8a.9.9 0 0 0 1.4.8l8.4-5.9a.9.9 0 0 0 0-1.6L8.2 5.3a.9.9 0 0 0-1.4.8z"/>', s),
  last: (s = 20) => F('<rect x="17" y="5.5" width="2.4" height="13" rx="1.1"/><path d="M4.5 6.3v11.4a.8.8 0 0 0 1.2.7l8.9-5.7a.8.8 0 0 0 0-1.4L5.7 5.6a.8.8 0 0 0-1.2.7z"/>', s),
  play: (s = 20) => F('<path d="M7.5 5.2v13.6a.9.9 0 0 0 1.4.8l10.4-6.8a.9.9 0 0 0 0-1.5L8.9 4.4a.9.9 0 0 0-1.4.8z"/>', s),
  pause: (s = 20) => F('<rect x="6" y="5" width="4.2" height="14" rx="1.2"/><rect x="13.8" y="5" width="4.2" height="14" rx="1.2"/>', s),
  flip: (s = 20) => S('<path d="M8 4v15M4.5 15.5 8 19l3.5-3.5M16 20V5M12.5 8.5 16 5l3.5 3.5"/>', s),
  keyNext: (s = 20) => S('<path d="M6 6l6 6-6 6M13 6l6 6-6 6"/>', s),
  gear: (s = 20) =>
    S('<circle cx="12" cy="12" r="8.3" stroke-width="3.2" stroke-dasharray="2.4 4.04"/><circle cx="12" cy="12" r="6.2"/><circle cx="12" cy="12" r="2.4"/>', s),
  speaker: (s = 20) => S('<path d="M4 9.5h3.4L12 5.8v12.4l-4.6-3.7H4z" fill="currentColor"/><path d="M15.4 9.2a4.2 4.2 0 0 1 0 5.6M18 6.6a8 8 0 0 1 0 10.8"/>', s),
  speakerOff: (s = 20) => S('<path d="M4 9.5h3.4L12 5.8v12.4l-4.6-3.7H4z" fill="currentColor"/><path d="M16 9.6l4.6 4.8M20.6 9.6 16 14.4"/>', s),
  back: (s = 20) => S('<path d="M14.5 5 7.5 12l7 7"/>', s),
  chevronDown: (s = 18) => S('<path d="M6 9.5l6 6 6-6"/>', s),
  chevronUp: (s = 18) => S('<path d="M6 14.5l6-6 6 6"/>', s),
  chevronLeft: (s = 18) => S('<path d="M14.5 6l-6 6 6 6"/>', s),
  chevronRight: (s = 18) => S('<path d="M9.5 6l6 6-6 6"/>', s),
  close: (s = 18) => S('<path d="M6 6l12 12M18 6 6 18"/>', s),
  check: (s = 16) => S('<path d="M5 12.8l4.3 4.3L19 7.4" stroke-width="2.6"/>', s),
  info: (s = 16) => S('<circle cx="12" cy="12" r="9"/><path d="M12 11v5.5"/><circle cx="12" cy="7.7" r=".6" fill="currentColor"/>', s),
  eye: (s = 18) => S('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>', s),
  star: (s = 18) => S('<path d="M12 4.2l2.4 5.2 5.6.6-4.2 3.8 1.2 5.6-5-2.9-5 2.9 1.2-5.6L4 10l5.6-.6z"/>', s),
  retry: (s = 18) => S('<path d="M4.5 12a7.5 7.5 0 1 0 2.4-5.5M4.5 4.5v4h4"/>', s),
  explore: (s = 18) => S('<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l5 5"/>', s),
  bulb: (s = 18) => S('<path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2V16h5v-.1c0-.8.4-1.5 1-2A6 6 0 0 0 12 3z"/>', s),
  crosshair: (s = 18) => S('<circle cx="12" cy="12" r="7"/><path d="M12 2.5v5M12 16.5v5M2.5 12h5M16.5 12h5"/>', s),
  clock: (s = 16) => S('<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>', s),
  logo: (s = 24) =>
    `<svg class="icon logo" width="${s}" height="${s}" viewBox="0 0 32 32" aria-hidden="true"><rect width="32" height="32" rx="8" fill="#81B64C"/><path d="M8 21.5l8-4.5 8 4.5-8 4.5z" fill="#fff" opacity=".55"/><path d="M8 16l8-4.5 8 4.5-8 4.5z" fill="#fff" opacity=".8"/><path d="M8 10.5L16 6l8 4.5-8 4.5z" fill="#fff"/></svg>`,
};
