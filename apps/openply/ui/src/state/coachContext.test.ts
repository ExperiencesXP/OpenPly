import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoachChatReply, CoachChatRequest } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import { retryEligible } from '../data/types';
import { Controller } from './actions';
import type { BuiltInReply } from '../logic/coachChat';
import { coachMayAnswer, coachTarget, currentTalk, reviewCoachView } from './coachContext';
import { LiveModel } from './live';
import { initialState, Store, type AppState } from './store';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';

const flush = () => new Promise((r) => setTimeout(r, 30));
const answer = (text: string): CoachChatReply => ({ reply: { segments: [{ kind: 'text', text }], illegal_moves: [] }, model: 'fake' }) as unknown as CoachChatReply;

async function setup() {
  const source = new PreviewSource(4);
  const coachChat = vi.fn(async (_request: CoachChatRequest) => answer('Answer.'));
  Object.assign(source, { coachChat });
  const games = await source.listGames();
  const store = new Store(initialState(1280, 800));
  const ctl = new Controller(store, source, new LiveModel(source));
  await ctl.loadGame(games[0]!.id, 1);
  store.set({ settings: { ...store.state.settings, coach_ai_provider: 'ollama' } });
  await flush();
  return { store, ctl, games, coachChat };
}

describe('what Ask Coach is about in Review', () => {
  beforeEach(() => {
    const values = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => values.get(k) ?? null, setItem: (k: string, v: string) => values.set(k, v), removeItem: (k: string) => values.delete(k) });
    vi.stubGlobal('window', { setTimeout: globalThis.setTimeout.bind(globalThis), clearTimeout: globalThis.clearTimeout.bind(globalThis) });
  });
  afterEach(() => vi.unstubAllGlobals());

  it('asks about the whole game on the summary and the move on the board in the review', async () => {
    const { store } = await setup();
    const at = (patch: Partial<AppState>) => coachTarget({ ...store.state, ...patch });
    expect(at({ screen: 'summary' })).toMatchObject({ request: { scope: 'game', gameId: store.state.gameId }, about: { key: 'game' } });
    expect(at({ screen: 'review', ply: 3 })).toMatchObject({
      request: { scope: 'position', ply: 3, fen: store.state.bundle!.positions[2]!.fen_before },
      about: { key: 'ply:3', ply: 3 },
    });
  });

  it('stays away while the user is still looking for the move', async () => {
    const { store } = await setup();
    const s: AppState = { ...store.state, screen: 'review', ply: 3 };
    const retry = (status: string) => ({ ...s, retry: { status } }) as unknown as AppState;
    expect(coachMayAnswer(s)).toBe(true);
    expect(coachMayAnswer(retry('try'))).toBe(false);
    expect(coachMayAnswer(retry('wrong'))).toBe(false);
    expect(coachMayAnswer(retry('correct'))).toBe(true);
    expect(coachMayAnswer({ ...s, guess: {} } as AppState)).toBe(false);
  });

  it('keeps the conversation between moves and names the earlier move in the history', async () => {
    const { store, ctl, coachChat } = await setup();
    ctl.goto(3);
    await flush();
    await ctl.askCoach('Why this move?');
    const label = store.state.coachChat.messages[0]!.about!.label;
    ctl.goto(5);
    await flush();
    expect(store.state.coachChat.messages).toHaveLength(2);
    await ctl.askCoach('And now?');
    expect(coachChat.mock.calls[1]![0]).toMatchObject({ ply: 5, history: [{ content: `(About ${label}) Why this move?` }, { content: 'Answer.' }] });
  });

  it('answers an offered question without a model and hands the answer on to one', async () => {
    const { store, ctl, coachChat } = await setup();
    store.set({ settings: { ...store.state.settings, coach_ai_provider: 'off' } });
    const ply = store.state.bundle!.coach.find((n) => n.replies?.length)!.ply;
    ctl.goto(ply);
    await flush();
    const { replies } = reviewCoachView(store.state, false).builtIn!;
    ctl.tellCoach(replies[0]!);
    expect(coachChat).not.toHaveBeenCalled();
    const [question, told] = store.state.coachChat.messages;
    expect(question!.text).toBe('Why?');
    expect(told!.builtIn!.reply).toEqual(replies[0]);

    store.set({ settings: { ...store.state.settings, coach_ai_provider: 'ollama' } });
    await ctl.askCoach('Could I still hold?');
    expect(coachChat.mock.calls[0]![0].history).toEqual([
      { role: 'user', content: 'Why?', built_in: true },
      { role: 'assistant', content: told!.text, built_in: true },
    ]);
  });

  it('forgets a built-in answer once the move is graded differently', async () => {
    const { store, ctl } = await setup();
    const ply = store.state.bundle!.coach.find((n) => n.replies?.length)!.ply;
    ctl.goto(ply);
    await flush();
    ctl.tellCoach(reviewCoachView(store.state, false).builtIn!.replies[0]!);
    expect(currentTalk(store.state).messages).toHaveLength(2);
    const bundle = store.state.bundle!;
    const analysis = bundle.analysis;
    const plies = analysis.plies.map((p) => p.ply === ply ? { ...p, best_uci: 'a1a8' } : p);
    store.set({ bundle: { ...bundle, analysis: { ...analysis, plies } } });
    expect(currentTalk(store.state).messages).toEqual([]);
    store.set({ bundle: { ...bundle, coach: bundle.coach.map((n) => n.ply === ply ? { ...n, replies: [] } : n) } });
    expect(currentTalk(store.state).messages).toEqual([]);
    store.set({ bundle: { ...bundle, coach: bundle.coach.map((n) => (n.ply === ply ? { ...n, class: 'forced' as const } : n)) } });
    expect(currentTalk(store.state).messages).toEqual([]);
  });

  it('talks about the whole game on the summary and leads to the moves it names', async () => {
    const { store, ctl } = await setup();
    store.set({ screen: 'summary' });
    expect(reviewCoachView(store.state, false).builtIn!.replies, 'games without a talk').toEqual([]);
    const at = store.state.bundle!.game.moves.findIndex((m, _i, all) => all.filter((x) => x.uci === m.uci && x.san === m.san).length === 1);
    const { san, uci } = store.state.bundle!.game.moves[at]!;
    const talk: BuiltInReply[] = [{ question: 'why', answer: [{ kind: 'text', text: 'It turned on ' }, { kind: 'move', san, uci }] }];
    store.set({ bundle: { ...store.state.bundle!, talk } as typeof store.state.bundle });
    ctl.tellCoach(reviewCoachView(store.state, false).builtIn!.replies[0]!);
    expect(reviewCoachView(store.state, false).actions).toEqual([expect.objectContaining({ kind: 'goto', ply: at + 1 })]);
  });

  it('keeps the two apart when asked to, but only while there is a model', async () => {
    const { store, ctl } = await setup();
    ctl.goto(store.state.bundle!.coach.find((n) => n.replies?.length)!.ply);
    await flush();
    const apart = { ...store.state.settings, coach_ai_separate: true };
    expect(reviewCoachView({ ...store.state, settings: apart }, false).builtIn).toBeUndefined();
    expect(reviewCoachView({ ...store.state, settings: { ...apart, coach_ai_provider: 'off' } }, false).builtIn!.replies.length).toBeGreaterThan(0);
  });

  it('has nothing to say while the user is still looking for the move', async () => {
    const { store, ctl } = await setup();
    ctl.goto(store.state.bundle!.coach.find((n) => n.replies?.length)!.ply);
    await flush();
    expect(reviewCoachView({ ...store.state, retry: { status: 'try' } } as unknown as AppState, false).builtIn).toBeUndefined();
  });

  it('drops an answer that arrives after another game was opened', async () => {
    const { store, ctl, games, coachChat } = await setup();
    let finish = (_reply: CoachChatReply) => {};
    coachChat.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    ctl.goto(3);
    await flush();
    const asked = ctl.askCoach('Slow question');
    await ctl.loadGame(games[1]!.id, 1);
    finish(answer('About the first game.'));
    await asked;
    await flush();
    expect(store.state.gameId).toBe(games[1]!.id);
    expect(store.state.coachChat.messages).toEqual([]);
    expect(store.state.coachChat.busy).toBe(false);
  });

  it('offers retry and training for an answer about an error, never by itself', async () => {
    const { store, ctl } = await setup();
    const ply = store.state.bundle!.analysis.plies.find((p) => retryEligible(p.class))!.ply;
    ctl.goto(ply);
    await flush();
    expect(reviewCoachView(store.state, true).starters).toHaveLength(3 - (store.state.bundle!.game.user_color && store.state.bundle!.game.user_color !== (ply % 2 ? 'w' : 'b') ? 1 : 0));
    expect(reviewCoachView(store.state, true).actions).toEqual([]);
    await ctl.askCoach('Why?');
    await flush();
    // In the coach's own card these are its buttons already.
    expect(reviewCoachView(store.state, true).actions.some((a) => a.kind === 'train')).toBe(false);
    store.set({ settings: { ...store.state.settings, coach_ai_separate: true } });
    expect(reviewCoachView(store.state, true).actions).toContainEqual(expect.objectContaining({ kind: 'train', ply }));
    expect(reviewCoachView(store.state, false).actions.some((a) => a.kind === 'train')).toBe(false);
    expect(store.state.retry).toBeNull();
    expect(store.state.training).toEqual({});
  });

  it('offers Show line in builtInActions on a cloud-graded move via effectivePlyPosition', async () => {
    const { store, ctl } = await setup();
    const analysed = store.state.bundle!;
    const target = analysed.analysis.plies.find(
      (p) => retryEligible(p.class) && p.best_uci && p.best_uci !== p.uci,
    )!;
    const ply = target.ply;
    const beforePos = analysed.positions[ply - 1]!;
    const altUci = target.best_uci!;
    const altSan = beforePos.lines[0]?.pv_san[0] ?? altUci;
    const pv = beforePos.lines[0]?.pv.length ? beforePos.lines[0].pv : [altUci];
    const unanalysed = unanalysedBundle(analysed.game);
    expect(hasEngineAnalysis(unanalysed)).toBe(false);

    store.set({
      bundle: unanalysed,
      screen: 'review',
      ply,
      settings: { ...store.state.settings, cloud_evals: true, coach_ai_provider: 'off' },
      cloudGrades: {
        [ply]: {
          analysis: target,
          note: {
            ...analysed.coach[ply - 1]!,
            replies: [
              {
                question: 'look_for',
                about: { san: altSan, uci: altUci, ply },
                answer: [{ kind: 'text', text: 'Prefer ' }, { kind: 'move', san: altSan, uci: altUci }],
              },
            ],
          },
          confirmed: true,
        },
      },
      cloudPreview: {
        [ply - 1]: {
          fen: beforePos.fen_before,
          depth: 24,
          lines: [{ uci: altUci, score: { kind: 'cp', value: 80 }, pv, depth: 24, nodes: null }],
        },
      },
    });

    const viewBefore = reviewCoachView(store.state, false);
    expect(viewBefore.builtIn?.replies).toHaveLength(1);
    ctl.tellCoach(viewBefore.builtIn!.replies[0]!);

    const viewAfter = reviewCoachView(store.state, false);
    expect(viewAfter.actions).toContainEqual({
      kind: 'line',
      fen: beforePos.fen_before,
      line: pv,
      san: altSan,
    });
  });
});
