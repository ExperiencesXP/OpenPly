import logoSvg from '../assets/logo.svg?raw';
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

function badge(name: string, glyph: string, size: number, title: string | undefined): string {
  const t = title ? `<title>${escapeHtml(title)}</title>` : '';
  return `<svg class="badge badge-${name}" width="${size}" height="${size}" viewBox="0 0 24 24" role="img" aria-label="${escapeHtml(title ?? name)}">${t}<circle cx="12" cy="12" r="11.2" fill="var(--c-${name})"/>${glyph}</svg>`;
}

/** Filled circle badge with a glyph. `size` is the rendered edge in px. */
export function classBadge(cls: MoveClass, size = 20, title?: string): string {
  return badge(cls, GLYPHS[cls], size, title);
}

/** Tricky (!?) is a second marker beside the move's class, drawn like the class badges. */
export function trickyBadge(size = 20, title?: string): string {
  return badge('tricky', excl(7.9, 0.88) + ques(15.4, 0.88), size, title);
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
  expand: (s = 18) => S('<path d="M14 4.5h5.5V10M10 19.5H4.5V14M19.5 4.5l-6 6M4.5 19.5l6-6"/>', s),
  shrink: (s = 18) => S('<path d="M19 10.5h-5.5V5M5 13.5h5.5V19M13.5 10.5l6-6M10.5 13.5l-6 6"/>', s),
  chevronDown: (s = 18) => S('<path d="M6 9.5l6 6 6-6"/>', s),
  chevronUp: (s = 18) => S('<path d="M6 14.5l6-6 6 6"/>', s),
  chevronLeft: (s = 18) => S('<path d="M14.5 6l-6 6 6 6"/>', s),
  chevronRight: (s = 18) => S('<path d="M9.5 6l6 6-6 6"/>', s),
  copy: (s = 18) => S('<rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/>', s),
  close: (s = 18) => S('<path d="M6 6l12 12M18 6 6 18"/>', s),
  check: (s = 16) => S('<path d="M5 12.8l4.3 4.3L19 7.4" stroke-width="2.6"/>', s),
  info: (s = 16) => S('<circle cx="12" cy="12" r="9"/><path d="M12 11v5.5"/><circle cx="12" cy="7.7" r=".6" fill="currentColor"/>', s),
  eye: (s = 18) => S('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>', s),
  star: (s = 18) => S('<path d="M12 4.2l2.4 5.2 5.6.6-4.2 3.8 1.2 5.6-5-2.9-5 2.9 1.2-5.6L4 10l5.6-.6z"/>', s),
  deepen: (s = 14) => S('<path d="M12 19V8M7 12.6l5-5 5 5M6 4.4h12"/>', s),
  retry: (s = 18) => S('<path d="M4.5 12a7.5 7.5 0 1 0 2.4-5.5M4.5 4.5v4h4"/>', s),
  explore: (s = 18) => S('<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l5 5"/>', s),
  bulb: (s = 18) => S('<path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2V16h5v-.1c0-.8.4-1.5 1-2A6 6 0 0 0 12 3z"/>', s),
  crosshair: (s = 18) => S('<circle cx="12" cy="12" r="7"/><path d="M12 2.5v5M12 16.5v5M2.5 12h5M16.5 12h5"/>', s),
  clock: (s = 16) => S('<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>', s),
  library: (s = 22) => S('<rect x="3.5" y="4.5" width="17" height="4.2" rx="1.2"/><path d="M5.2 8.7v8.6a2 2 0 0 0 2 2h9.6a2 2 0 0 0 2-2V8.7M10 12.6h4"/>', s),
  board: (s = 22) => S('<rect x="3.8" y="3.8" width="16.4" height="16.4" rx="2.2"/><path d="M3.8 12h16.4M12 3.8v16.4"/><rect x="12" y="3.8" width="8.2" height="8.2" fill="currentColor" stroke="none" opacity=".9"/><rect x="3.8" y="12" width="8.2" height="8.2" fill="currentColor" stroke="none" opacity=".9"/>', s),
  analysis: (s = 22) => S('<rect x="3.6" y="3.6" width="12" height="12" rx="1.8"/><path d="M3.6 9.6h12M9.6 3.6v12"/><circle cx="16.4" cy="16.4" r="3.7" fill="var(--surface, #fff)"/><path d="M19.1 19.1l2.1 2.1"/>', s),
  importIcon: (s = 22) => S('<path d="M12 4.2v10.2M7.8 10.4l4.2 4.2 4.2-4.2M4.8 18.8h14.4"/>', s),
  search: (s = 18) => S('<circle cx="10.6" cy="10.6" r="6.2"/><path d="M15.2 15.2l5 5"/>', s),
  starFilled: (s = 18) => F('<path d="M12 3.6l2.6 5.5 6 .7-4.5 4.1 1.3 5.9-5.4-3.1-5.4 3.1 1.3-5.9-4.5-4.1 6-.7z"/>', s),
  filter: (s = 18) => S('<path d="M4 6.5h16M7 12h10M10 17.5h4"/>', s),
  edit: (s = 16) => S('<path d="m14 6 4 4M5 19l1-5L16 4a2.1 2.1 0 0 1 4 4L10 18l-5 1Z"/>', s),
  tag: (s = 18) => S('<path d="M4.5 4.5h7.2l7.8 7.8-7.2 7.2-7.8-7.8z"/><circle cx="8.6" cy="8.6" r=".8" fill="currentColor"/>', s),
  file: (s = 20) => S('<path d="M7 3.8h6.8L18.6 8.6V19a1.2 1.2 0 0 1-1.2 1.2H7A1.2 1.2 0 0 1 5.8 19V5A1.2 1.2 0 0 1 7 3.8zM13.6 4v4.8h4.8M9 13.4h6M9 16.6h4"/>', s),
  link: (s = 18) => S('<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>', s),
  trash: (s = 18) => S('<path d="M4.5 7h15M9.5 7V4.8h5V7M6.8 7l.8 12.2h8.8L17.2 7M10.2 10.8v5.6M13.8 10.8v5.6"/>', s),
  warn: (s = 18) => S('<path d="M12 4.2l9 15.6H3z"/><path d="M12 10v4.6"/><circle cx="12" cy="17.2" r=".7" fill="currentColor"/>', s),
  cpu: (s = 18) => S('<rect x="7" y="7" width="10" height="10" rx="2"/><path d="M9.5 3.5v3M14.5 3.5v3M9.5 17.5v3M14.5 17.5v3M3.5 9.5h3M3.5 14.5h3M17.5 9.5h3M17.5 14.5h3"/>', s),
  plus: (s = 18) => S('<path d="M12 5v14M5 12h14"/>', s),
  plug: (s = 18) => S('<path d="M9 3.8v4.4M15 3.8v4.4M6.4 8.2h11.2v3.2a5.6 5.6 0 0 1-11.2 0zM12 17v3.2"/>', s),
  shield: (s = 18) => S('<path d="M12 3.6l7 2.6v5.4c0 4.4-2.9 7.6-7 9-4.1-1.4-7-4.6-7-9V6.2z"/><path d="M12 8.8v4.2"/><circle cx="12" cy="15.8" r=".7" fill="currentColor"/>', s),
  pin: (s = 18) => S('<path d="M12 17v5M9 4h6l-1 5 3 3v2H7v-2l3-3z"/>', s),
  columns: (s = 18) => S('<rect x="3.5" y="4.5" width="7" height="15" rx="1.4"/><rect x="13.5" y="4.5" width="7" height="15" rx="1.4"/>', s),
  eyeOff: (s = 18) => S('<path d="M3 3l18 18M10.6 10.6a2.8 2.8 0 0 0 3.8 3.8M9.9 5.3A10 10 0 0 1 21.5 12a11 11 0 0 1-3.3 4.2M6.2 6.8A11.3 11.3 0 0 0 2.5 12s3.5 6.5 9.5 6.5c1.7 0 3.3-.4 4.7-1.1"/>', s),
  download: (s = 18) => S('<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5M4.5 19h15"/>', s),
  gitBranch: (s = 18) => S('<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="6" cy="18" r="2.5"/><path d="M6 8.5v7M18 8.5a6 6 0 0 1-6 6H6"/>', s),
  more: (s = 18) => S('<circle cx="5.5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="18.5" cy="12" r="1.2"/>', s),
  swords: (s = 18) => S('<path d="M14.5 4.5 19.5 4.5 19.5 9.5 9.5 19.5 4.5 14.5zM4.5 4.5l5 5M14.5 14.5l5 5"/>', s),
  tablebase: (s = 18) => S('<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M4 9.5h16M4 14.5h16M10 4v16"/>', s),
  infinity: (s = 16) => S('<path d="M18.178 8c5.096 0 5.096 8 0 8-5.095 0-7.133-8-12.739-8-4.585 0-4.585 8 0 8 5.606 0 7.644-8 12.74-8z"/>', s),
  /** The app's king, in the version for small sizes (written by src-tauri/tools/make_icon.py). */
  logo: (s = 24) => logoSvg.trim().replace('<svg ', `<svg class="icon logo" width="${s}" height="${s}" aria-hidden="true" `),
};
