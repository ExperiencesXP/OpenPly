import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoachChatReply, CoachChatRequest } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import type { ReviewSettings } from '../data/types';
import { setLanguage } from '../i18n';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import { renderCoach } from '../ui/coach';
import { Controller, REWRITE_SPEECH_WAIT_MS } from './actions';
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
  return { ctl, store, coachChat, rewriter, ply, at, card };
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
    const { store, coachChat, ply, card } = await setup({});
    const baseSettings = store.state.settings;
    vi.useFakeTimers();
    for (const settings of [{}, { coach_ai_rewrite_notes: true }, { coach_ai_provider: 'ollama' as const }]) {
      const rewriter = new NoteRewriter(store, { coachChat });
      store.set({ screen: 'review', ply, settings: { ...baseSettings, ...settings } });
      rewriter.follow(store.state);
      const before = card();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 3);
      expect(coachChat).not.toHaveBeenCalled();
      expect(card()).toBe(before);
      expect(before).not.toContain('toggleRichNote');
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

  describe('read aloud', () => {
    async function spoken(settings: Partial<ReviewSettings> = ON) {
      const all = await setup({ ...settings, voice: true });
      const { ctl, rewriter, store, ply } = all;
      ctl.expectRewrite = (key) => rewriter.expect(key);
      const texts: string[] = [];
      let idle = false;
      const speaker = { speak: vi.fn(async (text: string) => void texts.push(text)), cancel: vi.fn(), info: null };
      Object.assign(ctl.voice, { neural: speaker, store: { source: () => null }, activeModel: () => 'kokoro-q8' });
      vi.useFakeTimers();
      const read = () => {
        all.at(ply);
        ctl.speakCard();
        ctl.voice.onIdle(() => { idle = true; });
      };
      const why = (store.state.bundle!.coach[ply - 1]!.why.find((s) => s.kind === 'text') as { text: string }).text.trim().split(' ').slice(0, 2).join(' ');
      return { ...all, texts, read, why, idle: () => idle, heard: () => texts.join(' ') };
    }

    it('reads the headline, then the rewrite once it is there, and stays busy in between', async () => {
      const { read, texts, heard, why, idle } = await spoken();
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS / 2);
      expect(texts).toHaveLength(1);
      expect(idle()).toBe(false);
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS);
      expect(texts[1]).toMatch(/^Richer words\./);
      expect(heard()).not.toContain(why);
      expect(idle()).toBe(true);
    });

    it('reads a rewrite it already has in one go', async () => {
      const { read, texts } = await spoken();
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
      texts.length = 0;
      read();
      await vi.advanceTimersByTimeAsync(0);
      expect(texts).toHaveLength(1);
      expect(texts[0]).toContain('Richer words.');
    });

    it('reads the original when that is what the card shows', async () => {
      const { read, store, heard, why, texts } = await spoken();
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
      texts.length = 0;
      store.set({ richNotesHidden: true });
      read();
      await vi.advanceTimersByTimeAsync(0);
      expect(heard()).toContain(why);
      expect(heard()).not.toContain('Richer words.');
    });

    it.each([
      ['fails', () => Promise.reject(new Error('offline'))],
      ['takes too long', () => new Promise<CoachChatReply>(() => undefined)],
    ])('reads the original when the model %s', async (_, reply) => {
      const { read, coachChat, heard, why, idle } = await spoken();
      coachChat.mockImplementation(reply);
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_SPEECH_WAIT_MS + 50);
      expect(heard()).toContain(why);
      expect(idle()).toBe(true);
    });

    it('reads the note as it is by then when a deeper search changed it meanwhile', async () => {
      const { read, at, store, ply, texts } = await spoken();
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS / 2);
      const bundle = store.state.bundle!;
      const coach = bundle.coach.map((note, i) => (i === ply - 1 && note
        ? { ...note, headline: [{ kind: 'text' as const, text: 'New headline' }], time: [{ kind: 'text' as const, text: 'New time' }] }
        : note));
      at(ply, { bundle: { ...bundle, coach } });
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
      expect(texts).toHaveLength(2);
      expect(texts[1]).toMatch(/^New headline\. Richer words\..*New time\.$/);
    });

    it('says nothing more about a move the user has left', async () => {
      const { read, at, store, texts, idle } = await spoken();
      read();
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS / 2);
      const last = store.state.bundle!.coach.findLastIndex((note) => note && note.why.length > 0) + 1;
      at(last);
      await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 3);
      expect(texts).toHaveLength(1);
      expect(idle()).toBe(true);
    });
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

  it('triggers on confirmed cloudGrades and partial status, skips unconfirmed cloudGrades, and invalidates on key fields', async () => {
    const { store, coachChat, rewriter, ply, at, card } = await setup({ ...ON, cloud_evals: true });
    const fullBundle = store.state.bundle!;
    const note = fullBundle.coach[ply - 1]!;
    const analysis = fullBundle.analysis.plies[ply - 1]!;
    const pos = fullBundle.positions[ply - 1]!;

    // status === 'partial' triggers rewrite.
    vi.useFakeTimers();
    store.set({ bundle: { ...fullBundle, analysis: { ...fullBundle.analysis, status: 'partial' } } });
    at(ply);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 50);
    expect(coachChat).toHaveBeenCalledTimes(1);

    // Cloud-only (hasEngineAnalysis === false): unconfirmed is skipped, confirmed triggers.
    coachChat.mockClear();
    const unanalysed = unanalysedBundle(fullBundle.game);
    expect(hasEngineAnalysis(unanalysed)).toBe(false);
    store.set({
      bundle: unanalysed,
      richNotes: {},
      cloudGrades: { [ply]: { analysis, note, confirmed: false } },
      cloudPreview: {
        [ply - 1]: {
          fen: pos.fen_before,
          depth: 22,
          lines: pos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 22, nodes: null })),
        },
      },
    });
    expect(richNoteKey(store.state)).toBeNull();
    at(ply);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS * 2);
    expect(coachChat).not.toHaveBeenCalled();

    store.set({ cloudGrades: { [ply]: { analysis, note, confirmed: true } } });
    const baseKey = richNoteKey(store.state);
    expect(baseKey).not.toBeNull();
    at(ply);
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 50);
    expect(coachChat).toHaveBeenCalledTimes(1);
    expect(card()).toContain('Richer words.');

    // Invalidation across persona, provider, model, language, evalDepth, headline, why, better.
    const keys = new Set<string>([baseKey!]);
    const checkChange = (patch: Partial<typeof store.state>) => {
      const k = richNoteKey({ ...store.state, ...patch });
      expect(k).not.toBeNull();
      expect(k).not.toBe(baseKey);
      keys.add(k!);
    };
    checkChange({ settings: { ...store.state.settings, coach_persona: 'mentor' } });
    checkChange({
      settings: {
        ...store.state.settings,
        coach_ai_provider: 'openai',
        coach_ai_base_url: 'https://api.example.com/v1',
        coach_ai_model: 'gpt-5-mini',
      },
    });
    checkChange({ settings: { ...store.state.settings, coach_ai_ollama_model: 'other-model' } });
    checkChange({
      cloudPreview: {
        [ply - 1]: { ...store.state.cloudPreview[ply - 1]!, depth: 30 },
      },
    });
    checkChange({
      cloudGrades: {
        [ply]: { analysis, confirmed: true, note: { ...note, headline: [{ kind: 'text', text: 'Updated headline' }] } },
      },
    });
    checkChange({
      cloudGrades: {
        [ply]: { analysis, confirmed: true, note: { ...note, why: [{ kind: 'text', text: 'Updated why.' }] } },
      },
    });
    checkChange({
      cloudGrades: {
        [ply]: { analysis, confirmed: true, note: { ...note, better: [{ kind: 'text', text: 'Updated better.' }] } },
      },
    });
    setLanguage('de');
    try {
      const langKey = richNoteKey(store.state);
      expect(langKey).not.toBeNull();
      expect(langKey).not.toBe(baseKey);
      keys.add(langKey!);
    } finally {
      setLanguage('en');
    }
    expect(keys.size).toBe(9);
    expect(rewriter).toBeDefined();
  });

  it('discards late completions when richNoteKey changes while coachChat is in flight', async () => {
    const { store, coachChat, at, ply } = await setup(ON);
    vi.useFakeTimers();
    let resolveLate!: (reply: CoachChatReply) => void;
    coachChat.mockImplementationOnce(
      () => new Promise<CoachChatReply>((resolve) => { resolveLate = resolve; }),
    );
    const otherPly = store.state.bundle!.coach.findLastIndex((n, i) => i + 1 !== ply && n && n.why.length > 0) + 1;
    expect(otherPly).toBeGreaterThan(0);

    at(ply);
    const keyBefore = richNoteKey(store.state)!;
    await vi.advanceTimersByTimeAsync(REWRITE_DELAY_MS + 10);
    expect(coachChat).toHaveBeenCalledTimes(1);

    // User navigates to another move before the async coachChat resolves.
    at(otherPly);
    expect(richNoteKey(store.state)).not.toBe(keyBefore);

    resolveLate(answer('Stale rewrite for earlier move.'));
    await Promise.resolve();
    await Promise.resolve();
    expect(store.state.richNotes[keyBefore]).toBeUndefined();
  });
});
