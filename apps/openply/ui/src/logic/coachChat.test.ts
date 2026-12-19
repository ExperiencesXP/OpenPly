import { describe, expect, it } from 'vitest';
import type { CoachChatReply, ReplySegment } from '../data/appTypes';
import { DEFAULT_SETTINGS } from '../data/types';
import {
  chatHistory,
  coachAiConfigured,
  coachAiProviderLabel,
  emptyCoachChat,
  failCoachTurn,
  MAX_CHAT_MESSAGES,
  pushAssistantTurn,
  pushUserTurn,
  resetCoachChatMessages,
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
    expect(coachAiProviderLabel({ ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama', coach_ai_ollama_model: 'qwen' })).toBe('Ollama · qwen');
    expect(coachAiConfigured({ ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://x.test/v1' })).toBe(false);
    expect(coachAiConfigured({ ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://x.test/v1', coach_ai_model: 'm' })).toBe(true);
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
});
