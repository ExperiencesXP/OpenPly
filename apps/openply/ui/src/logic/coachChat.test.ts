import { describe, expect, it } from 'vitest';
import type { CoachChatReply, ReplySegment } from '../data/appTypes';
import { DEFAULT_SETTINGS, type Color } from '../data/types';
import { t } from '../i18n';
import {
  applyCoachProgress,
  builtInOffers,
  builtInQuestion,
  coachTogether,
  fromSeat,
  tellBuiltIn,
  type BuiltInReply,
  chatHistory,
  CoachConversation,
  coachErrorText,
  coachAiConfigured,
  coachAiProviderLabel,
  emptyCoachChat,
  failCoachTurn,
  lineActions,
  MAX_CHAT_MESSAGES,
  pushAssistantTurn,
  pushUserTurn,
  resetCoachChatMessages,
  coachAiModelChoices,
  resolveCoachModel,
} from './coachChat';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

function reply(segments: ReplySegment[], illegal: string[] = []): CoachChatReply {
  return {
    reply: { segments, engine_moves: 1, legal_moves: 0, illegal_moves: illegal, unverifiable_moves: 0 },
    context: { scope: 'position' },
    provider: 'ollama',
    model: 'llama3.1',
  };
}

describe('Coach AI chat state', () => {
  it('is off by default and needs a base URL and model for an OpenAI-compatible endpoint', () => {
    expect(coachAiConfigured(DEFAULT_SETTINGS)).toBe(false);
    expect(coachAiProviderLabel(DEFAULT_SETTINGS)).toBe('Off');
    expect(coachAiConfigured({ ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama' })).toBe(true);
    expect(coachAiProviderLabel({ ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama', coach_ai_ollama_model: 'qwen' })).toBe('Local · qwen');
    expect(coachAiConfigured({ ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://x.test/v1' })).toBe(false);
    expect(coachAiConfigured({ ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://x.test/v1', coach_ai_model: 'm' })).toBe(true);
  });

  it('follows the pending answer and starts over with the next question', () => {
    const asked = pushUserTurn(emptyCoachChat(), 'Why?');
    expect(asked.progress).toEqual({ stage: 'reading', skills: [], thinking: '' });
    const loaded = applyCoachProgress(asked, { kind: 'skills', skills: ['tactics'] });
    const thinking = applyCoachProgress(loaded, { kind: 'thinking', text: 'The rook is loose.' });
    expect(thinking.progress).toEqual({ stage: 'thinking', skills: ['tactics'], thinking: 'The rook is loose.' });
    const writing = applyCoachProgress(thinking, { kind: 'writing' });
    expect(writing.progress).toEqual({ stage: 'writing', skills: ['tactics'], thinking: '' });

    const done = pushAssistantTurn(writing, reply([{ kind: 'text', text: 'Take it.' }]));
    expect(applyCoachProgress(done, { kind: 'thinking', text: 'late' })).toBe(done);
    expect(chatHistory(done).map((m) => m.content), 'reasoning is never sent back').toEqual(['Why?', 'Take it.']);
    expect(pushUserTurn(done, 'And now?').progress.skills).toEqual([]);
  });

  it('keeps the conversation as plain-text history and restores a failed question', () => {
    let s = pushUserTurn({ ...emptyCoachChat(), open: true, draft: 'Why e4?' }, 'Why e4?');
    expect(s.busy).toBe(true);
    expect(s.draft).toBe('');
    s = pushAssistantTurn(s, reply([
      { kind: 'text', text: 'Play ' },
      { kind: 'move', text: '[[e4]]', check: 'engine', san: 'e4', uci: 'e2e4', fen: START, line: ['e2e4'], line_san: ['e4'] },
      { kind: 'text', text: '.' },
    ]));
    expect(s.busy).toBe(false);
    expect(chatHistory(s)).toEqual([
      { role: 'user', content: 'Why e4?' },
      { role: 'assistant', content: 'Play [[e4]].' },
    ]);

    const asked = pushUserTurn(s, 'And d4?');
    const failed = failCoachTurn(asked, 'Could not reach Ollama');
    expect(failed.busy).toBe(false);
    expect(failed.error).toBe('Could not reach Ollama');
    expect(failed.draft).toBe('And d4?');
    expect(failed.messages).toHaveLength(2);

    const reset = resetCoachChatMessages(failed);
    expect(reset.open).toBe(true);
    expect(reset.messages).toEqual([]);
  });

  it('caps the conversation shown', () => {
    let s = emptyCoachChat();
    for (let i = 0; i < MAX_CHAT_MESSAGES + 5; i++) s = pushUserTurn(s, `q${i}`);
    expect(s.messages).toHaveLength(MAX_CHAT_MESSAGES);
    expect(s.messages[0]!.text).toBe('q5');
  });

  it('offers the default model first, then the pinned ones, per provider', () => {
    const local = { ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama' as const, coach_ai_ollama_model: null, coach_ai_ollama_pinned: ['llama3.1', 'qwen4:35b-a3b'], coach_ai_pinned: ['gpt-x'] };
    expect(coachAiModelChoices(local)).toEqual(['qwen4:35b-a3b', 'llama3.1']);
    expect(resolveCoachModel(local, 'llama3.1')).toBe('llama3.1');
    expect(resolveCoachModel(local, 'gpt-x')).toBe('qwen4:35b-a3b');
    const remote = { ...local, coach_ai_provider: 'openai' as const, coach_ai_model: 'm' };
    expect(coachAiModelChoices(remote)).toEqual(['m', 'gpt-x']);
    expect(coachAiModelChoices(DEFAULT_SETTINGS)).toEqual([]);
  });

  it('explains failures by what to do about them, and shows an unknown one as it is', () => {
    expect(coachErrorText('Coach AI: could not reach Ollama at http://localhost:11434')).toBe(t('coachChat.error.unreachableLocal'));
    expect(coachErrorText('Coach AI: the endpoint answered 401 Unauthorized: bad key')).toContain(t('coachChat.error.key'));
    expect(coachErrorText('Coach AI: the endpoint answered 404 Not Found: no model x')).toContain('no model x');
    expect(coachErrorText('Coach AI: something new')).toBe('something new');
  });

  it('forgets a conversation and drops the answer still on its way', async () => {
    let finish = (_reply: CoachChatReply) => {};
    const chat = new CoachConversation({ coachChat: () => new Promise((resolve) => { finish = resolve; }) }, () => {});
    const asked = chat.ask('Why?', { key: 'a', label: 'A' }, { scope: 'position', fen: START });
    expect(chat.state.busy).toBe(true);
    chat.reset();
    finish({ reply: { segments: [{ kind: 'text', text: 'Late.' }], illegal_moves: [] }, model: 'fake' } as unknown as CoachChatReply);
    await asked;
    expect(chat.state.messages).toEqual([]);
    expect(chat.state.busy).toBe(false);
  });

  it('offers a line only for a move the engine checked', () => {
    const move = { kind: 'move' as const, text: 'e4', san: 'e4', uci: 'e2e4', fen: START, line: ['e2e4'], line_san: ['e4'] };
    expect(lineActions({ role: 'assistant', text: '', segments: [{ ...move, check: 'legal' }] })).toEqual([]);
    expect(lineActions({ role: 'assistant', text: '', segments: [{ ...move, check: 'engine' }] })).toEqual([{ kind: 'line', fen: START, line: ['e2e4'], san: 'e4' }]);
  });
});

const say = (question: string, answer: string, next?: BuiltInReply[]): BuiltInReply => ({ question, answer: [{ kind: 'text', text: answer }], ...(next ? { next } : {}) });

describe('the built-in part of the conversation', () => {
  const here = { key: 'ply:5', label: '3. Nf3', ply: 5 };
  const tell = (state: ReturnType<typeof emptyCoachChat>, reply: BuiltInReply) => tellBuiltIn(state, reply, 'answer', 'mistake', here);

  it('offers what follows an answer first, then the rest, each question once', () => {
    const plan = say('plan', 'Castle.');
    const why = say('why', 'It hangs a pawn.', [say('look_for', 'Loose pawns.', [plan])]);
    const replies = [why, plan];
    let s = emptyCoachChat();
    const offers = () => builtInOffers(s.messages, replies, here.key).map((r) => r.question);
    expect(offers()).toEqual(['why', 'plan']);
    s = tell(s, why);
    expect(offers()).toEqual(['look_for', 'plan']);
    s = tell(s, why.next![0]!);
    expect(offers()).toEqual(['plan']);
    s = tell(s, plan);
    expect(offers()).toEqual([]);
    expect(builtInOffers(s.messages, replies, 'ply:6'), 'another move starts afresh').toHaveLength(2);
  });

  it('works without follow-ups and skips questions it has no words for', () => {
    const odd = { question: 'from_the_future', answer: [{ kind: 'text' as const, text: 'x' }] };
    expect(builtInQuestion(odd)).toBeNull();
    expect(builtInQuestion({ ...say('why', 'Because.'), other: true }), 'no wording of its own for the other side').toBe(builtInQuestion(say('why', 'Because.')));
    expect(builtInQuestion({ ...odd, question: 'constructor' })).toBeNull();
    expect(builtInOffers([], [odd, say('why', 'Because.'), { question: 'plan', answer: [] }], 'k').map((r) => r.question)).toEqual(['why']);
    expect(tell(emptyCoachChat(), odd).messages).toEqual([]);
  });

  it('marks the questions that are not about a move of the reader, follow-ups too', () => {
    const plies = [{ ply: 1, color: 'w' as const }, { ply: 2, color: 'b' as const }];
    const game = (user_color: Color | null) => ({ game: { user_color }, analysis: { plies } });
    const chain = [say('why', 'a', [say('plan', 'b')])];
    const sides = (user: Color | null, ply?: number, replies = chain) =>
      fromSeat(replies, game(user), ply).flatMap((r) => [r.other, ...(r.next ?? []).map((n) => n.other)]);
    expect(sides('w', 1)).toEqual([false, false]);
    expect(sides('w', 2)).toEqual([true, true]);
    expect(sides(null, 1), 'nobody\'s own game').toEqual([true, true]);
    expect(sides('w'), 'about the whole game').toEqual([false, false]);
    expect(sides('w', undefined, [{ ...say('why', 'a'), about: { san: 'e5', uci: 'e7e5', ply: 2 } }])).toEqual([true]);
  });

  it('answers at once while the model is still thinking, and survives its failure', () => {
    let s = pushUserTurn(emptyCoachChat(), 'Typed?', here);
    s = tell(s, say('why', 'Because.'));
    expect(s.busy).toBe(true);
    expect(s.messages.map((m) => m.text)).toEqual(['Why?', 'answer', 'Typed?']);
    const failed = failCoachTurn(s, 'slow');
    expect(failed.messages.map((m) => m.text)).toEqual(['Why?', 'answer']);
    expect(failed.draft).toBe('Typed?');
    const done = pushAssistantTurn(s, reply([{ kind: 'text', text: 'Model.' }]));
    expect(chatHistory(done).map((m) => [m.content, m.built_in ?? false])).toEqual([['(About 3. Nf3) Why?', true], ['answer', true], ['(About 3. Nf3) Typed?', false], ['Model.', false]]);
  });

  it('is one conversation unless a model is set up and kept apart', () => {
    expect(coachTogether(DEFAULT_SETTINGS)).toBe(true);
    expect(coachTogether({ ...DEFAULT_SETTINGS, coach_ai_separate: true })).toBe(true);
    expect(coachTogether({ ...DEFAULT_SETTINGS, coach_ai_separate: true, coach_ai_provider: 'ollama' })).toBe(false);
  });
});
