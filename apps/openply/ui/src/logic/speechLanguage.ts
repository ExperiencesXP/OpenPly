/**
 * The languages text can be read aloud in: more than the interface has, because a description can
 * be translated into any language and downloadable voices speak several.
 *
 * Each has its own name, which is also what the translation setting suggests, the locale its
 * system voices are matched to first, and a sample sentence for the settings' Test button.
 */
import type { Language } from '../i18n/locale';

interface Spoken {
  name: string;
  locale: string;
  sample: string;
  /** English and other names a person might type for it. */
  also: readonly string[];
}

const SPOKEN = {
  en: {
    name: 'English', locale: 'en-US', also: ['inglés', 'englisch'],
    sample: 'Knight takes e5 is a blunder. It leaves the queen on d8 undefended, and after bishop takes f7, check, Black loses the queen.',
  },
  es: {
    name: 'Español', locale: 'es-ES', also: ['spanish', 'spanisch', 'castellano'],
    sample: 'Caballo captura en e5: error grave. Deja sin defensa la dama de d8 y, después de alfil captura en f7, jaque, las negras pierden la dama.',
  },
  de: {
    name: 'Deutsch', locale: 'de-DE', also: ['german', 'alemán'],
    sample: 'Springer schlägt e5: grober Fehler. Die Dame auf d8 bleibt ungedeckt, und nach Läufer schlägt f7, Schach, verliert Schwarz die Dame.',
  },
  fr: {
    name: 'Français', locale: 'fr-FR', also: ['french', 'francés', 'französisch'],
    sample: 'Cavalier prend en e5 est une gaffe. La dame en d8 reste sans défense et, après fou prend en f7, échec, les noirs perdent la dame.',
  },
  it: {
    name: 'Italiano', locale: 'it-IT', also: ['italian', 'italienisch'],
    sample: 'Cavallo prende in e5 è un grave errore. La donna in d8 resta indifesa e, dopo alfiere prende in f7, scacco, il nero perde la donna.',
  },
  pt: {
    name: 'Português', locale: 'pt-BR', also: ['portuguese', 'portugués', 'portugiesisch'],
    sample: 'Cavalo captura em e5 é um erro grave. A dama em d8 fica sem defesa e, depois de bispo captura em f7, xeque, as pretas perdem a dama.',
  },
  nl: {
    name: 'Nederlands', locale: 'nl-NL', also: ['dutch', 'neerlandés', 'holandés', 'niederländisch'],
    sample: 'Paard slaat e5 is een blunder. De dame op d8 blijft ongedekt en na loper slaat f7, schaak, verliest zwart de dame.',
  },
  pl: {
    name: 'Polski', locale: 'pl-PL', also: ['polish', 'polaco', 'polnisch'],
    sample: 'Skoczek bije na e5 to poważny błąd. Hetman na d8 zostaje bez obrony i po goniec bije na f7, szach, czarne tracą hetmana.',
  },
  ru: {
    name: 'Русский', locale: 'ru-RU', also: ['russian', 'ruso', 'russisch'],
    sample: 'Конь берёт на е5 — грубая ошибка. Ферзь на дэ 8 остаётся без защиты, и после слон берёт на эф 7, шах, чёрные теряют ферзя.',
  },
  uk: {
    name: 'Українська', locale: 'uk-UA', also: ['ukrainian', 'ucraniano', 'ukrainisch'],
    sample: 'Кінь бере на е5 — груба помилка. Ферзь на де 8 залишається без захисту, і після слон бере на еф 7, шах, чорні втрачають ферзя.',
  },
  tr: {
    name: 'Türkçe', locale: 'tr-TR', also: ['turkish', 'turco', 'türkisch'],
    sample: 'Bu hamle büyük bir hata. Vezir savunmasız kalıyor ve siyah veziri kaybediyor.',
  },
  ar: {
    name: 'العربية', locale: 'ar-SA', also: ['arabic', 'árabe', 'arabisch'],
    sample: 'هذه النقلة خطأ كبير. يبقى الوزير بلا دفاع ويخسره الأسود.',
  },
  hi: {
    name: 'हिन्दी', locale: 'hi-IN', also: ['hindi', 'हिंदी'],
    sample: 'यह चाल एक बड़ी गलती है। वज़ीर बिना बचाव के रह जाता है और काला उसे खो देता है।',
  },
  zh: {
    name: '中文', locale: 'zh-CN', also: ['chinese', 'chino', 'chinesisch', 'mandarin', '简体中文', '繁體中文'],
    sample: '这步棋是严重的失误。后失去了保护，黑方会丢掉后。',
  },
  ja: {
    name: '日本語', locale: 'ja-JP', also: ['japanese', 'japonés', 'japanisch'],
    sample: 'この手は大きなミスです。クイーンが守られておらず、黒はクイーンを失います。',
  },
  ko: {
    name: '한국어', locale: 'ko-KR', also: ['korean', 'coreano', 'koreanisch'],
    sample: '이 수는 큰 실수입니다. 퀸이 보호받지 못해 흑이 퀸을 잃습니다.',
  },
} as const satisfies Record<string, Spoken> & Record<Language, Spoken>;

export type SpeechLanguage = keyof typeof SPOKEN;

export const SPEECH_LANGUAGES = Object.keys(SPOKEN) as SpeechLanguage[];

export const speechLanguageName = (language: SpeechLanguage): string => SPOKEN[language].name;
export const speechLocale = (language: SpeechLanguage): string => SPOKEN[language].locale;
export const speechSample = (language: SpeechLanguage): string => SPOKEN[language].sample;

/** The language of a tag such as `de-AT`, or null when none of the voices could speak it. */
export function speechLanguage(tag: string | null | undefined): SpeechLanguage | null {
  const code = tag?.toLowerCase().split(/[-_]/)[0] ?? '';
  return Object.hasOwn(SPOKEN, code) ? code as SpeechLanguage : null;
}

/** The language a person typed the name of: "Français", "french" or "Portuguese (Brazil)". */
export function speechLanguageNamed(typed: string): SpeechLanguage | null {
  const plain = (s: string) => s.normalize('NFKC').toLowerCase().replace(/\s*[(,].*$/, '').trim();
  const name = plain(typed);
  return SPEECH_LANGUAGES.find((code) => plain(SPOKEN[code].name) === name || (SPOKEN[code].also as readonly string[]).includes(name)) ?? null;
}
