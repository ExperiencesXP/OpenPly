import { describe, expect, it } from 'vitest';
import { formatRoute, parseRoute, routeFromDeepLink, sameRoute, withoutReplayFlag } from './router';

describe('insights views', () => {
  it('gives each view an address, keeps the plain one for the overview and forgives unknown views', () => {
    expect(formatRoute({ name: 'insights' })).toBe('#/insights');
    for (const view of ['openings', 'tactics', 'time', 'progress'] as const) {
      expect(formatRoute({ name: 'insights', view })).toBe(`#/insights/${view}`);
      expect(parseRoute(`#/insights/${view}`)).toEqual({ name: 'insights', view });
    }
    expect(parseRoute('#/insights')).toEqual({ name: 'insights' });
    expect(parseRoute('#/insights/overview')).toEqual({ name: 'insights' });
    expect(parseRoute('#/insights/nope')).toEqual({ name: 'insights' });
  });
});

describe('route <-> hash', () => {
  it('round-trips every route', () => {
    for (const hash of ['#/library', '#/import', '#/settings', '#/train', '#/train/puzzles', '#/review/chesscom%3A123', '#/import?source=lichess&user=thibault', '#/library?player=brile50']) {
      expect(formatRoute(parseRoute(hash))).toBe(hash);
    }
  });

  it('round-trips an archived player identity and rejects unknown platforms', () => {
    const route = { name: 'player', platform: 'otb', username: 'A. Chess/Player' } as const;
    expect(parseRoute(formatRoute(route))).toEqual(route);
    expect(parseRoute('#/player/random/someone')).toEqual({ name: 'library' });
    expect(parseRoute('#/player/lichess')).toEqual({ name: 'library' });
  });

  it('round-trips an opening profile name, punctuation included', () => {
    const route = { name: 'opening', opening: "Queen's Gambit Declined: Exchange Variation, Positional Line / 5.Bf4?" } as const;
    expect(parseRoute(formatRoute(route))).toEqual(route);
    expect(parseRoute('#/opening/')).toEqual({ name: 'library' });
    expect(parseRoute('#/opening/%20')).toEqual({ name: 'library' });
  });

  it('round-trips a saved drill address in Practice', () => {
    const route = { name: 'train', section: 'practice', repertoireId: 'repertoire:pgn:vs-rival' } as const;
    expect(parseRoute(formatRoute(route))).toEqual(route);
    expect(parseRoute('#/train/puzzles?repertoire=test')).toEqual({ name: 'train', section: 'puzzles' });
  });

  it('carries an optional FEN on the analysis route', () => {
    const fen = 'r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3';
    expect(parseRoute('#/analysis')).toEqual({ name: 'analysis' });
    expect(parseRoute(formatRoute({ name: 'analysis', fen }))).toEqual({ name: 'analysis', fen });
  });

  it('carries an optional ply on the review route and round-trips it', () => {
    expect(parseRoute('#/review/chesscom%3A123?ply=16')).toEqual({ name: 'review', gameId: 'chesscom:123', ply: 16 });
    expect(formatRoute({ name: 'review', gameId: 'chesscom:123', ply: 16 })).toBe('#/review/chesscom%3A123?ply=16');
    expect(formatRoute(parseRoute('#/review/lichess%3Aabc?ply=0'))).toBe('#/review/lichess%3Aabc?ply=0');
    // A plain link has no ply, so the review still starts at the start position.
    expect(parseRoute('#/review/chesscom%3A123')).toEqual({ name: 'review', gameId: 'chesscom:123' });
    expect(formatRoute({ name: 'review', gameId: 'chesscom:123' })).toBe('#/review/chesscom%3A123');
  });

  it('carries the spoiler-free replay on the review route, with or without a ply', () => {
    const route = { name: 'review', gameId: 'chesscom:123', spoilerFree: true } as const;
    expect(formatRoute(route)).toBe('#/review/chesscom%3A123?spoiler-free=1');
    expect(parseRoute(formatRoute(route))).toEqual(route);
    expect(parseRoute(formatRoute({ ...route, ply: 4 }))).toEqual({ ...route, ply: 4 });
    expect(parseRoute('#/review/g1?spoiler-free=0')).toEqual({ name: 'review', gameId: 'g1' });
  });

  it('drops the spoiler-free request once the replay is shown, keeping the rest of the route', () => {
    const shown = withoutReplayFlag({ name: 'review', gameId: 'g1', ply: 4, spoilerFree: true });
    expect(formatRoute(shown)).toBe('#/review/g1?ply=4');
    const other = { name: 'library' } as const;
    expect(withoutReplayFlag(other)).toBe(other);
  });

  it('ignores a ply that is not a small non-negative integer', () => {
    for (const bad of ['-1', 'x', '1.5', '', '99999', '3;4']) {
      expect(parseRoute(`#/review/g1?ply=${bad}`)).toEqual({ name: 'review', gameId: 'g1' });
    }
  });

  it('treats the same game at another ply as another route', () => {
    expect(sameRoute({ name: 'review', gameId: 'g', ply: 4 }, { name: 'review', gameId: 'g', ply: 4 })).toBe(true);
    expect(sameRoute({ name: 'review', gameId: 'g', ply: 4 }, { name: 'review', gameId: 'g' })).toBe(false);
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

  it('sends player links to platform-specific player pages', () => {
    expect(routeFromDeepLink({ kind: 'insights' })).toEqual({ name: 'insights' });
    expect(routeFromDeepLink({ kind: 'player', platform: 'lichess', username: 'thibault' })).toEqual({ name: 'player', platform: 'lichess', username: 'thibault' });
  });

  it('compares routes by their address and pasted PGN', () => {
    expect(sameRoute({ name: 'library' }, { name: 'library' })).toBe(true);
    expect(sameRoute({ name: 'import', pgn: 'a' }, { name: 'import', pgn: 'b' })).toBe(false);
    expect(sameRoute({ name: 'library' }, { name: 'settings' })).toBe(false);
  });
});
