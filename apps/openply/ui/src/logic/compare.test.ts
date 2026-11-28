import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { activeCandidate, buildCompareState, jumpCandidate, selectCandidate, stepCandidate } from './compare';

describe('compare candidate moves', () => {
  it('shows played move and engine alternatives side by side with independent playback cursors', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const blunder = bundle.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake');
    expect(blunder).toBeDefined();
    const ply = blunder!.ply;

    const state = buildCompareState(bundle, ply);
    expect(state).not.toBeNull();
    expect(state!.candidates.length).toBeGreaterThanOrEqual(2);
    const played = state!.candidates.find((c) => c.kind === 'played')!;
    const eng1 = state!.candidates.find((c) => c.kind === 'engine')!;
    expect(played.fens[0]).toBe(state!.rootFen);
    expect(played.fens[0]).toBe(eng1.fens[0]);
    expect(played.idx).toBe(1);
    expect(eng1.idx).toBe(1);

    // Step played forward without changing engine-1's cursor
    let next = stepCandidate(state!, played.id, 1);
    const playedAfter = next.candidates.find((c) => c.id === played.id)!;
    const eng1After = next.candidates.find((c) => c.id === eng1.id)!;
    expect(playedAfter.idx).toBe(Math.min(2, played.ucis.length));
    expect(eng1After.idx).toBe(1);
    expect(activeCandidate(next).id).toBe(played.id);

    // Select and jump engine-1 independently
    next = selectCandidate(next, eng1.id);
    next = jumpCandidate(next, eng1.id, 0);
    expect(activeCandidate(next).id).toBe(eng1.id);
    expect(next.candidates.find((c) => c.id === eng1.id)!.idx).toBe(0);
    expect(next.candidates.find((c) => c.id === played.id)!.idx).toBe(playedAfter.idx);
  });
});
