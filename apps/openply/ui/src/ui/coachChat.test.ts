import { describe, expect, it } from 'vitest';
import type { ReplySegment } from '../data/appTypes';
import { messageHtml, segmentHtml, settingsLinkHtml, skillsHtml } from './coachChat';

const FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const engine: ReplySegment = { kind: 'move', text: '[[e4]]', check: 'engine', san: 'e4', uci: 'e2e4', fen: FEN, line: ['e2e4', 'e7e5'], line_san: ['e4', 'e5'] };
const legal: ReplySegment = { kind: 'move', text: 'a3', check: 'legal', san: 'a3', uci: 'a2a3', fen: FEN, line: [], line_san: [] };
const illegal: ReplySegment = { kind: 'move', text: '[[Qxf7#]]', check: 'illegal', san: null, uci: null, fen: null, line: [], line_san: [] };

describe('Ask Coach rendering', () => {
  it('makes only engine-verified moves clickable', () => {
    expect(segmentHtml(engine, 1, 0, true)).toContain('data-cc-play="0:1"');
    expect(segmentHtml(engine, 1, 0, false)).not.toContain('data-cc-play');
    expect(segmentHtml(legal, 2, 0, true)).not.toContain('data-cc-play');
    expect(segmentHtml(legal, 2, 0, true)).toContain('is-legal');
  });

  it('strikes out illegal moves and warns', () => {
    const html = messageHtml({ role: 'assistant', text: 'x', segments: [{ kind: 'text', text: 'Try ' }, illegal], illegal: ['Qxf7#'] }, 0, true);
    expect(html).toContain('<s>[[Qxf7#]]</s>');
    expect(html).toContain('not a legal move');
    // The same check also fails a legal move with a false + or #.
    expect(html.match(/not the check or mate it claims to be/g)).toHaveLength(3);
    expect(html).not.toContain('data-cc-play');
    expect(html).toContain('1 move in this answer is not legal here');
  });

  it('escapes model and user text', () => {
    expect(segmentHtml({ kind: 'text', text: '<img src=x onerror=alert(1)>' }, 0, 0, true)).not.toContain('<img');
    expect(messageHtml({ role: 'user', text: '<script>' }, 0, true)).not.toContain('<script>');
  });

  it('names the loaded skills', () => {
    expect(skillsHtml(['middlegame_plans', 'tactics'])).toBe('<li>Middlegame plans</li><li>Tactics</li>');
    expect(skillsHtml([])).toBe('');
  });

  it('links to the Coach AI settings', () => {
    expect(settingsLinkHtml()).toContain('#/settings?section=coachai');
  });

  it('says who answered: built in, or the model by name', () => {
    const answer = [{ kind: 'text' as const, text: 'Loose <e5>.' }, { kind: 'move' as const, san: 'Nc6', uci: 'b8c6' }];
    const built = { role: 'assistant' as const, text: 'x', builtIn: { reply: { question: 'why', answer }, cls: 'mistake' as const } };
    expect(messageHtml(built, 0, false)).toContain('Coach · built in');
    expect(messageHtml(built, 0, false)).toContain('Loose &lt;e5&gt;.Nc6');
    expect(messageHtml(built, 0, false), 'no board to light up').not.toContain('data-hover-uci');
    expect(messageHtml(built, 0, false, null, undefined, true)).toContain('data-hover-uci="b8c6"');
    expect(messageHtml({ role: 'assistant', text: 'x', model: 'small<4b' }, 0, false)).toContain('Coach · small&lt;4b');
  });
});
