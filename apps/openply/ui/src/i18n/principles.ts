import { PRINCIPLE_LABELS, type PrincipleId } from '../data/types';
import { catalogs, documentLanguage, formatNumber, t, tn, type MessageKey } from './index';
import { insightsLabel } from './findings';

/**
 * The eight principles' titles, explanations and advice are written in English by
 * `openply-principles`. Every sentence it can write has a template here (`principleText.*`):
 * a sentence is recognised by its template, its board facts are read out, and the same template
 * is filled in the interface language. Unknown sentences stay as they came.
 * `principles.test.ts` holds the templates against the Rust source.
 */

const PREFIXES = ['principleText.title.', 'principleText.why.', 'principleText.advice.'] as const;

type Reader = { pattern: string; read: (text: string) => string | null };

const escapeRegExp = (text: string): string => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const ROLE_PATTERN = 'pawn|knight|bishop|rook|queen|king';
const SQUARE_PATTERN = '[a-h][1-8]';
const PIECE_ON_PATTERN = `(?:${ROLE_PATTERN}) on ${SQUARE_PATTERN}`;

function translateRole(word: string): string | null {
  switch (word) {
    case 'pawn': return t('principleText.role.pawn');
    case 'knight': return t('principleText.role.knight');
    case 'bishop': return t('principleText.role.bishop');
    case 'rook': return t('principleText.role.rook');
    case 'queen': return t('principleText.role.queen');
    case 'king': return t('principleText.role.king');
    default: return null;
  }
}

function splitAndList(text: string): string[] {
  const idx = text.lastIndexOf(' and ');
  if (idx < 0) return [text];
  const head = text.slice(0, idx).split(', ');
  head.push(text.slice(idx + 5));
  return head;
}

function joinAndList(items: string[]): string {
  if (items.length === 0) return '';
  if (items.length === 1) return items[0]!;
  return t('principleText.joinAnd', { init: items.slice(0, -1).join(', '), last: items.at(-1)! });
}

const integer: Reader = { pattern: '\\d+', read: (text) => formatNumber(Number(text)) };
const identity = (pattern: string): Reader => ({ pattern, read: (text) => text });

function readers(): Record<string, Reader> {
  const role: Reader = { pattern: ROLE_PATTERN, read: translateRole };
  return {
    move: identity('\\d+(?:\\.|\\.\\.\\.)\\s+[^\\s,]+'),
    from: identity(SQUARE_PATTERN),
    to: identity(SQUARE_PATTERN),
    square: identity(SQUARE_PATTERN),
    file: identity('[a-h]'),
    altFile: identity('[a-h]'),
    san: identity('[^\\s),.]+'),
    n: integer,
    after: integer,
    theirs: integer,
    was: integer,
    now: integer,
    before: integer,
    role,
    captured: role,
    kind: {
      pattern: 'open|half-open',
      read: (text) => (text === 'open' ? t('principleText.fileKind.open') : t('principleText.fileKind.halfOpen')),
    },
    points: {
      pattern: '\\d+ points?',
      read: (text) => tn('insightsLabel.count.points', parseInt(text, 10)),
    },
    castling: {
      pattern: 'O-O(?:-O)?(?: or O-O(?:-O)?)?',
      read: (text) => {
        const parts = text.split(' or ');
        return parts.length === 2 ? t('principleText.joinOr', { a: parts[0]!, b: parts[1]! }) : text;
      },
    },
    squares: {
      pattern: `${SQUARE_PATTERN}(?:(?:, | and )${SQUARE_PATTERN})*`,
      read: (text) => joinAndList(splitAndList(text)),
    },
    pieces: {
      pattern: `${PIECE_ON_PATTERN}(?:(?:, | and )${PIECE_ON_PATTERN})*`,
      read: (text) => {
        const items = splitAndList(text).map((entry) => {
          const m = /^(pawn|knight|bishop|rook|queen|king) on ([a-h][1-8])$/.exec(entry);
          if (!m) return null;
          const piece = translateRole(m[1]!);
          return piece ? t('principleText.pieceOn', { role: piece, square: m[2]! }) : null;
        });
        return items.every((x): x is string => x !== null) ? joinAndList(items) : null;
      },
    },
  };
}

type PieceForm = 'a' | 'the' | 'with';

/** Where a template names a piece as an object, the article and case it takes there. */
const PIECE_FORMS: Partial<Record<MessageKey, { role?: PieceForm; captured?: PieceForm }>> = {
  'principleText.why.secondMove': { role: 'the' },
  'principleText.why.pieceLosesRoom': { role: 'the' },
  'principleText.why.captureLosesMaterial': { captured: 'the', role: 'with' },
  'principleText.why.tradingDownBehind': { role: 'the', captured: 'a' },
  'principleText.advice.develop': { role: 'the' },
  'principleText.advice.activity': { role: 'the' },
};

interface Template { key: MessageKey; holes: string[]; pattern: RegExp }
let known: Record<string, Reader> | null = null;
let templates: Template[] = [];

function load(): Record<string, Reader> {
  if (known) return known;
  const all = (known = readers());
  const keys = (Object.keys(catalogs.en) as MessageKey[]).filter((key) =>
    PREFIXES.some((prefix) => key.startsWith(prefix)),
  );
  templates = keys
    .map((key) => {
      const holes: string[] = [];
      const pattern = String(catalogs.en[key])
        .split(/(\{\w+\})/)
        .map((piece) => {
          const hole = /^\{(\w+)\}$/.exec(piece)?.[1];
          if (!hole) return escapeRegExp(piece);
          holes.push(hole);
          return `(${all[hole]!.pattern})`;
        })
        .join('');
      return { key, holes, pattern: new RegExp(`^${pattern}$`) };
    })
    .sort((a, b) => a.holes.length - b.holes.length);
  return all;
}

function fillIn(text: string): string | null {
  const all = load();
  for (const { key, holes, pattern } of templates) {
    const match = pattern.exec(text);
    if (!match) continue;
    const params: Record<string, string> = {};
    let ok = true;
    holes.forEach((hole, i) => {
      const word = match[i + 1]!;
      const form = hole === 'role' || hole === 'captured' ? PIECE_FORMS[key]?.[hole] : undefined;
      const value = form ? t(`pieceForm.${form}.${word as 'pawn'}`) : all[hole]!.read(word);
      if (value === null) ok = false;
      else params[hole] = value;
    });
    if (ok) return t(key, params);
  }
  return null;
}

/** The display name of one of the eight principles in the interface language. */
export function principleName(id: PrincipleId, fallback?: string): string {
  return insightsLabel('principle', id, fallback ?? PRINCIPLE_LABELS[id]);
}

/** The one-sentence rule of one of the eight principles in the interface language. */
export function principleRule(id: PrincipleId, fallback = ''): string {
  return insightsLabel('principleRule', id, fallback);
}

/** A principle violation's title, explanation or advice in the interface language. */
export function principleText(text: string): string {
  if (!text || documentLanguage() === 'en') return text;
  const whole = fillIn(text);
  if (whole !== null) return whole;
  // `with_best` appends " The engine preferred {best}." to advice when a best move is stored.
  const bestMatch = /^(.+) The engine preferred ([^\s.]+)\.$/.exec(text);
  if (bestMatch) {
    const advice = fillIn(bestMatch[1]!);
    if (advice !== null) return t('principleText.withBest', { advice, best: bestMatch[2]! });
  }
  return text;
}
