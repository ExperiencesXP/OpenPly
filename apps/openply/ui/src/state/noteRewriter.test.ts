import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoachChatReply, CoachChatRequest } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import type { ReviewSettings } from '../data/types';
import { renderCoach } from '../ui/coach';
import { Controller } from './actions';
import { LiveModel } from './live';
import { NoteRewriter, REWRITE_DELAY_MS, richNoteKey } from './noteRewriter';
import { initialState, Store } from './store';

const ON: Partial<ReviewSettings> = { coach_ai_provider: 'ollama', coach_ai_ollama_model: 'fake', coach_ai_rewrite_notes: true };
const answer = (text: string): CoachChatReply => ({ reply: { segments: [{ kind: 'text', text }], illegal_moves: [] }, model: 'fake' }) as unknown as CoachChatReply;

async function setup(settings: Partial<ReviewSettings>) {
  const source = new PreviewSource(4);
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame((await source.listGames())[0]!.id, 1);
  store.set({ settings: { ...store.state.settings, ...settings } });
  const coachChat = vi.fn(async (_request: CoachChatRequest) => answer('Richer words.'));
  const rewriter = new NoteRewriter(store, { coachChat });
  const ply = store.state.bundle!.coach.findIndex((note) => note && note.why.length > 0) + 1;
  const at = (n: number, patch = {}) => {
    store.set({ screen: 'review', ply: n, ...patch });
    rewriter.follow(store.state);
  };
  const card = () => renderCoach(store.state, true, true, true).html;
  return { store, coachChat, rewriter, ply, at, card };
}

describe('rewritten notes', () => {
  beforeEach(() => {
    const values = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => values.get(k) ?? null, setItem: (k: string, v: string) => values.set(k, v), removeItem: (k: string) => values.delete(k) });
    vi.stubGlobal('window', { setTimeout: (...a: Parameters<typeof setTimeout>) => setTimeout(...a), clearTimeout: (id: number) => clearTimeout(id) });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('never asks unless a model is configured and the option is on', async () => {
    for (const settings of [{}, { coach_ai_rewrite_notes: true }, { coach_ai_provider: 'ollama' as const }]) {
      const { coachChat, at, ply, card } = await setup(settings);
      vi.useFakeTimers();
      at(ply);
      const before = card();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 3);
      expect(coachChat).not.toHaveBeenCalled();
      expect(card()).toBe(before);
      expect(before).not.toContain('toggleRichNote');
      vi.useRealTimers();
    }
  });

  it('keeps the built-in note until the answer is there, and offers it back', async () => {
    const { store, coachChat, at, ply, card } = await setup(ON);
    vi.useFakeTimers();
    at(ply);
    const builtIn = card();
    expect(builtIn).not.toContain('Richer words.');
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 50);
    expect(coachChat).toHaveBeenCalledTimes(1);
    expect(coachChat.mock.calls[0]![0]).toMatchObject({ task: 'rewrite_note', ply, history: [], question: '' });
    expect(card()).toContain('Richer words.');
    expect(card()).toContain('fake');
    at(ply, { richNotesHidden: true });
    expect(card()).not.toContain('Richer words.');
    expect(card()).toContain('toggleRichNote');
    at(ply, { richNotesHidden: false });
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    expect(coachChat).toHaveBeenCalledTimes(1);
    expect(store.state.richNotes[richNoteKey(store.state)!]).toBeDefined();
  });

  it('asks only about the move the user stops at', async () => {
    const { store, coachChat, at, ply } = await setup(ON);
    vi.useFakeTimers();
    const last = store.state.bundle!.coach.findLastIndex((note) => note && note.why.length > 0) + 1;
    expect(last).toBeGreaterThan(ply);
    at(ply);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS / 2);
    at(last);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    expect(coachChat.mock.calls.map(([request]) => request.ply)).toEqual([last]);
  });

  it('keeps each personality its own rewrite, also where the built-in note reads the same', async () => {
    const { store, coachChat, at, ply, card } = await setup(ON);
    const as = (coach_persona: ReviewSettings['coach_persona']) => at(ply, { settings: { ...store.state.settings, coach_persona } });
    vi.useFakeTimers();
    coachChat.mockResolvedValueOnce(answer('Classic words.')).mockResolvedValueOnce(answer('Mentor words.'));
    as('classic');
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 50);
    expect(card()).toContain('Classic words.');
    as('mentor');
    expect(card()).not.toContain('Classic words.');
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 50);
    expect(card()).toContain('Mentor words.');
    as('classic');
    expect(card()).toContain('Classic words.');
    expect(card()).not.toContain('Mentor words.');
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    expect(coachChat).toHaveBeenCalledTimes(2);
  });

  it('leaves the built-in note alone when the answer fails or does not check out', async () => {
    const { coachChat, at, ply, card } = await setup(ON);
    coachChat.mockRejectedValue(new Error('Coach AI: the rewritten note names a move that does not check out.'));
    vi.useFakeTimers();
    at(ply);
    const builtIn = card();
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    at(ply + 1);
    at(ply);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    expect(coachChat.mock.calls.filter(([request]) => request.ply === ply)).toHaveLength(1);
    expect(card()).toBe(builtIn);
  });
});
