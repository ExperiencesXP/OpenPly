import { afterEach, describe, expect, it, vi } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import { FixtureSource } from '../data/fixtureSource';
import type { AppSource } from '../data/appTypes';
import type { TrainingAdd } from '../data/puzzleTypes';
import { retryEligible, type ReviewBundle } from '../data/types';
import { computeLayout } from '../logic/layout';
import { formatRoute, parseRoute } from '../logic/router';
import { Controller } from '../state/actions';
import { LiveModel } from '../state/live';
import { Store, initialState, type AppState } from '../state/store';
import { renderCoach } from './coach';
import { renderReviewTools } from './reviewTools';

async function setup() {
  const bundle = await new FixtureSource().getBundle('game-1');
  const error = bundle.analysis.plies.find((p) => p.class === 'blunder')!;
  const state: AppState = { ...initialState(1440, 900), bundle, gameId: bundle.game.id, screen: 'review', ply: error.ply };
  return { bundle, error, state };
}

const card = (state: AppState) => renderCoach(state, true, true, true).html;
const withResult = (state: AppState, result: TrainingAdd | 'busy'): AppState =>
  ({ ...state, training: { [`${state.gameId}:${state.ply}`]: result } });
const added: TrainingAdd = { status: 'added', puzzle_id: 'game:x:1', solver_moves: 1 };

describe('train handoff on the coach card', () => {
  it('is offered inside the coach More menu on a reviewed error, keeping the footer to one row', async () => {
    const { state, error } = await setup();
    const html = card(state);
    const [article, menus] = html.split('</article>') as [string, string];
    expect(article).not.toContain('addToTraining');
    expect(menus).toContain(`data-action="addToTraining" data-ply="${error.ply}"`);
    expect(menus).toContain('Train this position');
    expect(renderReviewTools(state)).not.toContain('addToTraining');
  });

  it('keeps Train in the coach More menu on stacked layout and shows inline confirmation in the body once added', async () => {
    const { state } = await setup();
    const stacked = { ...state, layout: computeLayout(390, 844, false) };
    expect(stacked.layout.mode).toBe('stack');
    const [article, menus] = card(stacked).split('</article>') as [string, string];
    expect(article).toContain('data-action="retry"');
    expect(article).not.toContain('addToTraining');
    expect(menus).toContain('data-action="addToTraining"');
    const [afterBody] = card(withResult(stacked, added)).split('<footer class="coach-actions">') as [string, string];
    expect(afterBody).toContain('class="coach-train-note"');
    expect(afterBody).toContain('data-action="openExercise"');
  });

  it('is not offered on a sound move, without a backend, or while the engine is hidden', async () => {
    const { bundle, state } = await setup();
    const sound = bundle.analysis.plies.find((p) => !retryEligible(p.class))!;
    expect(card({ ...state, ply: sound.ply })).not.toContain('addToTraining');
    expect(renderCoach(state).html).not.toContain('addToTraining');
    expect(card({ ...state, spoilerFree: { side: 'both', revealed: false, choices: {} } })).not.toContain('addToTraining');
  });

  it('reports adding, added and already-added, then links to the exercise', async () => {
    const { state } = await setup();
    expect(card(withResult(state, 'busy'))).toContain('aria-disabled="true"');
    const fresh = card(withResult(state, added));
    expect(fresh).toContain('Added to training');
    expect(fresh).toContain('data-action="openExercise" data-puzzle="game:x:1"');
    expect(fresh).not.toContain('data-action="addToTraining"');
    const again = card(withResult(state, { ...added, status: 'already_there' }));
    expect(again).toContain('Already in training');
    expect(again).toContain('data-action="openExercise"');
  });

  it('says so when the move has no drill', async () => {
    const { state } = await setup();
    const html = card(withResult(state, { status: 'no_solution', puzzle_id: null, solver_moves: 0 }));
    expect(html).toContain('No exercise for this move');
    expect(html).not.toContain('openExercise');
  });

  it('is offered again once a retry is over, but not while it is being tried', async () => {
    const { state, error } = await setup();
    const retry = { ply: error.ply, status: 'try' as const, attempts: 0, hintShown: false, lastWrong: null, solvedWith: null };
    expect(card({ ...state, retry })).not.toContain('addToTraining');
    for (const status of ['solved', 'revealed'] as const) {
      expect(card({ ...state, retry: { ...retry, status } })).toContain(`data-action="addToTraining" data-ply="${error.ply}"`);
    }
  });
});

describe('adding from the review', () => {
  afterEach(() => vi.unstubAllGlobals());

  async function controller(add: AppSource['addTrainingPuzzle']) {
    const { state, error } = await setup();
    const store = new Store(state);
    const source = { addTrainingPuzzle: add, onAnalysisProgress: vi.fn(async () => () => undefined) } as unknown as AppSource;
    const ctl = new Controller(store, source, new LiveModel(source));
    return { ctl, store, key: `${state.gameId}:${error.ply}`, ply: error.ply };
  }

  it('records the result and ignores a second press', async () => {
    const add = vi.fn(async () => added);
    const { ctl, store, key, ply } = await controller(add);
    await Promise.all([ctl.addToTraining(ply), ctl.addToTraining(ply)]);
    await ctl.addToTraining(ply);
    expect(add).toHaveBeenCalledTimes(1);
    expect(store.state.training[key]).toEqual(added);
    ctl.dispose();
  });

  it('offers the button again after a failure', async () => {
    const add = vi.fn(async (): Promise<TrainingAdd> => { throw new Error('disk full'); });
    const { ctl, store, key, ply } = await controller(add);
    await ctl.addToTraining(ply);
    expect(store.state.training[key]).toBeUndefined();
    expect(store.state.toast).toContain('disk full');
    ctl.dispose();
  });
});

describe('the exercise the handoff points at', () => {
  it('is stored by the browser preview, once', async () => {
    const source = new PreviewSource();
    const bundle: ReviewBundle = await source.getBundle('game-1');
    const ply = bundle.analysis.plies.find((p) => p.class === 'blunder')!.ply;
    const first = await source.addTrainingPuzzle('game-1', ply);
    expect(first.status).toBe('added');
    expect((await source.addTrainingPuzzle('game-1', ply)).status).toBe('already_there');
    const stored = await source.listPuzzles({ source: 'game', limit: 1000 });
    expect(stored.map((p) => p.id)).toContain(first.puzzle_id);
  });

  it('has a route that survives a reload', () => {
    const route = { name: 'train', section: 'puzzles', puzzleId: 'game:chesscom:123:16', rating: 1432 } as const;
    expect(parseRoute(formatRoute(route))).toEqual(route);
    expect(parseRoute('#/train/puzzles')).toEqual({ name: 'train', section: 'puzzles' });
    expect(parseRoute('#/train/practice?puzzle=game:a:1')).toEqual({ name: 'train', section: 'practice' });
  });
});
