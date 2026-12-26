/**
 * Turning coach text into something a speech synthesiser reads well, and choosing the voice.
 *
 * Synthesisers read chess notation badly: "Nxe5+" comes out as "N x e 5 plus" and "+1.20" with
 * a pause where "point" belongs. The helpers here spell moves and scores the way a person would say
 * them, split long text into sentences (some engines cut an utterance off after ~15 seconds), and
 * rank the platform's voices so the default is a natural-sounding one rather than whatever the
 * system lists first.
 */
import type { MoveClass, ReviewSettings, Span } from '../data/types';
import { documentLanguage, type Language } from '../i18n/locale';
import { speechLocale, type SpeechLanguage } from './speechLanguage';
import { resolveClassTokens } from '../ui/format';

interface Words {
  pieces: Record<string, string>;
  /** Names of the files a to h, where a voice would read the Latin letters as another language. */
  files?: Record<string, string>;
  check: string;
  mate: string;
  long: string;
  short: string;
  takes: string;
  to: string;
  /** Before the square a piece comes from, when the notation names it. */
  from: string;
  promotes: (piece: string) => string;
  plus: string;
  minus: string;
  point: string;
  level: string;
  mateIn: (moves: number) => string;
  matedIn: (moves: number) => string;
}

/** How each language says moves and scores. In a language without an entry they are read as written. */
const WORDS: Record<Language, Words> & Partial<Record<SpeechLanguage, Words>> = {
  en: {
    pieces: { K: 'king', Q: 'queen', R: 'rook', B: 'bishop', N: 'knight' },
    check: 'check', mate: 'checkmate', long: 'castles queenside', short: 'castles kingside',
    takes: 'takes', to: 'to', from: '', promotes: (piece) => ` promotes to ${piece}`,
    plus: 'plus', minus: 'minus', point: 'point', level: 'level',
    mateIn: (n) => `mate in ${n}`, matedIn: (n) => `mated in ${n}`,
  },
  es: {
    pieces: { K: 'rey', Q: 'dama', R: 'torre', B: 'alfil', N: 'caballo' },
    check: 'jaque', mate: 'jaque mate', long: 'enroque largo', short: 'enroque corto',
    takes: 'captura en', to: 'a', from: 'de ', promotes: (piece) => `, promoción a ${piece}`,
    plus: 'más', minus: 'menos', point: 'coma', level: 'igualdad',
    mateIn: (n) => `mate en ${n}`, matedIn: (n) => `mate en ${n} para el otro bando`,
  },
  de: {
    pieces: { K: 'König', Q: 'Dame', R: 'Turm', B: 'Läufer', N: 'Springer' },
    check: 'Schach', mate: 'Schachmatt', long: 'lange Rochade', short: 'kurze Rochade',
    takes: 'schlägt', to: 'nach', from: 'von ', promotes: (piece) => `, Umwandlung in ${piece}`,
    plus: 'plus', minus: 'minus', point: 'Komma', level: 'ausgeglichen',
    mateIn: (n) => `Matt in ${n}`, matedIn: (n) => `Matt in ${n} für die andere Seite`,
  },
  fr: {
    pieces: { K: 'roi', Q: 'dame', R: 'tour', B: 'fou', N: 'cavalier' },
    check: 'échec', mate: 'échec et mat', long: 'grand roque', short: 'petit roque',
    takes: 'prend en', to: 'en', from: 'de ', promotes: (piece) => `, promotion en ${piece}`,
    plus: 'plus', minus: 'moins', point: 'virgule', level: 'égalité',
    mateIn: (n) => `mat en ${n}`, matedIn: (n) => `mat en ${n} pour l'autre camp`,
  },
  it: {
    pieces: { K: 're', Q: 'donna', R: 'torre', B: 'alfiere', N: 'cavallo' },
    check: 'scacco', mate: 'scacco matto', long: 'arrocco lungo', short: 'arrocco corto',
    takes: 'prende in', to: 'in', from: 'da ', promotes: (piece) => `, promozione a ${piece}`,
    plus: 'più', minus: 'meno', point: 'virgola', level: 'parità',
    mateIn: (n) => `matto in ${n}`, matedIn: (n) => `matto in ${n} per l'altra parte`,
  },
  pt: {
    pieces: { K: 'rei', Q: 'dama', R: 'torre', B: 'bispo', N: 'cavalo' },
    check: 'xeque', mate: 'xeque-mate', long: 'roque grande', short: 'roque pequeno',
    takes: 'captura em', to: 'para', from: 'de ', promotes: (piece) => `, promoção a ${piece}`,
    plus: 'mais', minus: 'menos', point: 'vírgula', level: 'igualdade',
    mateIn: (n) => `mate em ${n}`, matedIn: (n) => `mate em ${n} para o outro lado`,
  },
  nl: {
    pieces: { K: 'koning', Q: 'dame', R: 'toren', B: 'loper', N: 'paard' },
    check: 'schaak', mate: 'schaakmat', long: 'lange rokade', short: 'korte rokade',
    takes: 'slaat', to: 'naar', from: 'van ', promotes: (piece) => `, promotie tot ${piece}`,
    plus: 'plus', minus: 'min', point: 'komma', level: 'gelijk',
    mateIn: (n) => `mat in ${n}`, matedIn: (n) => `mat in ${n} voor de andere kant`,
  },
  pl: {
    pieces: { K: 'król', Q: 'hetman', R: 'wieża', B: 'goniec', N: 'skoczek' },
    check: 'szach', mate: 'mat', long: 'długa roszada', short: 'krótka roszada',
    takes: 'bije na', to: 'na', from: 'z ', promotes: (piece) => `, promocja: ${piece}`,
    plus: 'plus', minus: 'minus', point: 'przecinek', level: 'równowaga',
    mateIn: (n) => `mat w ${n}`, matedIn: (n) => `mat w ${n} dla drugiej strony`,
  },
  ru: {
    pieces: { K: 'король', Q: 'ферзь', R: 'ладья', B: 'слон', N: 'конь' },
    files: { a: 'а', b: 'бэ ', c: 'цэ ', d: 'дэ ', e: 'е', f: 'эф ', g: 'жэ ', h: 'аш ' },
    check: 'шах', mate: 'мат', long: 'длинная рокировка', short: 'короткая рокировка',
    takes: 'берёт на', to: 'на', from: 'с ', promotes: (piece) => `, превращение: ${piece}`,
    plus: 'плюс', minus: 'минус', point: 'запятая', level: 'равенство',
    mateIn: (n) => `мат в ${n}`, matedIn: (n) => `мат в ${n} для другой стороны`,
  },
  uk: {
    pieces: { K: 'король', Q: 'ферзь', R: 'тура', B: 'слон', N: 'кінь' },
    files: { a: 'а', b: 'бе ', c: 'це ', d: 'де ', e: 'е', f: 'еф ', g: 'же ', h: 'аш ' },
    check: 'шах', mate: 'мат', long: 'довга рокіровка', short: 'коротка рокіровка',
    takes: 'бере на', to: 'на', from: 'з ', promotes: (piece) => `, перетворення: ${piece}`,
    plus: 'плюс', minus: 'мінус', point: 'кома', level: 'рівність',
    mateIn: (n) => `мат у ${n}`, matedIn: (n) => `мат у ${n} для іншої сторони`,
  },
};

const SAN_MOVE = /([KQRBN])?([a-h])?([1-8])?(x)?([a-h][1-8])(?:=?([QRBN]))?/;
const SAN_MOVE_EXACT = new RegExp(`^${SAN_MOVE.source}$`);
// Coach templates can embed an engine line as plain text. Match whole moves and keep the prose punctuation.
const SAN_IN_TEXT = new RegExp(
  String.raw`(^|[^\w-])((?:O-O(?:-O)?|0-0(?:-0)?|${SAN_MOVE.source})[+#]?)(?![\w+#-])`,
  'g',
);

/** "Nxe5+" -> "knight takes e5, check"; "O-O" -> "castles kingside"; "e8=Q#" -> "e8 promotes to queen, checkmate". */
export function sanToSpeech(san: string, language: SpeechLanguage = documentLanguage()): string {
  const say = WORDS[language];
  if (!say) return san;
  const square = (at: string) => at.replace(/[a-h]/, (file) => say.files?.[file] ?? file).trim();
  let s = san.trim().replace(/[!?]+$/, '');
  let suffix = '';
  if (s.endsWith('#')) {
    suffix = `, ${say.mate}`;
    s = s.slice(0, -1);
  } else if (s.endsWith('+')) {
    suffix = `, ${say.check}`;
    s = s.slice(0, -1);
  }
  if (/^(O-O-O|0-0-0)$/.test(s)) return `${say.long}${suffix}`;
  if (/^(O-O|0-0)$/.test(s)) return `${say.short}${suffix}`;

  const m = SAN_MOVE_EXACT.exec(s);
  if (!m) return `${san}`;
  const [, piece, fromFile, fromRank, capture, to, promo] = m;
  const words: string[] = [];
  if (piece) words.push(say.pieces[piece] as string);
  const from = `${fromFile ?? ''}${fromRank ?? ''}`;
  if (from) words.push(`${piece ? say.from : ''}${square(from)}`);
  if (capture) words.push(say.takes);
  else if (piece && from) words.push(say.to);
  words.push(square(to as string));
  return `${words.join(' ')}${promo ? say.promotes(say.pieces[promo]!) : ''}${suffix}`;
}

/** "+1.20" -> "plus 1 point 2"; "−0.50" -> "minus 0 point 5"; "#3" / "M3" -> "mate in 3"; "#-2" -> "mated in 2". */
export function evalToSpeech(text: string, language: SpeechLanguage = documentLanguage()): string {
  const say = WORDS[language];
  if (!say) return text;
  const t = text.trim().replace(/−/g, '-');
  const mate = /^[+-]?(?:#|M)(-)?(\d+)$/i.exec(t) ?? /^(-)(?:#|M)(\d+)$/i.exec(t);
  if (mate) {
    const n = Number(mate[2]);
    const against = mate[1] === '-' || t.startsWith('-');
    return against ? say.matedIn(n) : say.mateIn(n);
  }
  const num = /^([+-])?(\d+)(?:\.(\d+))?$/.exec(t);
  if (num) {
    const whole = num[2]!.replace(/^0+(?=\d)/, '');
    const fraction = (num[3] ?? '').replace(/0+$/, '');
    if (whole === '0' && !fraction) return say.level;
    const sign = num[1] === '-' ? say.minus : say.plus;
    return fraction ? `${sign} ${whole} ${say.point} ${[...fraction].join(' ')}` : `${sign} ${whole}`;
  }
  return text.replace(/−/g, `${say.minus} `);
}

const MOVE_NUMBER = new RegExp(String.raw`(^|[^\w.])(\d{1,3})\s?(?:\.{1,3}|…)\s*(?=(?:O-O|0-0|${SAN_MOVE.source})(?![a-z]))`, 'g');
const EVAL_IN_TEXT = /(^|[\s(])([+\-−]\d{1,3}[.,]\d{1,2}|[+\-−]?(?:#|M)-?\d{1,3})(?![\w.,]*\d)/g;

/** Text copied off the page, for the voice: moves and scores spelled out, each line a sentence. */
export function proseToSpeech(text: string, language: SpeechLanguage = documentLanguage()): string {
  const lines = text.split(/\s*\n\s*/).map((line) => line
    .replace(EVAL_IN_TEXT, (_, before: string, score: string) => before + evalToSpeech(score.replace(',', '.'), language))
    // "2...Nc6" would end a sentence after the number.
    .replace(MOVE_NUMBER, '$1$2 ')
    .replace(SAN_IN_TEXT, (_, before: string, san: string) => before + sanToSpeech(san, language))
    .replace(/−/g, WORDS[language] ? `${WORDS[language].minus} ` : '-')
    .replace(/\s*·\s*/g, ', ')
    .replace(/\s+/g, ' ')
    .trim());
  return lines.filter(Boolean).map((line) => (/[.!?:;,…。！？؟।]["')\]»“”]*$/.test(line) ? line : `${line}.`)).join(' ');
}

/** Coach spans as text for the voice: class tokens resolved, moves and scores spelled out. */
export function spansToSpeech(spans: Span[], cls: MoveClass, settings: Pick<ReviewSettings, 'class_labels'>): string {
  return spans
    .map((s) => {
      switch (s.kind) {
        case 'text': {
          const text = s.text.replace(SAN_IN_TEXT, (_, prefix: string, san: string) => prefix + sanToSpeech(san));
          return resolveClassTokens(text, cls, settings).replace(/−/g, `${WORDS[documentLanguage()].minus} `).replace(/\s*·\s*/g, ': ');
        }
        case 'move':
          return sanToSpeech(s.san);
        case 'eval':
          return evalToSpeech(s.text);
        case 'square':
          return s.text;
      }
    })
    .join('')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Join the parts of a card into one paragraph, one sentence per part. */
export function joinSentences(parts: string[]): string {
  return parts
    .map((p) => p.trim())
    .filter(Boolean)
    .map((p) => (/[.!?]$/.test(p) ? p : `${p}.`))
    // Capitalise sentences, but not a square ("e4 is book" must not become "E4").
    .map((p) => (/^[a-h][1-8]/.test(p) ? p : p.charAt(0).toUpperCase() + p.slice(1)))
    .join(' ');
}

/**
 * Split text into utterances of at most `max` characters, on sentence ends where possible. Chrome
 * and WebView2 stop speaking a single long utterance after about fifteen seconds.
 */
export function chunkForSpeech(text: string, max = 220): string[] {
  const sentences = text.match(/[^.!?。！？؟।]+(?:[.!?。！？؟।]+|$)/g)?.map((s) => s.trim()).filter(Boolean) ?? [];
  const out: string[] = [];
  let cur = '';
  const push = (s: string) => {
    if (s) out.push(s);
  };
  for (const sentence of sentences) {
    if (sentence.length > max) {
      push(cur);
      cur = '';
      // A very long sentence: break on commas, then on spaces.
      let rest = sentence;
      while (rest.length > max) {
        const cut = Math.max(rest.lastIndexOf(', ', max), rest.lastIndexOf(' ', max));
        const at = cut > max / 3 ? cut + 1 : max;
        push(rest.slice(0, at).trim());
        rest = rest.slice(at).trim();
      }
      cur = rest;
      continue;
    }
    if (cur && cur.length + 1 + sentence.length > max) {
      push(cur);
      cur = sentence;
    } else {
      cur = cur ? `${cur} ${sentence}` : sentence;
    }
  }
  push(cur);
  return out;
}

/* ---------------------------------------------------------------- voices */

/** The parts of `SpeechSynthesisVoice` the ranking reads; plain objects in tests. */
export interface VoiceLike {
  name: string;
  lang: string;
  localService: boolean;
  default: boolean;
  voiceURI?: string;
}

/** What the settings' voice section needs to know about the platform's speech synthesis. */
export interface VoiceMenu {
  supported: boolean;
  /** The language that is read aloud: the page's. English when it is not given. */
  language?: SpeechLanguage;
  /** The voices of that language, best first (see `rankVoices`). */
  voices: VoiceLike[];
  /** The voice "Automatic" resolves to right now. */
  auto: VoiceLike | null;
}

export type VoiceQuality = 'natural' | 'enhanced' | 'standard' | 'basic';

const NATURAL = /\b(natural|neural|online|wavenet|journey|studio|polyglot)\b/i;
const ENHANCED = /\b(premium|enhanced|siri)\b|\bgoogle\b/i;
// eSpeak and macOS's novelty voices are the ones people mean by "robotic".
const BASIC = /espeak|mbrola|\bcompact\b|albert|bad news|bahh|bells|boing|bubbles|cellos|deranged|good news|hysterical|jester|organ|superstar|trinoids|whisper|wobble|zarvox|fred|junior|ralph|kathy|princess|pipe organ/i;

export function voiceQuality(v: VoiceLike): VoiceQuality {
  if (BASIC.test(v.name)) return 'basic';
  if (NATURAL.test(v.name)) return 'natural';
  if (ENHANCED.test(v.name)) return 'enhanced';
  return 'standard';
}

const QUALITY_SCORE: Record<VoiceQuality, number> = { natural: 300, enhanced: 200, standard: 100, basic: 0 };

/** How well a voice's language matches the reader's: exact locale, same language, or neither. */
function langScore(voiceLang: string, wanted: string): number {
  const v = voiceLang.toLowerCase().replace('_', '-');
  const w = wanted.toLowerCase().replace('_', '-');
  if (v === w) return 2;
  if (v.split('-')[0] === w.split('-')[0]) return 1;
  return 0;
}

/**
 * Voices in the order to offer them: the reader's own variant of the coach's `language` first, then
 * by quality, the system default breaking ties. Voices of other languages are dropped: they would
 * read the text with a foreign accent, or not make sense at all.
 */
export function rankVoices<V extends VoiceLike>(voices: readonly V[], preferredLang = 'en-US', language: SpeechLanguage = 'en'): V[] {
  const wanted = langScore(preferredLang, language) ? preferredLang : speechLocale(language);
  return voices
    .filter((v) => langScore(v.lang, language) > 0)
    .map((v, i) => ({ v, i, score: langScore(v.lang, wanted) * 1000 + QUALITY_SCORE[voiceQuality(v)] + (v.default ? 10 : 0) + (v.localService ? 1 : 0) }))
    .sort((a, b) => b.score - a.score || a.i - b.i)
    .map((x) => x.v);
}

/** The voice to speak with: the saved one when it exists and knows the language, otherwise the best ranked. */
export function pickVoice<V extends VoiceLike>(voices: readonly V[], name: string | null | undefined, preferredLang?: string, language: SpeechLanguage = 'en'): V | null {
  if (name) {
    const saved = voices.find((v) => v.name === name);
    if (saved && langScore(saved.lang, language)) return saved;
  }
  return rankVoices(voices, preferredLang, language)[0] ?? null;
}

export const QUALITY_LABEL: Record<VoiceQuality, string> = {
  natural: 'Natural',
  enhanced: 'Enhanced',
  standard: 'Standard',
  basic: 'Basic',
};

export const RATE_RANGE = { min: 0.6, max: 1.6, step: 0.05 } as const;
export const PITCH_RANGE = { min: 0.7, max: 1.3, step: 0.05 } as const;

export function clampRate(n: number): number {
  return Number.isFinite(n) ? Math.min(RATE_RANGE.max, Math.max(RATE_RANGE.min, n)) : 1;
}

export function clampPitch(n: number): number {
  return Number.isFinite(n) ? Math.min(PITCH_RANGE.max, Math.max(PITCH_RANGE.min, n)) : 1;
}
