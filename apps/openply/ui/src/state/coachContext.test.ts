import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoachChatReply, CoachChatRequest } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import { retryEligible } from '../data/types';
import { Controller } from './actions';
import { coachMayAnswer, coachTarget, reviewCoachView } from './coachContext';
import { LiveModel } from './live';
import { initialState, Store, type AppState } from './store';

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
    expect(reviewCoachView(store.state, true).actions).toContainEqual(expect.objectContaining({ kind: 'train', ply }));
    expect(reviewCoachView(store.state, false).actions.some((a) => a.kind === 'train')).toBe(false);
    expect(store.state.retry).toBeNull();
    expect(store.state.training).toEqual({});
  });
});
