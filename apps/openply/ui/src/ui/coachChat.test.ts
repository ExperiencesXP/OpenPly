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
    expect(html).not.toContain('data-cc-play');
    expect(html).toContain('One move in this answer is not legal here');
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
});
