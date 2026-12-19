import type { LinkBrowserId, LinkBrowserStatus, LinkHostReport } from '../data/appTypes';

/** Every browser the shell can register, in the order settings lists them. */
export const LINK_BROWSERS: readonly LinkBrowserId[] = ['firefox', 'chrome', 'edge', 'brave', 'chromium'];

/** Always listed in settings, detected or not; Chromium itself only when it is there. */
const ALWAYS_LISTED: ReadonlySet<LinkBrowserId> = new Set<LinkBrowserId>(['firefox', 'chrome', 'edge', 'brave']);

/** A Chromium extension id: exactly 32 letters from a to p. Mirrors `ChromiumExtensionId::parse`. */
const CHROMIUM_ID = /^[a-p]{32}$/;

export function isLinkBrowserId(value: string | undefined): value is LinkBrowserId {
  return value !== undefined && (LINK_BROWSERS as readonly string[]).includes(value);
}

/**
 * Checks an extension id typed into settings. Returns the trimmed id, or a message saying what is
 * wrong. Wildcards and `chrome-extension://` origins are refused: the manifest allows one concrete id.
 */
export function validateChromiumExtensionId(text: string): { id: string } | { error: string } {
  const id = text.trim();
  if (!id) return { error: 'Enter the OpenSkak extension ID first. Chrome, Edge and Brave show it on their extensions page.' };
  if (id.startsWith('chrome-extension://')) return { error: 'Paste only the ID, without chrome-extension:// or the trailing slash.' };
  if (id.includes('*')) return { error: 'Wildcards are not allowed. Ply Link only talks to one extension ID.' };
  if (id.length !== 32) return { error: `An extension ID is exactly 32 letters. This one has ${id.length}.` };
  if (!CHROMIUM_ID.test(id)) return { error: 'An extension ID only uses the lowercase letters a to p.' };
  return { id };
}

/** Which browsers settings lists: Firefox, Chrome, Edge and Brave always, Chromium when present. */
export function visibleLinkBrowsers(report: LinkHostReport): LinkBrowserStatus[] {
  return report.browsers.filter((b) => ALWAYS_LISTED.has(b.browser) || b.detected || b.installed || b.problem !== null);
}

export type LinkBadgeTone = 'ok' | 'warn' | 'idle' | 'muted';

/** The status badge beside a browser. */
export function linkBadge(status: LinkBrowserStatus): { tone: LinkBadgeTone; label: string } {
  if (status.installed) return { tone: 'ok', label: 'Connected' };
  if (status.problem) return { tone: 'warn', label: 'Needs repair' };
  if (status.detected) return { tone: 'idle', label: 'Not installed' };
  return { tone: 'muted', label: 'Not detected' };
}

/** The id to prefill: one an installed Chromium manifest already allows, else the pinned one. */
export function knownChromiumExtensionId(report: LinkHostReport | null): string {
  if (!report) return '';
  const installed = report.browsers.find((b) => b.format === 'chromium' && b.installed && b.extension_id);
  return installed?.extension_id ?? report.pinned_chromium_extension_id ?? '';
}

/**
 * What to send with a Chromium install: the typed id when there is one (validated), else nothing
 * when the shell has a pinned id, else an error asking for one.
 */
export function chromiumInstallId(typed: string, pinned: string | null): { id: string | undefined } | { error: string } {
  if (!typed.trim() && pinned) return { id: undefined };
  const checked = validateChromiumExtensionId(typed);
  return 'id' in checked ? { id: checked.id } : checked;
}

/** "Firefox", "Firefox and Brave", "Firefox, Google Chrome and Brave". */
export function joinLabels(labels: string[]): string {
  if (labels.length <= 1) return labels[0] ?? '';
  return `${labels.slice(0, -1).join(', ')} and ${labels[labels.length - 1]}`;
}
