import { documentLanguage, formatNumber, registerLanguageLoader, type Language } from './locale';
import { en } from './en';

export { en };
export { languageFor } from './locale';

type Plural = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };
export type Message = string | Plural;
export type MessageKey = keyof typeof en;
export type Catalog = Partial<Record<MessageKey, Message>>;

export const catalogs = { en } as Record<Language, Required<Catalog>>;
const overrides = new Map<string, Catalog>();
const pluralRules = new Map<Language, Intl.PluralRules>();
const pendingLoads = new Map<Language, Promise<boolean>>();

const loaders: Partial<Record<Language, () => Promise<Required<Catalog>>>> = {
  es: () => import('./es').then((m) => m.es),
  de: () => import('./de').then((m) => m.de),
};

/** Ensure the local catalog chunk for `language` is loaded into memory. Never rejects: true if newly loaded. */
export function loadLanguage(language: Language = documentLanguage()): Promise<boolean> {
  if (catalogs[language]) return Promise.resolve(false);
  const existing = pendingLoads.get(language);
  if (existing) return existing;
  const loader = loaders[language];
  if (!loader) return Promise.resolve(false);
  const task = loader()
    .then((catalog) => {
      catalogs[language] = catalog;
      return true;
    })
    // English stands in for a catalog that cannot be read; the next switch tries again.
    .catch((error: unknown) => {
      console.error(`Could not load the "${language}" texts`, error);
      return false;
    })
    .finally(() => {
      pendingLoads.delete(language);
    });
  pendingLoads.set(language, task);
  return task;
}

/** Load every bundled language catalog (used by tests that inspect all catalogs synchronously). */
export async function loadAllLanguages(): Promise<void> {
  await Promise.all((Object.keys(loaders) as Language[]).map((lang) => loadLanguage(lang)));
}

registerLanguageLoader((lang) => (catalogs[lang] ? false : loadLanguage(lang)));

/** Runtime overrides may be partial. Pass undefined to restore the bundled catalog. */
export function registerCatalog(language: string, catalog?: Catalog): void {
  if (catalog) overrides.set(language, catalog);
  else overrides.delete(language);
}

function lookup(key: MessageKey): Message {
  const language = documentLanguage();
  return (overrides.get(language) ?? catalogs[language])?.[key] ?? en[key];
}

function fill(template: string, params: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    if (value === undefined) return match;
    return typeof value === 'number' ? formatNumber(value) : value;
  });
}

function pluralRule(language: Language): Intl.PluralRules {
  let rules = pluralRules.get(language);
  if (!rules) {
    rules = new Intl.PluralRules(language);
    pluralRules.set(language, rules);
  }
  return rules;
}

/** One interface string, with `{name}` placeholders filled. Numbers are formatted for the locale. */
export function t(key: MessageKey, params: Record<string, string | number> = {}): string {
  const message = lookup(key);
  if (typeof message === 'string') return fill(message, params);
  const count = typeof params['count'] === 'number' ? params['count'] : 0;
  return fill(message[pluralRule(documentLanguage()).select(count)] ?? message.other, params);
}

/** The text of a key built from an id in the archive, or null when the catalogs do not know that id. */
export function tKnown(key: string): string | null {
  return Object.hasOwn(en, key) ? t(key as MessageKey) : null;
}

/** `t` for counted messages: `tn('count.games', 3)` → `3 games`. */
export function tn(key: MessageKey, count: number, params: Record<string, string | number> = {}): string {
  return t(key, { ...params, count });
}
