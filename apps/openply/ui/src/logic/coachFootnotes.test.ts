import { afterEach, describe, expect, it } from 'vitest';
import type { InsightsReport } from '../data/insightsTypes';
import type { GamePrinciples, PlyAnalysis, PlyPosition } from '../data/types';
import { setLanguage } from '../i18n';
import { moveDifficulty } from './difficulty';
import { habitLine } from './personal';
import { thinkFact } from './thinkFacts';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const ply = (over: Partial<PlyAnalysis> = {}) => ({ ply: 8, color: 'b', class: 'blunder', blunder_cause: null, pressure: null, ...over }) as PlyAnalysis;
const position = (...lines: [string, number][]) =>
  ({ fen_before: START, legal_moves: 20, lines: lines.map(([uci, value]) => ({ uci, score: { kind: 'cp', value } })) }) as unknown as PlyPosition;
const report = {
  games_analysed: 40,
  principles: [{ id: 'castle', label: 'Castle early', violations: 9, games: 20, games_with_violations: 6, trend: 'worsening' }],
  trends: {
    causes: [{ cause: 'hung_piece', label: 'Hung a piece', count: 34, share: 0.42 }, { cause: 'other', label: 'Other', count: 47, share: 0.58 }],
    pressure: [
      { pressure: 'comfortable', label: 'Comfortable', moves: 2400, error_rate: 0.07 },
      { pressure: 'low', label: 'Low', moves: 440, error_rate: 0.19 },
      { pressure: 'scramble', label: 'Scramble', moves: 440, error_rate: 0.27 },
    ],
  },
} as unknown as InsightsReport;
const broken = { white: [], black: [{ id: 'castle', violations: [{ principle: 'castle', ply: 8 }] }] } as unknown as GamePrinciples;

/** Every sentence the card adds under the coach's own note. */
function footnotes(): string[] {
  const thinks = (ms: number[]) => ms.map((think_ms, i) => ({ ply: i + 1, color: 'w', class: 'mistake', think_ms }) as PlyAnalysis);
  const game = thinks([9000, 9000, 1000, 9000, 9000, 9000, 9000, 9000, 9000, 9000, 60000, 50000]);
  const difficulty = [
    position(['g1f3', 30], ['e2e4', -150]),
    position(['e2e4', 30], ['d2d4', 25], ['a2a3', -300]),
    position(['e2e4', 30], ['d2d4', 25], ['g1f3', 20]),
  ].map((at) => moveDifficulty(ply({ class: 'good', uci: 'a2a4' }), at)!);
  return [
    ...difficulty.flatMap((d) => [d.label, d.detail]),
    ...[11, 12, 3].map((n) => thinkFact(game, n)!.text),
    habitLine(report, ply({ blunder_cause: 'hung_piece' }), 'b', null)!.text,
    habitLine(report, ply(), 'b', broken)!.text,
    habitLine(report, ply({ pressure: 'low' }), 'b', null)!.text,
    habitLine(report, ply({ pressure: 'scramble' }), 'b', null)!.text,
  ];
}

describe('the footnotes under a coach note', () => {
  afterEach(() => setLanguage('en'));

  it('follow the language of the page and keep their numbers', () => {
    setLanguage('en');
    const english = footnotes();
    const numbers = (text: string) => text.match(/\d+/g)?.sort() ?? [];
    for (const language of ['es', 'de']) {
      setLanguage(language);
      footnotes().forEach((text, i) => {
        expect(text, language).not.toBe(english[i]);
        expect(text, language).not.toMatch(/\{|\}|\b(the|moves?|your|with|of|good|think)\b/i);
        expect(numbers(text), `${language}: ${text}`).toEqual(numbers(english[i]!));
      });
    }
  });
});
