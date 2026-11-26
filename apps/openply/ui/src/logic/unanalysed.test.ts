import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { hasEngineAnalysis, unanalysedBundle } from './unanalysed';
import { initialState, Store } from '../state/store';
import { displayedScore, moveRows, totalPlies } from '../state/selectors';
import { boardModel } from '../state/boardModel';

describe('unanalysed review bundle', () => {
  it('keeps every move explorable without inventing grades or engine values', async () => {
    const game = await new FixtureSource().getGame('game-1');
    const bundle = unanalysedBundle(game);
    const store = new Store({ ...initialState(1440, 900), bundle, screen: 'review', ply: 1 });
    const s = store.state;

    expect(hasEngineAnalysis(bundle)).toBe(false);
    expect(bundle.analysis.plies).toEqual([]);
    expect(bundle.positions).toHaveLength(game.moves.length);
    expect(bundle.positions.every((position) => position.lines.length === 0 && position.depth === 0)).toBe(true);
    expect(totalPlies(s)).toBe(game.moves.length);
    expect(moveRows(s)[0]?.w?.san).toBe(game.moves[0]?.san);
    expect(displayedScore(s)).toBeNull();
    expect(boardModel(s).badge).toBeNull();
    expect(boardModel(s).lastMove).toEqual(['e2', 'e4']);
    expect(boardModel(s).mode).toBe('explore');
    expect(bundle.summaryLine[0]).toEqual({ kind: 'text', text: 'No engine analysis yet' });
  });
});
