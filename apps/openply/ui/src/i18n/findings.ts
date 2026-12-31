import { catalogs, documentLanguage, formatDecimal, formatNumber, formatPercent, t, tKnown, tn, type MessageKey } from './index';
import { causeOf, causeLabel } from '../logic/blunderCauses';

/**
 * The findings in Insights are written in English by openply-insights. Every sentence it can write
 * has a template here (`insightsFinding.*`), word for word: a sentence is recognised by its template,
 * its figures are read out, and the same template is filled in the interface language. A sentence no
 * template fits stays as it came. `findings.test.ts` holds the templates against the Rust source.
 */

const FINDING = 'insightsFinding.';

type Reader = { pattern: string; read: (text: string) => string | null };

/** A label of openply-insights in the interface language, by its id; `fallback` for an unknown id. */
export function insightsLabel(group: string, id: string, fallback: string): string {
  return tKnown(`insightsLabel.${group}.${id}`) ?? fallback;
}

/** `+3 pawns ahead`, `-5 pawns behind`. */
export function ladderLabel(pawns: number): string {
  return pawns > 0 ? t('insightsLabel.ladder.ahead', { n: pawns }) : t('insightsLabel.ladder.behind', { n: pawns });
}

/** The unit of a finding's sample (`games`, `losses`), counted. */
export function insightsUnit(unit: string, count: number): string {
  return tKnown(`insightsLabel.unit.${unit}`) === null ? unit : tn(`insightsLabel.unit.${unit}` as MessageKey, count);
}

const escapeRegExp = (text: string): string => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const wordReaders = new Map<string, Reader>();

/** The words of one group (`colour`, `speed`), recognised in English and written in the interface language. */
function words(group: string): Reader {
  const cached = wordReaders.get(group);
  if (cached) return cached;
  const prefix = `insightsLabel.${group}.`;
  const keys = (Object.keys(catalogs.en) as MessageKey[]).filter((key) => key.startsWith(prefix));
  const byText = new Map(keys.map((key) => [String(catalogs.en[key]).toLowerCase(), key]));
  const reader: Reader = {
    pattern: `(?:${[...byText.keys()].sort((a, b) => b.length - a.length).map(escapeRegExp).join('|')})`,
    read: (text) => {
      const key = byText.get(text.toLowerCase());
      return key ? t(key) : null;
    },
  };
  wordReaders.set(group, reader);
  return reader;
}

/** Where games were played (`Lichess`, `over the board`). */
export function platformLabel(label: string): string {
  return words('platform').read(label) ?? label;
}

const integer: Reader = { pattern: '-?\\d+', read: (text) => formatNumber(Number(text)) };
const decimal: Reader = { pattern: '-?\\d+(?:\\.\\d+)?', read: (text) => formatDecimal(Number(text), text.split('.')[1]?.length ?? 0) };
const percent: Reader = { pattern: '\\d+%', read: (text) => formatPercent(parseInt(text, 10) / 100) };
const counted = (one: string, many: string, key: MessageKey): Reader => ({
  pattern: `\\d+ (?:${one}|${many})`,
  read: (text) => tn(key, parseInt(text, 10)),
});
const wins = counted('win', 'wins', 'insightsLabel.count.wins');
const draws = counted('draw', 'draws', 'insightsLabel.count.draws');
const losses = counted('loss', 'losses', 'insightsLabel.count.losses');

function readers(): Record<string, Reader> {
  const colour = words('colour');
  const speed = words('speed');
  const platform = words('platform');
  const span = words('hourSpan');
  const phrase = ([
    ['phrase.colour', 'as', 'colour', colour],
    ['phrase.speed', 'in', 'speed', speed],
    ['phrase.platform', 'on', 'platform', platform],
  ] as const);
  return {
    n: integer, moves: integer, part: integer, days: integer, from: integer, to: integer,
    number: decimal, latest: decimal,
    pct: percent, base: percent, share: percent,
    points: counted('point', 'points', 'insightsLabel.count.points'),
    blunders: counted('blunder', 'blunders', 'insightsLabel.count.blunders'),
    games: counted('game', 'games', 'insightsLabel.count.gamesFrom'),
    accuracy: {
      pattern: '\\d+\\.\\d accuracy points?',
      read: (text) => tn('insightsLabel.count.accuracy', parseFloat(text), { value: formatDecimal(parseFloat(text), 1) }),
    },
    record: {
      pattern: `${wins.pattern}, ${draws.pattern}, ${losses.pattern}`,
      read: (text) => {
        const [w = '', d = '', l = ''] = text.split(', ');
        return [wins.read(w), draws.read(d), losses.read(l)].join(', ');
      },
    },
    name: { pattern: '.+?', read: (text) => text },
    cause: {
      pattern: '.+?',
      read: (text) => {
        const cause = causeOf(text);
        return cause && causeLabel(cause);
      },
    },
    colour, speed, platform, hour: words('hour'), phase: words('phase'),
    phrase: {
      pattern: `(?:${phrase.map(([, word, , reader]) => `${word} ${reader.pattern}`).join('|')}|${span.pattern})`,
      read: (text) => {
        for (const [key, word, hole, reader] of phrase) {
          const value = text.startsWith(`${word} `) ? reader.read(text.slice(word.length + 1)) : null;
          if (value !== null) return t(`insightsLabel.${key}`, { [hole]: value });
        }
        return span.read(text);
      },
    },
  };
}

interface Template { key: MessageKey; holes: string[]; pattern: RegExp }
let known: Record<string, Reader> | null = null;
let templates: Template[] = [];

function load(): Record<string, Reader> {
  if (known) return known;
  const all = known = readers();
  const keys = (Object.keys(catalogs.en) as MessageKey[]).filter((key) => key.startsWith(FINDING));
  templates = keys.map((key) => {
    const holes: string[] = [];
    const pattern = String(catalogs.en[key]).split(/(\{\w+\})/).map((piece) => {
      const hole = /^\{(\w+)\}$/.exec(piece)?.[1];
      if (!hole) return escapeRegExp(piece);
      holes.push(hole);
      return `(${all[hole]!.pattern})`;
    }).join('');
    return { key, holes, pattern: new RegExp(`^${pattern}$`, 'i') };
  // The least open template first: `{cause} drives your blunders` would take more than its own.
  }).sort((a, b) => a.holes.length - b.holes.length);
  return all;
}

function fillIn(text: string): string | null {
  const all = load();
  for (const { key, holes, pattern } of templates) {
    const match = pattern.exec(text);
    if (!match) continue;
    const params: Record<string, string> = {};
    let read = true;
    holes.forEach((hole, i) => {
      const value = all[hole]!.read(match[i + 1]!);
      if (value === null) read = false;
      else params[hole] = value;
    });
    if (read) return t(key, params);
  }
  return null;
}

/** A finding's title, body or advice in the interface language. */
export function findingText(text: string): string {
  if (!text || documentLanguage() === 'en') return text;
  const whole = fillIn(text);
  if (whole !== null) return whole;
  // Lost on time from a level position: a second sentence that is only there when it applies.
  const cut = text.indexOf(' In ', 1);
  const first = cut > 0 ? fillIn(text.slice(0, cut)) : null;
  const rest = cut > 0 ? fillIn(text.slice(cut)) : null;
  return first !== null && rest !== null ? first + rest : text;
}
