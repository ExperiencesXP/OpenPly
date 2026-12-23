import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { unanalysedBundle } from '../logic/unanalysed';
import { initialState, type AppState } from '../state/store';
import { pendingBarModel, renderAnalysisPending } from './analysisPending';

async function state(over: Partial<AppState> = {}): Promise<AppState> {
  const game = await new FixtureSource().getGame('game-1');
  const bundle = unanalysedBundle(game);
  return {
    ...initialState(1440, 900),
    gameId: game.id,
    bundle,
    screen: 'review',
    pending: { id: game.id, game, phase: 'queued', message: null, progress: null },
    ...over,
  };
}

describe('pending analysis bar', () => {
  it('shows the queue position and a Prioritise action without blocking the review', async () => {
    const s = await state({
      analysisQueue: {
        paused: false,
        active: { id: 'other', target: 'deep', positions: 80, firstRung: 0 },
        queued: [
          { id: 'first', target: 'deep', positions: 80, firstRung: 0 },
          { id: 'game-1', target: 'deep', positions: 80, firstRung: 0 },
          { id: 'last', target: 'deep', positions: 80, firstRung: 0 },
        ],
        queuedCount: 3,
        msPerPosition: [null, null, null],
      },
    });
    expect(pendingBarModel(s)).toMatchObject({ queuePosition: 2, queueCount: 3, prioritise: true });
    const html = renderAnalysisPending(s);
    expect(html).toContain('No engine analysis yet');
    expect(html).toContain('Queue position 2 of 3');
    expect(html).toContain('data-action="prioritiseAnalysis"');
    expect(html).not.toContain('Waiting for the engine');
  });

  it('shows real position progress, pass depth and a measured ETA', async () => {
    const game = await new FixtureSource().getGame('game-1');
    const s = await state({
      pending: {
        id: game.id,
        game,
        phase: 'running',
        message: null,
        progress: { gameId: game.id, pass: 0, index: 11, total: 40, depth: 12, status: 'running', passes: 2 },
      },
      analysisQueue: { paused: false, active: null, queued: [], queuedCount: 0, msPerPosition: [500, null, null] },
    });
    expect(pendingBarModel(s)).toMatchObject({ done: 12, total: 40, percent: 30, eta: '14s' });
    const html = renderAnalysisPending(s);
    expect(html).toContain('12 / 40 positions');
    expect(html).toContain('depth 12');
    expect(html).toContain('pass 1 of 2');
    expect(html).toContain('ETA 14s');
    expect(html).toContain('aria-valuenow="30"');
  });

  it('says when the pause holds the game and what Prioritise will do', async () => {
    const entry = { id: 'game-1', target: 'deep' as const, positions: 80, firstRung: 0 };
    const paused = { paused: true, active: null, queued: [entry], queuedCount: 1, msPerPosition: [null, null, null] };
    const s = await state({ analysisQueue: paused });
    const html = renderAnalysisPending(s);
    expect(html).toContain('Queue paused · position 1 of 1');
    expect(html).toContain('the rest of the queue stays paused');
    s.settings = { ...s.settings, queue_prioritise_paused: 'wait' };
    expect(renderAnalysisPending(s)).toContain('Move this game to the front');

    // Stopped halfway: offered as long as it does something, and not once the game runs again.
    const pending = {
      ...s.pending!,
      phase: 'running' as const,
      progress: { gameId: 'game-1', pass: 0, index: 11, total: 40, depth: 12, status: 'running' as const, passes: 2 },
    };
    const halfway = { ...s, pending, analysisQueue: { ...paused, active: entry, queued: [], queuedCount: 0 } };
    expect(pendingBarModel(halfway)).toMatchObject({ held: true, prioritise: false });
    halfway.settings = { ...s.settings, queue_prioritise_paused: 'run' };
    expect(pendingBarModel(halfway)).toMatchObject({ held: true, prioritise: true });
    expect(renderAnalysisPending(halfway)).toContain('Queue paused · 12 / 40 positions done');
    const released = { ...halfway, analysisQueue: { ...halfway.analysisQueue, letThrough: ['game-1'] } };
    expect(pendingBarModel(released)).toMatchObject({ held: false, prioritise: false });
  });

  it('stays hidden when there is no pending game', async () => {
    const s = await state({ pending: null });
    expect(renderAnalysisPending(s)).toBe('');
  });
});
