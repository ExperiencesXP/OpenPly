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

  it('stays hidden when there is no pending game', async () => {
    const s = await state({ pending: null });
    expect(renderAnalysisPending(s)).toBe('');
  });
});
