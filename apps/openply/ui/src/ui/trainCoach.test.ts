import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { FixtureSource } from '../data/fixtureSource';
import { DEFAULT_SETTINGS, type ReviewBundle, type ReviewSettings } from '../data/types';
import type { CoachChatState, CoachChatView } from '../logic/coachChat';
import { TrainCoachPanel } from './trainCoach';

type Update = [CoachChatState, ReviewSettings, boolean, CoachChatView];
const drawn: Update[] = [];
let callbacks: { tell(reply: unknown): void; clear(): void };
vi.mock('./coachChat', () => ({
  CoachChatDrawer: class {
    constructor(_host: unknown, given: typeof callbacks) { callbacks = given; }
    update(...args: Update) { drawn.push(args); }
  },
}));
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('the coach after an exercise', () => {
  let bundle: ReviewBundle;
  let ply: number;
  beforeEach(async () => {
    drawn.length = 0;
    bundle = await new FixtureSource().getBundle('game-1');
    ply = bundle.coach.find((n) => n.class === 'blunder')!.ply;
    bundle = { ...bundle, coach: bundle.coach.map((n) => ({ ...n, replies: [{ question: 'why', answer: [{ kind: 'text', text: 'It hangs a piece.' }] }] })) };
  });
  afterEach(() => vi.restoreAllMocks());

  const panel = (settings: Partial<ReviewSettings> = {}, getBundle = vi.fn(async () => bundle)) => {
    const coach = new TrainCoachPanel({} as HTMLElement, { source: { getBundle } as unknown as AppSource, getSettings: () => ({ ...DEFAULT_SETTINGS, ...settings }), go: vi.fn() });
    return { coach, getBundle };
  };
  const exercise = (over = {}) => ({ key: 'a', fen: bundle.positions[ply - 1]!.fen_before, solution: ['e2e4'], solved: true, gameId: 'game-1', ply, ...over });

  it('starts with what it said about the move in the game, without a model', async () => {
    const { coach } = panel();
    coach.show(exercise());
    await flush();
    const [state, , , view] = drawn.at(-1)!;
    expect(state.messages).toHaveLength(1);
    expect(state.messages[0]!.about!.label).toContain(bundle.game.moves[ply - 1]!.san);
    expect(view.builtIn!.replies).toHaveLength(1);
    callbacks.tell(view.builtIn!.replies[0]);
    expect(drawn.at(-1)![0].messages.map((m) => m.text).slice(1)).toEqual(['Why?', 'It hangs a piece.']);
    callbacks.clear();
    expect(drawn.at(-1)![0].messages, 'the note stays').toHaveLength(1);
  });

  it('has nothing built in for another position, a puzzle without a game, or a game that is gone', async () => {
    const gone = vi.fn(async () => { throw new Error('gone'); });
    for (const [over, load] of [[{ fen: '8/8/8/8/8/8/8/K1k5 w - - 0 1' }, undefined], [{ gameId: null }, undefined], [{}, gone]] as const) {
      const { coach } = panel({}, load as never);
      coach.show(exercise(over));
      await flush();
      expect(drawn.at(-1)![0].messages).toEqual([]);
      expect(drawn.at(-1)![3].builtIn).toBeUndefined();
    }
  });

  it('drops a note that arrives after the next exercise began', async () => {
    let finish = (_b: ReviewBundle) => {};
    const { coach } = panel({}, vi.fn(() => new Promise<ReviewBundle>((resolve) => { finish = resolve; })));
    coach.show(exercise());
    coach.show(exercise({ key: 'b', gameId: null }));
    finish(bundle);
    await flush();
    expect(drawn.at(-1)![0].messages).toEqual([]);
  });

  it('stays the model’s own chat when the two are kept apart', async () => {
    const { coach } = panel({ coach_ai_provider: 'ollama', coach_ai_separate: true });
    coach.show(exercise());
    await flush();
    expect(drawn.at(-1)![0].messages).toEqual([]);
    expect(drawn.at(-1)![3].builtIn).toBeUndefined();
  });
});
