/**
 * The locale OpenPly formats numbers and dates in, and the cached `Intl` formatters built on it.
 *
 * Two separate questions:
 * - Which *language* the interface text is in: always one of the catalogs in `messages.ts`
 *   selected by the user or matched to system preferences.
 * - Which *locale* numbers and dates follow: the system's own, unchanged, so a German system shows
 *   `1.234` and `30. Nov.` even while the text is English. That is what a user's OS settings ask for.
 *
 * Formatting here never hard-codes `en-US`. Code that needs a stable machine format (PGN dates, file
 * names) does not use these helpers.
 */

export const DEFAULT_LOCALE = 'en-GB';

let current = initialLocale();
const listeners = new Set<(locale: string) => void>();
const cache = new Map<string, Intl.NumberFormat | Intl.DateTimeFormat | Intl.PluralRules | Intl.RelativeTimeFormat>();
let languageLoader: ((lang: Language) => Promise<boolean> | boolean) | null = null;

/** Internal hook registered by `messages.ts` so switching to a lazy language loads its chunk and re-notifies. */
export function registerLanguageLoader(loader: (lang: Language) => Promise<boolean> | boolean): void {
  languageLoader = loader;
}

function supported(tag: string): string | null {
  try {
    return Intl.getCanonicalLocales(tag)[0] ?? null;
  } catch {
    return null;
  }
}

/** The first valid tag the system prefers, or the default. */
export function resolveLocale(preferred: readonly (string | null | undefined)[]): string {
  for (const tag of preferred) {
    if (!tag) continue;
    const canonical = supported(tag);
    if (canonical) return canonical;
  }
  return DEFAULT_LOCALE;
}

function initialLocale(): string {
  const nav = typeof navigator === 'undefined' ? undefined : navigator;
  const query = typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('locale');
  return resolveLocale([query, ...(nav?.languages ?? []), nav?.language]);
}

export function getLocale(): string {
  return current;
}

/** Switches the formatting locale (tests, the browser preview's `?locale=`), and tells listeners. */
export function setLocale(tag: string): string {
  const next = resolveLocale([tag]);
  if (next === current) return current;
  current = next;
  cache.clear();
  notify();
  return current;
}

export function onLocaleChange(listener: (locale: string) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function cached<T extends Intl.NumberFormat | Intl.DateTimeFormat | Intl.PluralRules | Intl.RelativeTimeFormat>(
  kind: string,
  options: object,
  make: (locale: string) => T,
): T {
  const key = `${kind}|${current}|${JSON.stringify(options)}`;
  let value = cache.get(key) as T | undefined;
  if (!value) {
    value = make(current);
    cache.set(key, value);
  }
  return value;
}

export function numberFormat(options: Intl.NumberFormatOptions = {}): Intl.NumberFormat {
  return cached('n', options, (l) => new Intl.NumberFormat(l, options));
}

export function dateFormat(options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  return cached('d', options, (l) => new Intl.DateTimeFormat(l, options));
}

/** `1,234` / `1.234` / `1 234`, by locale. */
export function formatNumber(n: number, options?: Intl.NumberFormatOptions): string {
  return numberFormat(options).format(n);
}

/** A 0..1 share as a percentage: `0.425` → `42.5%` (`42,5 %` in German). */
export function formatPercent(share: number, maximumFractionDigits = 0): string {
  return numberFormat({ style: 'percent', maximumFractionDigits }).format(share);
}

/** A 0..100 value as a percentage with a fixed number of decimals: `81.0` → `81.0%` (`81,0 %` in German). */
export function formatPercentValue(value: number, digits = 0): string {
  return numberFormat({ style: 'percent', minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value / 100);
}

/** A fixed number of decimals in the locale's notation: `81.4` / `81,4`. */
export function formatDecimal(n: number, digits: number): string {
  return numberFormat({ minimumFractionDigits: digits, maximumFractionDigits: digits }).format(n);
}

/** A game of which only the date is known stands at midnight UTC of that date: read it there, or it shows a day early in the west. */
const zone = (ms: number): Intl.DateTimeFormatOptions => (ms % 86_400_000 === 0 ? { timeZone: 'UTC' } : {});

/** `30 Nov` (or `Nov 30`), with the year when it differs from `now`'s. */
export function formatShortDate(ms: number, now = Date.now()): string {
  const year = ms % 86_400_000 === 0 ? new Date(ms).getUTCFullYear() : new Date(ms).getFullYear();
  const sameYear = year === new Date(now).getFullYear();
  return dateFormat({ day: 'numeric', month: 'short', ...(sameYear ? {} : { year: 'numeric' }), ...zone(ms) }).format(ms);
}

/** `30 Nov 2026` (or `Nov 30, 2026`). */
export function formatMediumDate(ms: number): string {
  return dateFormat({ day: 'numeric', month: 'short', year: 'numeric', ...zone(ms) }).format(ms);
}

/** `30 Nov` (or `Nov 30`), never with the year: chart ticks. */
export function formatDayMonth(ms: number): string {
  return dateFormat({ day: 'numeric', month: 'short' }).format(ms);
}

/** A short month name, `Nov`, for chart axes. */
export function formatMonth(ms: number): string {
  return dateFormat({ month: 'short' }).format(ms);
}

/** `30 Nov 2026, 14:05` in the locale's order and clock. */
export function formatDateTime(ms: number): string {
  return dateFormat({ day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' }).format(ms);
}


export const languages = { en: 'English', es: 'Español', de: 'Deutsch' } as const;
export type Language = keyof typeof languages;
export type LanguageChoice = Language | 'auto';
const preferenceKey = 'openply.language';

function readChoice(): LanguageChoice {
  try {
    const saved = localStorage.getItem(preferenceKey);
    if (saved && Object.hasOwn(languages, saved)) return saved as Language;
  } catch { /* Storage may be disabled in the webview. */ }
  return 'auto';
}

let choice = readChoice();
export const languageChoice = (): LanguageChoice => choice;

export function languageFor(tag: string): Language {
  const language = tag.split('-')[0].toLowerCase();
  return Object.hasOwn(languages, language) ? language as Language : 'en';
}

export function documentLanguage(): Language {
  return choice === 'auto' ? languageFor(current) : choice;
}

function emit(): void {
  if (typeof document !== 'undefined') document.documentElement.lang = documentLanguage();
  for (const listener of listeners) listener(current);
}

function notify(): void {
  const target = documentLanguage();
  const pending = languageLoader?.(target);
  if (pending && typeof pending === 'object') {
    void pending.then(() => {
      if (documentLanguage() === target) emit();
    });
    return;
  }
  emit();
}

export function setLanguage(value: string): void {
  const next = Object.hasOwn(languages, value) ? value as Language : 'auto';
  if (choice === next) return;
  choice = next;
  try {
    localStorage.setItem(preferenceKey, choice);
  } catch { /* Keep the choice for this session. */ }
  notify();
}
