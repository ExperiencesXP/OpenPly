import { describe, expect, it } from 'vitest';
import type { Game, GameAnalysis, MoveClass, PlyAnalysis } from '../data/types';
import { collectStops, sessionQuery, sessionTitle, stepSession, type ReviewSession } from './session';

const analysis = (classes: MoveClass[]): GameAnalysis =>
  ({
    plies: classes.map((cls, i) => ({ ply: i + 1, color: i % 2 ? 'b' : 'w', class: cls, san: `m${i + 1}` }) as PlyAnalysis),
  }) as GameAnalysis;

const row = (id: string, user_color: 'w' | 'b' | null) => ({
  id,
  user_color,
  title: id,
  white: { name: `${id}-white`, rating: null, title: null },
  black: { name: `${id}-black`, rating: null, title: null },
});

const game = { opening: { eco: 'B20', name: 'Sicilian Defense', book_plies: 2 }, time_control: { speed: 'rapid' } } as unknown as Game;

describe('review across games', () => {
  it('collects only the owner’s moves of the chosen kind, game by game', () => {
    const stops = collectStops(
      [
        { row: row('g1', 'w'), analysis: analysis(['best', 'blunder', 'blunder', 'mistake', 'miss']) },
        { row: row('g2', 'b'), analysis: analysis(['blunder', 'blunder']) },
        { row: row('g3', null), analysis: analysis(['blunder']) },
      ],
      'blunders',
    );
    expect(stops.map((s) => `${s.gameId}:${s.ply}`)).toEqual(['g1:3', 'g2:2']);
    expect(stops[0]!.opponent).toBe('vs g1-black');
  });

  it('"mistakes and worse" includes misses and blunders', () => {
    const stops = collectStops([{ row: row('g1', 'w'), analysis: analysis(['mistake', 'x' as MoveClass, 'miss', 'y' as MoveClass, 'blunder', 'inaccuracy', 'inaccuracy']) }], 'errors');
    expect(stops.map((s) => s.cls)).toEqual(['mistake', 'miss', 'blunder']);
  });

  it('scopes the library query to this game’s opening or speed', () => {
    expect(sessionQuery({ kind: 'blunders', scope: 'recent' }, game)).toEqual({ analysed_only: true, sort: 'newest_first', limit: 25 });
    expect(sessionQuery({ kind: 'blunders', scope: 'opening' }, game).opening_eco).toBe('B20');
    expect(sessionQuery({ kind: 'blunders', scope: 'speed' }, game).speed).toBe('rapid');
    expect(sessionTitle({ kind: 'errors', scope: 'opening' }, game)).toBe('Mistakes and worse · B20');
  });

  it('steps within the session and stops at either end', () => {
    const session = { index: 0, stops: [{}, {}, {}] } as unknown as ReviewSession;
    expect(stepSession(session, -1)).toBeNull();
    expect(stepSession(session, 2)!.index).toBe(2);
    expect(stepSession({ ...session, index: 2 }, 1)).toBeNull();
    expect(stepSession(session, 0)!.index).toBe(0);
  });
});
