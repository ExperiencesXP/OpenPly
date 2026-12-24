import { afterEach, describe, expect, it } from 'vitest';
import { Chess } from 'chess.js';
import recorded from '../../fixtures/position-talk.json';
import { FixtureSource } from '../data/fixtureSource';
import { DEFAULT_SETTINGS, type PositionReply, type Span } from '../data/types';
import { setLanguage } from '../i18n/locale';
import { analysisCoachView, analysisReplies, analysisTalk } from './analysisCoach';
import { positionEvaluationAt } from './branch';
import { builtInOffers, builtInQuestion, chatHistory, emptyCoachChat, tellBuiltIn, type BuiltInReply, type CoachAbout, type CoachChatState } from './coachChat';

const talks = recorded as unknown as Record<string, PositionReply[]>;
const text = (spans: Span[]) => spans.map((s) => (s.kind === 'move' ? s.san : s.text)).join('');
const about: CoachAbout = { key: 'n1', label: '1. e4', ply: 1 };
const move = (san: string, uci: string): Span => ({ kind: 'move', san, uci });
const reply = (question: PositionReply['question'], basis: string, answer: Span[] = [{ kind: 'text', text: `${question} ${basis}.` }], san?: string): PositionReply =>
  ({ question, basis, answer, about: san ? { san, uci: 'e7e5' } : null });

const TALK: PositionReply[] = [
  reply('tried', 'a', undefined, 'e4'),
  reply('standing', 'level'),
  reply('danger', 't'),
  reply('best_move', 'e7e5', [move('e5', 'e7e5'), { kind: 'text', text: ' is first.' }], 'e5'),
  reply('line', 'e7e5 g1f3', [move('e5', 'e7e5'), { kind: 'text', text: ' comes first.' }]),
];
const tell = (state: CoachChatState, r: BuiltInReply, at = about) => tellBuiltIn(state, r, text(r.answer), 'best', at);
const offered = (state: CoachChatState, talk = TALK, at = about) => builtInOffers(state.messages, analysisReplies(talk, state, at), at.key);
const settings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'off' as const };
const FEN = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
const evaluation = { fen: FEN, depth: 20, lines: [{ uci: 'e7e5', score: { kind: 'cp' as const, value: -30 }, pv: ['e7e5', 'g1f3', 'b8c6', 'f1b5', 'a7a6', 'b5a4', 'g8f6'], depth: 20, nodes: null }] };

afterEach(() => setLanguage('en'));

describe('the coach on the Analysis board', () => {
  it('words every question in every language and skips one it does not know', () => {
    for (const language of ['en', 'es', 'de'] as const) {
      setLanguage(language);
      const asks = analysisReplies(TALK, emptyCoachChat(), about).map((r) => builtInQuestion(r));
      expect(asks).toHaveLength(5);
      for (const ask of asks) expect(ask).toMatch(/^[^{}]+\?$/);
    }
    expect(analysisReplies([{ ...TALK[0]!, question: 'later' as PositionReply['question'] }], emptyCoachChat(), about)).toEqual([]);
  });

  it('starts in the order of the coach and then follows the answer', () => {
    let state = emptyCoachChat();
    expect(offered(state).map((r) => r.question)).toEqual(['tried', 'standing', 'danger']);
    state = tell(state, offered(state)[2]!);
    expect(offered(state).map((r) => r.question)).toEqual(['best_move', 'line', 'standing']);
    state = tell(state, offered(state)[0]!);
    expect(offered(state).map((r) => r.question)).toEqual(['line', 'standing', 'tried']);
  });

  it('keeps an answer while its basis stands, whatever words a deeper search brings', () => {
    let state = emptyCoachChat();
    state = tell(state, analysisReplies(TALK, state, about).find((r) => r.question === 'line')!);
    const deeper = TALK.map((r) => (r.question === 'line' ? { ...r, answer: [...r.answer, { kind: 'text' as const, text: ' And more.' }] } : r));
    expect(analysisTalk(state, new Map([['n1', deeper]]))).toBe(state);
    expect(offered(state, deeper).map((r) => r.question)).not.toContain('line');
  });

  it('marks an answer once the engine changes its mind, offers the new one and tells the model neither', () => {
    let state = emptyCoachChat();
    state = tell(state, analysisReplies(TALK, state, about).find((r) => r.question === 'best_move')!);
    state = tell(state, analysisReplies(TALK, state, about).find((r) => r.question === 'standing')!);
    const other = TALK.map((r) => (r.question === 'best_move' ? reply('best_move', 'c7c5', [move('c5', 'c7c5')], 'c5') : r));
    const now = analysisTalk(state, new Map([['n1', other]]));
    expect(now.messages.map((m) => !!m.stale)).toEqual([true, true, false, false]);
    expect(now.messages[1]!.stale).toMatch(/engine/i);
    expect(offered(now, other).map((r) => builtInQuestion(r))).toContain('What does c5 do?');
    expect(chatHistory(now, about).map((m) => m.content)).toEqual(['Who is better, and why?', 'standing level.']);
    expect(analysisTalk(now, new Map([['n1', TALK]])).messages.some((m) => m.stale)).toBe(false);
  });

  it('leaves answers about other positions alone', () => {
    let state = emptyCoachChat();
    state = tell(state, analysisReplies(TALK, state, about)[1]!);
    const elsewhere = { key: 'n2', label: '1... c5', ply: 2 };
    expect(analysisTalk(state, new Map([['n2', [reply('standing', 'other')]]]))).toBe(state);
    expect(offered(state, TALK, elsewhere).map((r) => r.question)).toContain('standing');
  });

  it("shows the engine's move and line on the board, and nothing it no longer stands for", () => {
    const view = (question: string, ev = evaluation, at = about) => {
      const state = tell(emptyCoachChat(), analysisReplies(TALK, emptyCoachChat(), about).find((r) => r.question === question)!);
      return analysisCoachView(state, TALK, at, FEN, ev, settings, true).actions;
    };
    expect(view('best_move')).toEqual([{ kind: 'line', fen: FEN, line: ['e7e5'], san: 'e5' }]);
    expect(view('line')).toEqual([{ kind: 'line', fen: FEN, line: evaluation.lines[0]!.pv.slice(0, 6), san: 'e5' }]);
    expect(view('standing')).toEqual([]);
    expect(view('best_move', { ...evaluation, lines: [{ ...evaluation.lines[0]!, uci: 'c7c5' }] })).toEqual([]);
    expect(view('best_move', evaluation, { key: 'n2', label: '' })).toEqual([]);
  });

  it('offers nothing before it has heard anything, or where the built-in coach is kept apart', () => {
    expect(analysisCoachView(emptyCoachChat(), undefined, about, FEN, null, settings, true).builtIn).toBeUndefined();
    const apart = { ...settings, coach_ai_provider: 'ollama' as const, coach_ai_separate: true };
    expect(analysisCoachView(emptyCoachChat(), TALK, about, FEN, evaluation, apart, true).builtIn).toBeUndefined();
  });

  it('the recorded preview answers match the engine lines the preview shows', async () => {
    const source = new FixtureSource();
    let checked = 0;
    // The games share openings, and the preview answers with the first search it finds.
    const seen = new Set<string>();
    for (const id of ['game-1', 'game-2', 'game-3']) {
      const bundle = await source.getBundle(id);
      for (const pos of bundle.positions) {
        if (seen.has(pos.fen_before)) continue;
        seen.add(pos.fen_before);
        const talk = Object.entries(talks).find(([key]) => key.startsWith(`${pos.fen_before}|`))?.[1];
        const best = positionEvaluationAt(bundle, pos.fen_before)?.lines[0];
        const found = talk?.find((r) => r.question === 'best_move');
        if (!best || !found) continue;
        checked++;
        expect(found.about!.uci).toBe(best.uci);
        const said = text(talk!.find((r) => r.question === 'line')?.answer ?? []);
        const chess = new Chess(pos.fen_before);
        for (const uci of said ? best.pv.slice(0, 6) : []) {
          expect(said).toContain(chess.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci[4] }).san);
        }
      }
    }
    expect(checked).toBeGreaterThan(50);
  });
});
