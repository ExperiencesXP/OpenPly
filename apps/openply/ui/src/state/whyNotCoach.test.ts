import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoachChatReply, CoachChatRequest, CoachProgressEvent } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import { fallbackCandidateExplanation } from '../logic/whyNot';
import { Controller } from './actions';
import { boardModel } from './boardModel';
import { LiveModel } from './live';
import { activeFen } from './selectors';
import { initialState, Store } from './store';

function stubStorage(): void {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
    removeItem: (k: string) => values.delete(k),
  });
  vi.stubGlobal('window', {
    setTimeout: globalThis.setTimeout.bind(globalThis),
    clearTimeout: globalThis.clearTimeout.bind(globalThis),
  });
}

async function setup() {
  const source = new PreviewSource(4);
  const games = await source.listGames();
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame(games[0]!.id, 1);
  return { source, store, ctl };
}

async function gotoFlush(ctl: Controller, ply: number): Promise<void> {
  ctl.goto(ply);
  await new Promise((r) => setTimeout(r, 30));
}

describe('"Ask why not…" through the Controller', () => {
  beforeEach(stubStorage);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('asks the source about a typed move, replays the refutation and leaves the game alone', async () => {
    const { source, store, ctl } = await setup();
    const bundle = store.state.bundle!;
    const ply = bundle.positions.findIndex((p) => p.lines.length >= 2 && p.lines[1]!.pv.length >= 2) + 1;
    expect(ply).toBeGreaterThan(0);
    await gotoFlush(ctl, ply);
    const pgnBefore = JSON.stringify(bundle.game);
    const candidate = bundle.positions[ply - 1]!.lines[1]!;
    const report = fallbackCandidateExplanation(bundle, ply, candidate.uci)!;
    const spy = vi.spyOn(source, 'explainCandidateMove').mockResolvedValue({ ...report, source: 'engine' });

    ctl.openWhyNot();
    expect(store.state.whyNot?.phase).toBe('pick');
    expect(boardModel(store.state).mode).toBe('whynot');

    await ctl.askWhyNot(candidate.uci);
    expect(spy).toHaveBeenCalledWith(expect.objectContaining({
      fen: bundle.positions[ply - 1]!.fen_before,
      candidateUci: candidate.uci,
      gameId: bundle.game.id,
      ply,
    }));
    const wn = store.state.whyNot!;
    expect(wn.phase).toBe('ready');
    expect(wn.report?.source).toBe('engine');
    expect(activeFen(store.state)).toBe(wn.fens[1]);

    ctl.showWhyNotRefutation();
    expect(store.state.whyNot!.idx).toBe(Math.min(2, wn.ucis.length));
    ctl.whyNotAgain();
    expect(store.state.whyNot!.phase).toBe('pick');
    ctl.closeWhyNot();
    expect(store.state.whyNot).toBeNull();
    expect(JSON.stringify(store.state.bundle!.game)).toBe(pgnBefore);
  });

  it('falls back to stored lines when the engine call fails, and reports an illegal move', async () => {
    const { source, store, ctl } = await setup();
    const bundle = store.state.bundle!;
    const ply = bundle.positions.findIndex((p) => p.lines.length >= 2) + 1;
    await gotoFlush(ctl, ply);
    vi.spyOn(source, 'explainCandidateMove').mockRejectedValue(new Error('engine unavailable'));
    ctl.openWhyNot();
    await ctl.askWhyNot('Ke8e1');
    expect(store.state.whyNot!.phase).toBe('pick');
    expect(store.state.whyNot!.error).toContain('not a legal move');

    await ctl.askWhyNot(bundle.positions[ply - 1]!.lines[1]!.uci);
    expect(store.state.whyNot!.phase).toBe('ready');
    expect(store.state.whyNot!.report?.source).toBe('cache');
  });
});

describe('"Ask Coach" through the Controller', () => {
  beforeEach(stubStorage);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('refuses while Coach AI is off and never calls the source', async () => {
    const { source, store, ctl } = await setup();
    const coachChat = vi.fn();
    (source as unknown as { coachChat: typeof coachChat }).coachChat = coachChat;
    await ctl.askCoach('Why was this a mistake?');
    expect(coachChat).not.toHaveBeenCalled();
    expect(store.state.coachChat.error).toContain('Coach AI is off');
  });

  it('sends the position target and history, and keeps the reply', async () => {
    const { source, store, ctl } = await setup();
    store.set({ settings: { ...store.state.settings, coach_ai_provider: 'ollama' } });
    await gotoFlush(ctl, 3);
    const answer: CoachChatReply = {
      reply: { segments: [{ kind: 'text', text: 'Develop first.' }], engine_moves: 0, legal_moves: 0, illegal_moves: [], unverifiable_moves: 0 },
      context: { scope: 'position' },
      provider: 'ollama',
      model: 'llama3.1',
    };
    const coachChat = vi.fn(async (_req: CoachChatRequest) => answer);
    (source as unknown as { coachChat: typeof coachChat }).coachChat = coachChat;

    await ctl.askCoach('What is the plan?');
    const req = coachChat.mock.calls[0]![0];
    expect(req).toMatchObject({ scope: 'position', ply: 3, gameId: store.state.bundle!.game.id, history: [], question: 'What is the plan?' });
    expect(req.fen).toBe(store.state.bundle!.positions[2]!.fen_before);
    expect(store.state.coachChat.messages.map((m) => m.role)).toEqual(['user', 'assistant']);

    await ctl.askCoach('And then?');
    expect(coachChat.mock.calls[1]![0].history).toHaveLength(2);

    ctl.clearCoachChat();
    expect(store.state.coachChat.messages).toEqual([]);
  });

  it('shows progress for the pending question only', async () => {
    const { source, store, ctl } = await setup();
    store.set({ settings: { ...store.state.settings, coach_ai_provider: 'ollama' } });
    const reports: ((event: CoachProgressEvent) => void)[] = [];
    const coachChat = vi.fn((_req: CoachChatRequest, report?: (event: CoachProgressEvent) => void) => {
      reports.push(report!);
      return new Promise<CoachChatReply>(() => {});
    });
    (source as unknown as { coachChat: typeof coachChat }).coachChat = coachChat;

    void ctl.askCoach('What is the plan?');
    reports[0]!({ kind: 'skills', skills: ['middlegame_plans'] });
    reports[0]!({ kind: 'thinking', text: 'The centre is closed.' });
    expect(store.state.coachChat.progress).toEqual({ stage: 'thinking', skills: ['middlegame_plans'], thinking: 'The centre is closed.' });

    ctl.clearCoachChat();
    void ctl.askCoach('And then?');
    reports[0]!({ kind: 'thinking', text: 'stale' });
    expect(store.state.coachChat.progress).toEqual({ stage: 'reading', skills: [], thinking: '' });
  });
});
