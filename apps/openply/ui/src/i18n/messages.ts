import { documentLanguage, formatNumber, type Language } from './locale';
import { en } from './en';
import { es } from './es';
import { de } from './de';

export { en };
export { languageFor } from './locale';

type Plural = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };
export type Message = string | Plural;
export type MessageKey = keyof typeof en;
export type Catalog = Partial<Record<MessageKey, Message>>;

export const catalogs = { en, es, de } satisfies Record<Language, Required<Catalog>>;
const overrides = new Map<string, Catalog>();

/** Runtime overrides may be partial. Pass undefined to restore the bundled catalog. */
export function registerCatalog(language: string, catalog?: Catalog): void {
  if (catalog) overrides.set(language, catalog);
  else overrides.delete(language);
}

function lookup(key: MessageKey): Message {
  const language = documentLanguage();
  return (overrides.get(language) ?? catalogs[language])[key] ?? en[key];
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
  return fill(message[new Intl.PluralRules(documentLanguage()).select(count)] ?? message.other, params);
}

/** The text of a key built from an id in the archive, or null when the catalogs do not know that id. */
export function tKnown(key: string): string | null {
  return Object.hasOwn(en, key) ? t(key as MessageKey) : null;
}

/** `t` for counted messages: `tn('count.games', 3)` → `3 games`. */
export function tn(key: MessageKey, count: number, params: Record<string, string | number> = {}): string {
  return t(key, { ...params, count });
}
