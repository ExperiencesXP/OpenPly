import { describe, expect, it } from 'vitest';
import { formatRoute, parseRoute, routeFromDeepLink, sameRoute } from './router';

describe('route <-> hash', () => {
  it('round-trips every route', () => {
    for (const hash of ['#/library', '#/import', '#/settings', '#/train', '#/train/puzzles', '#/review/chesscom%3A123', '#/import?source=lichess&user=thibault', '#/library?player=brile50']) {
      expect(formatRoute(parseRoute(hash))).toBe(hash);
    }
  });

  it('canonicalises the legacy Puzzles hash to Train', () => {
    expect(parseRoute('#/puzzles')).toEqual({ name: 'train', section: 'puzzles' });
    expect(formatRoute(parseRoute('#/puzzles'))).toBe('#/train/puzzles');
  });

  it('keeps game ids with colons and slashes intact', () => {
    expect(parseRoute('#/review/chesscom:123')).toEqual({ name: 'review', gameId: 'chesscom:123' });
    expect(parseRoute('#/review/a%2Fb')).toEqual({ name: 'review', gameId: 'a/b' });
  });

  it('falls back to the library for nonsense and empty hashes', () => {
    expect(parseRoute('')).toEqual({ name: 'library' });
    expect(parseRoute('#/nope')).toEqual({ name: 'library' });
    expect(parseRoute('#/review')).toEqual({ name: 'library' });
    expect(parseRoute('#/import?source=evil&user=')).toEqual({ name: 'import' });
  });

  it('survives a malformed percent escape', () => {
    expect(parseRoute('#/review/%E0%A4%A')).toEqual({ name: 'review', gameId: '%E0%A4%A' });
  });
});

describe('deep links', () => {
  it('opens game and review links in the review', () => {
    expect(routeFromDeepLink({ kind: 'review', game_id: 'lichess:abc' })).toEqual({ name: 'review', gameId: 'lichess:abc' });
  });

  it('pre-fills the import page from import and open links', () => {
    expect(routeFromDeepLink({ kind: 'import', source: 'chesscom', user: 'hikaru' })).toEqual({ name: 'import', source: 'chesscom', user: 'hikaru' });
    expect(routeFromDeepLink({ kind: 'import', source: 'otb' })).toEqual({ name: 'import' });
    expect(routeFromDeepLink({ kind: 'open', pgn: '1. e4 e5' })).toEqual({ name: 'import', pgn: '1. e4 e5' });
  });

  it('opens Train sections and keeps the legacy Puzzles link working', () => {
    expect(routeFromDeepLink({ kind: 'train' })).toEqual({ name: 'train' });
    expect(routeFromDeepLink({ kind: 'train', section: 'puzzles' })).toEqual({ name: 'train', section: 'puzzles' });
    expect(routeFromDeepLink({ kind: 'train', section: 'practice' })).toEqual({ name: 'train', section: 'practice' });
  });

  it('sends the insights link to the Insights screen and player links to the library', () => {
    expect(routeFromDeepLink({ kind: 'insights' })).toEqual({ name: 'insights' });
    expect(routeFromDeepLink({ kind: 'player', platform: 'lichess', username: 'thibault' })).toEqual({ name: 'library', player: 'thibault' });
  });

  it('compares routes by their address and pasted PGN', () => {
    expect(sameRoute({ name: 'library' }, { name: 'library' })).toBe(true);
    expect(sameRoute({ name: 'import', pgn: 'a' }, { name: 'import', pgn: 'b' })).toBe(false);
    expect(sameRoute({ name: 'library' }, { name: 'settings' })).toBe(false);
  });
});
