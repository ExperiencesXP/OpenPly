/**
 * Interface strings, kept out of the markup so they can be translated.
 *
 * `en` is the source catalog and the fallback for any key a translation lacks. A message is a
 * string with `{name}` placeholders, or, for anything with a count, one string per plural category
 * (`Intl.PluralRules`: `zero`, `one`, `two`, `few`, `many`, `other`; `other` is required). The count
 * is formatted in the current locale before it is substituted for `{count}`.
 *
 * To add a language: add a catalog with the same keys, register it in `CATALOGS`, and list its
 * language tag in `languageFor`. Untranslated keys fall back to English.
 */
import { formatNumber, getLocale, pluralRules } from './locale';

type Plural = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };
type Message = string | Plural;

export const en = {
  'openings.search': 'Search openings, variations or ECO',
  'openings.minimum': 'Minimum games per family',
  'openings.any': 'Any sample size',
  'openings.atLeast': '{count}+ games',
  'openings.clear': 'Reset table',
  'openings.count': 'Showing {shown} of {total} opening families',
  'openings.none': 'No matches. Try a shorter search or a lower game minimum.',
  'openings.compare': 'Other named openings with the same colour scored {score} across {games}.',
  'openings.gap': 'Difference in percentage points',
  'openings.help': 'Score counts a win as one point and a draw as half. The bar shows the 95% interval. Expand a family to see games, variations and how your score compares with other named openings of the same colour. Table filters leave that comparison unchanged.',
  'app.name': 'OpenPly',
  'nav.main': 'Main',
  'nav.home': 'OpenPly, Library',
  'nav.library': 'Library',
  'nav.player': 'Player',
  'nav.opening': 'Opening',
  'nav.insights': 'Insights',
  'nav.train': 'Train',
  'nav.analysis': 'Analysis',
  'nav.review': 'Review',
  'nav.import': 'Import',
  'nav.settings': 'Settings',
  'nav.closeReview': 'Close the review',
  'nav.analysisBoard': 'Analysis board',
  'nav.queue.paused': { one: 'Analysis paused: {count} game waiting', other: 'Analysis paused: {count} games waiting' },
  'nav.queue.running': { one: 'Analysing {count} game', other: 'Analysing {count} games' },
  'nav.updateReady': 'Update ready to install',
  'nav.updateAvailable': 'Update available',
  'title.page': '{page} · OpenPly',

  'engine.label': 'Engine status',
  'engine.dialog': 'Engine',
  'engine.missing': 'No chess engine found. Open Settings to choose one.',
  'engine.busy': '{name} is analysing.',
  'engine.busyQueued': { one: '{name} is analysing, {count} more queued.', other: '{name} is analysing, {count} more queued.' },
  'engine.ready': '{name} is ready.',
  'engine.fallbackName': 'Engine',
  'engine.found': 'Engine found',
  'engine.none': 'No engine',
  'engine.status.missing': 'Not set up',
  'engine.status.busy': 'Analysing',
  'engine.status.ready': 'Ready',
  'engine.queue.title': 'Analysis queue',
  'engine.queue.empty': 'No games waiting for analysis.',
  'engine.queue.paused': { one: 'Paused · {count} game in the queue', other: 'Paused · {count} games in the queue' },
  'engine.queue.running': { one: 'Analysing · {count} game in the queue', other: 'Analysing · {count} games in the queue' },
  'engine.queue.progress': 'Queue progress',
  'engine.resume': 'Resume',
  'engine.pause': 'Pause',
  'engine.stopAll': 'Stop all',
  'engine.openGame': 'Open game',
  'engine.threads': 'Threads',
  'engine.hash': 'Hash',
  'engine.hashValue': '{mb} MB',
  'engine.path': 'Path',
  'engine.needed': 'OpenPly needs a UCI engine such as Stockfish on this computer to analyse games.',
  'engine.choose': 'Choose an engine',
  'engine.settings': 'Engine settings',
  'engine.stopped': { one: 'Stopped {count} game', other: 'Stopped {count} games' },
  'engine.nothingToStop': 'Nothing to stop',
  'engine.error': 'Engine: {message}',

  'update.readyToast': 'Update ready to install — open Settings → Updates',
  'update.availableToast': 'Update available ({label}) — open Settings → Updates',

  'count.games': { one: '{count} game', other: '{count} games' },
  'count.moves': { one: '{count} move', other: '{count} moves' },
  'time.justNow': 'just now',
  'time.minutesAgo': { one: '{count} min ago', other: '{count} min ago' },
  'time.hoursAgo': { one: '{count} h ago', other: '{count} h ago' },
  'time.daysAgo': { one: '{count} d ago', other: '{count} d ago' },
  'time.never': 'never',
} as const satisfies Record<string, Message>;

export type MessageKey = keyof typeof en;
export type Catalog = Partial<Record<MessageKey, Message>>;

const CATALOGS: Record<string, Catalog> = { en };

/** The catalog language for a locale: its language subtag when there is a catalog for it. */
export function languageFor(locale: string): string {
  const language = locale.split('-')[0]?.toLowerCase() ?? 'en';
  return language in CATALOGS ? language : 'en';
}

/** Registers (or replaces) a catalog, for a translation or a test. */
export function registerCatalog(language: string, catalog: Catalog): void {
  CATALOGS[language] = catalog;
}

function lookup(key: MessageKey): Message {
  return CATALOGS[languageFor(getLocale())]?.[key] ?? en[key];
}

function fill(template: string, params: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    if (value === undefined) return match;
    return typeof value === 'number' ? formatNumber(value) : value;
  });
}

/** One interface string, with `{name}` placeholders filled. Numbers are formatted for the locale. */
export function t(key: MessageKey, params: Record<string, string | number> = {}): string {
  const message = lookup(key);
  if (typeof message === 'string') return fill(message, params);
  const count = typeof params['count'] === 'number' ? params['count'] : 0;
  return fill(message[pluralRules().select(count)] ?? message.other, params);
}

/** `t` for counted messages: `tn('count.games', 3)` → `3 games`. */
export function tn(key: MessageKey, count: number, params: Record<string, string | number> = {}): string {
  return t(key, { ...params, count });
}
