import type { LinkBrowserId, LinkBrowserStatus, LinkHostReport } from '../data/appTypes';
import { t, type MessageKey } from '../i18n';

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
  if (!id) return { error: t('link.idEmpty') };
  if (id.startsWith('chrome-extension://')) return { error: t('link.idOrigin') };
  if (id.includes('*')) return { error: t('link.idWildcard') };
  if (id.length !== 32) return { error: t('link.idLength', { count: id.length }) };
  if (!CHROMIUM_ID.test(id)) return { error: t('link.idLetters') };
  return { id };
}

/** Which browsers settings lists: Firefox, Chrome, Edge and Brave always, Chromium when present. */
export function visibleLinkBrowsers(report: LinkHostReport): LinkBrowserStatus[] {
  return report.browsers.filter((b) => ALWAYS_LISTED.has(b.browser) || b.detected || b.installed || b.problem !== null);
}

export type LinkBadgeTone = 'ok' | 'warn' | 'idle' | 'muted';

/** The status badge beside a browser. */
export function linkBadge(status: LinkBrowserStatus): { tone: LinkBadgeTone; label: MessageKey } {
  if (status.installed) return { tone: 'ok', label: 'link.badgeInstalled' };
  if (status.problem) return { tone: 'warn', label: 'link.badgeRepair' };
  if (status.detected) return { tone: 'idle', label: 'link.badgeNotInstalled' };
  return { tone: 'muted', label: 'link.badgeNotDetected' };
}

/** Codes of `openply_link::check::CheckResult` (and of a manifest's `problem`), each with its cause and fix. */
const FACTS: Record<string, readonly [cause: MessageKey, fix: MessageKey]> = {
  not_installed: ['link.causeNotInstalled', 'link.fixInstall'],
  unreadable: ['link.causeUnreadable', 'link.fixRepair'],
  other_host: ['link.causeOtherHost', 'link.fixRepair'],
  extension_missing: ['link.causeExtensionMissing', 'link.fixRepair'],
  extension_unknown: ['link.causeExtensionUnknown', 'link.fixRepair'],
  program_missing: ['link.causeProgramMissing', 'link.fixRepair'],
  registry: ['link.causeRegistry', 'link.fixRepair'],
  start_failed: ['link.causeStartFailed', 'link.fixReinstall'],
  no_answer: ['link.causeNoAnswer', 'link.fixRestart'],
  bad_answer: ['link.causeBadAnswer', 'link.fixReinstall'],
  archive_unavailable: ['link.causeArchive', 'link.fixArchive'],
};

/** Why Ply Link does not work for a browser and what to do about it, in the reader's language. */
export function checkFacts(code: string): { cause: string; fix: string } {
  const facts = FACTS[code];
  return facts ? { cause: t(facts[0]), fix: t(facts[1]) } : { cause: code, fix: '' };
}

/** The second extension a Chromium manifest already allows: prefilled, so a repair keeps it. */
export function knownChromiumExtensionId(report: LinkHostReport | null): string {
  return report?.browsers.find((b) => b.extension_id && b.extension_id !== report.pinned_chromium_extension_id)?.extension_id ?? '';
}

/**
 * What to send with a Chromium install: the typed id when there is one (validated), else nothing
 * when the shell knows OpenPly's own id, else an error asking for one.
 */
export function chromiumInstallId(typed: string, pinned: string | null): { id: string | undefined } | { error: string } {
  if (!typed.trim() && pinned) return { id: undefined };
  const checked = validateChromiumExtensionId(typed);
  return 'id' in checked ? { id: checked.id } : checked;
}

/** "Firefox", "Firefox and Brave", "Firefox, Google Chrome and Brave", in the reader's language. */
export function joinLabels(labels: string[]): string {
  if (labels.length <= 1) return labels[0] ?? '';
  return t('link.and', { first: labels.slice(0, -1).join(', '), last: labels[labels.length - 1]! });
}
