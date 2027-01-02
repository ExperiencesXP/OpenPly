import { clockHistory } from './insightsTime';
import { describe, expect, it } from 'vitest';
import type { AnalysisProgress } from '../data/appTypes';
import type { Claim, InsightsReport, OpeningRow, SplitRow } from '../data/insightsTypes';
import {
  ALL_OPENINGS,
  AnalyseQueue,
  DEFAULT_INSIGHTS_FILTERS,
  DEFAULT_OPENING_SORT,
  PERIODS,
  activeInsightsFilters,
  analysedShare,
  claimCounts,
  claimView,
  formatEffect,
  formatImpact,
  formatInterval,
  formatN,
  gamesUntilGate,
  leastAccurateGames,
  matchesClaimFilter,
  needsMoreText,
  nextSort,
  openingResults,
  sortOpenings,
  splitGames,
  viewKind,
  wireFilter,
} from './insightsModel';
import { inPeriod } from './insightsTime';

const NOW = 1_800_000_000_000;

function claim(over: Partial<Claim> = {}): Claim {
  return {
    id: 'openings:result:w:x',
    family: 'openings',
    kind: 'weakness',
    status: 'established',
    basis: 'tested',
    title: 't',
    body: 'b',
    action: 'a',
    n: 40,
    n_unit: 'games',
    needs_more: 0,
    unit: 'share',
    effect: -0.3,
    ci_low: -0.5,
    ci_high: -0.1,
    baseline: 0.55,
    value: 0.25,
    p_value: 0.001,
    q_value: 0.01,
    impact: null,
    game_ids: ['a'],
    example_ids: ['a'],
    first_game_at: 1,
    last_game_at: 2,
    focus_rank: null,
    ...over,
  };
}

function row(name: string, over: Partial<OpeningRow> = {}): OpeningRow {
  return {
    color: 'w',
    name,
    family: over.family ?? name,
    variation: over.variation ?? null,
    eco: null,
    games: 10,
    wins: 5,
    draws: 0,
    losses: 5,
    score: 0.5,
    score_low: 0.2,
    score_high: 0.8,
    opening_accuracy: 80,
    analysed: 5,
    game_ids: [],
    example_ids: [],
    ...over,
  };
}

describe('wireFilter', () => {
  it('maps the screen filters to the command filter', () => {
    expect(wireFilter(DEFAULT_INSIGHTS_FILTERS, NOW, -60)).toEqual({
      speed: null,
      color: null,
      platform: null,
      since_ms: null,
      tz_offset_min: -60,
    });
    const w = wireFilter({ speed: 'blitz', colour: 'b', period: '90d' }, NOW, 300);
    expect(w.speed).toBe('blitz');
    expect(w.color).toBe('b');
    expect(w.since_ms).toBe(NOW - 90 * 86_400_000);
    expect(w.tz_offset_min).toBe(300);
  });

  it('keeps the first and last day of a calendar period for games with only a date', () => {
    const march = wireFilter({ ...DEFAULT_INSIGHTS_FILTERS, period: 'month-2024-3' }, NOW);
    expect(march).toMatchObject({ date_only_from: Date.UTC(2024, 2, 1), date_only_to: Date.UTC(2024, 2, 31) });
    expect(wireFilter({ ...DEFAULT_INSIGHTS_FILTERS, period: 'year-2024' }, NOW))
      .toMatchObject({ date_only_from: Date.UTC(2024, 0, 1), date_only_to: Date.UTC(2024, 11, 31) });
    // West of UTC the local month starts after midnight UTC of its first day.
    const west = { ...march, since_ms: Date.UTC(2024, 2, 1, 5), until_ms: Date.UTC(2024, 3, 1, 4) - 1 };
    expect(inPeriod(Date.UTC(2024, 2, 1), west)).toBe(true);
    expect(inPeriod(Date.UTC(2024, 3, 1), west)).toBe(false);
    expect(inPeriod(Date.UTC(2024, 2, 1, 4), west)).toBe(false);
  });

  it('offers the past day as the shortest period, filtering to the last 24 hours', () => {
    expect(PERIODS.map((p) => p.key)).toEqual(['all', '1d', '3d', '7d', '30d', '90d', '365d']);
    expect(PERIODS.find((p) => p.key === '1d')?.label).toBe('Past day');
    expect(wireFilter({ ...DEFAULT_INSIGHTS_FILTERS, period: '1d' }, NOW, 0).since_ms).toBe(NOW - 86_400_000);
    expect(activeInsightsFilters({ ...DEFAULT_INSIGHTS_FILTERS, period: '1d' })).toBe(1);
  });
});

describe('viewKind', () => {
  const base = { archive_total: 10, games_considered: 10, games_analysed: 10 };
  it('names every state of the screen', () => {
    expect(viewKind(null, true, null)).toBe('loading');
    expect(viewKind(null, false, 'boom')).toBe('error');
    expect(viewKind({ ...base, archive_total: 0, games_considered: 0, games_analysed: 0 } as never, false, null)).toBe('empty-archive');
    expect(viewKind({ ...base, games_considered: 0, games_analysed: 0 } as never, false, null)).toBe('no-match');
    expect(viewKind({ ...base, games_analysed: 0 } as never, false, null)).toBe('nothing-analysed');
    expect(viewKind(base as never, false, null)).toBe('ready');
  });
  it('keeps showing the last report when a refresh fails', () => {
    expect(viewKind(base as never, false, 'boom')).toBe('ready');
  });
});

describe('analysed counts', () => {
  it('reports share and how many are missing', () => {
    expect(analysedShare({ games_analysed: 142, games_considered: 312 })).toEqual({ analysed: 142, total: 312, percent: 46, missing: 170 });
    expect(analysedShare({ games_analysed: 0, games_considered: 0 }).percent).toBe(0);
  });
  it('counts the games still needed for the first established claim', () => {
    expect(gamesUntilGate({ games_analysed: 8, min_established_n: 20 })).toBe(12);
    expect(gamesUntilGate({ games_analysed: 30, min_established_n: 20 })).toBe(0);
  });
});

describe('claim wording', () => {
  it('formats the effect and interval in the claim unit', () => {
    expect(formatEffect(claim())).toBe('\u221230 pts');
    expect(formatInterval(claim())).toBe('95% interval \u221250 to \u221210 pts');
    const acc = claim({ unit: 'accuracy_points', effect: -9.4, ci_low: -13, ci_high: -5.8 });
    expect(formatEffect(acc)).toBe('\u22129.4 acc');
    expect(formatInterval(acc)).toBe('95% interval \u221213.0 to \u22125.8 acc');
  });
  it('shows counted facts as plain shares and drops intervals that are not intervals', () => {
    const d = claim({ basis: 'descriptive', effect: 0.42, ci_low: 0.3, ci_high: 0.55, baseline: null });
    expect(formatEffect(d)).toBe('42%');
    expect(formatInterval(d)).toBe('95% interval 30% to 55%');
    expect(formatInterval(claim({ unit: 'rating_points', basis: 'descriptive', effect: 80, ci_low: 80, ci_high: 80 }))).toBeNull();
  });
  it('says how big the sample is, and how many more an emerging claim needs', () => {
    expect(formatN(claim())).toBe('40 games');
    expect(formatN(claim({ n: 1 }))).toBe('1 game');
    const established = { min_established_n: 20 };
    expect(needsMoreText(claim({ status: 'emerging', n: 8, needs_more: 12 }), established)).toBe('12 more games needed before this can be established');
    expect(needsMoreText(claim({ status: 'emerging', n: 19, needs_more: 1, n_unit: 'losses' }), established)).toBe('1 more loss needed before this can be established');
    expect(needsMoreText(claim({ status: 'emerging', n: 20, needs_more: 10, n_unit: 'blunders' }), established)).toBe('10 more games needed before this can be established');
    expect(needsMoreText(claim({ status: 'emerging', n: 12, needs_more: 14, n_unit: 'blunders' }), established)).toBe('14 more games needed before this can be established');
    expect(needsMoreText(claim(), established)).toBeNull();
  });
  it('rounds the rating impact honestly', () => {
    expect(formatImpact(43.2)).toBe('about +45 rating');
    expect(formatImpact(6.4)).toBe('about +6 rating');
    expect(formatImpact(0.2)).toBe('about +1 rating');
    expect(formatImpact(0)).toBeNull();
    expect(formatImpact(null)).toBeNull();
  });
});

describe('claim filters', () => {
  const claims = [
    claim({ id: 'a' }),
    claim({ id: 'b', kind: 'strength' }),
    claim({ id: 'c', status: 'resolved' }),
    claim({ id: 'd', kind: 'strength', status: 'emerging' }),
  ];
  it('splits weaknesses, strengths and resolved ones', () => {
    expect(claims.filter((c) => matchesClaimFilter(c, 'weakness')).map((c) => c.id)).toEqual(['a']);
    expect(claims.filter((c) => matchesClaimFilter(c, 'strength')).map((c) => c.id)).toEqual(['b', 'd']);
    expect(claims.filter((c) => matchesClaimFilter(c, 'resolved')).map((c) => c.id)).toEqual(['c']);
    expect(claimCounts(claims)).toEqual({ all: 4, weakness: 1, strength: 2, resolved: 1 });
  });
});

describe('opening table sorting', () => {
  const rows = [row('B', { games: 30, score: 0.4 }), row('A', { games: 12, score: 0.7, opening_accuracy: null }), row('C', { games: 12, score: 0.55, color: 'b' })];
  it('sorts by the chosen key and keeps missing values last', () => {
    expect(sortOpenings([...rows], { key: 'games', dir: 'desc' }, '').map((r) => r.name)).toEqual(['B', 'A', 'C']);
    expect(sortOpenings([...rows], { key: 'score', dir: 'asc' }, '').map((r) => r.name)).toEqual(['B', 'C', 'A']);
    expect(sortOpenings([...rows], { key: 'accuracy', dir: 'desc' }, '').map((r) => r.name)).toEqual(['B', 'C', 'A']);
    expect(sortOpenings([...rows], { key: 'name', dir: 'asc' }, '').map((r) => r.name)).toEqual(['A', 'B', 'C']);
  });
  it('filters by colour', () => {
    expect(sortOpenings([...rows], { key: 'name', dir: 'asc' }, 'b').map((r) => r.name)).toEqual(['C']);
  });
  it('flips direction on the same key and starts names ascending, numbers descending', () => {
    expect(nextSort({ key: 'games', dir: 'desc' }, 'games')).toEqual({ key: 'games', dir: 'asc' });
    expect(nextSort({ key: 'games', dir: 'desc' }, 'name')).toEqual({ key: 'name', dir: 'asc' });
    expect(nextSort({ key: 'name', dir: 'asc' }, 'score')).toEqual({ key: 'score', dir: 'desc' });
  });
  it('includes games without an opening name in the other-games baseline', () => {
    const french = row('French', { games: 10, wins: 6, draws: 0, losses: 4, score: 0.6 });
    const reti = row('Réti', { games: 4, wins: 1, draws: 0, losses: 3, score: 0.25 });
    // 10 French + 4 Réti + 6 unnamed White games (5 wins, 1 loss) = 20 White games, 12 wins.
    const splits: SplitRow[] = [{
      dimension: 'color', key: 'w', label: 'White',
      games: 20, wins: 12, draws: 0, losses: 8, score: 0.6, score_low: 0.4, score_high: 0.8, accuracy: null,
    }];
    const { results } = openingResults([french, reti], DEFAULT_OPENING_SORT, '', ALL_OPENINGS, splits);
    const frenchResult = results.find((x) => x.row.name === 'French')!;
    // Other White games = 4 Réti (1 pt) + 6 unnamed (5 pts) = 10 games, 6 pts = 60%.
    expect(frenchResult.comparison).toEqual({ games: 10, score: 0.6 });
  });
});

describe('AnalyseQueue', () => {
  const ids = Array.from({ length: 10 }, (_, i) => `g${i}`);
  const done = (id: string, status: AnalysisProgress['status'] = 'complete'): AnalysisProgress => ({ gameId: id, pass: 3, total: 40, depth: 24, status });

  it('never has more than three games waiting and refills as games finish', () => {
    const requested: string[] = [];
    const q = new AnalyseQueue(ids, async (id) => {
      requested.push(id);
      return 'queued' as const;
    }, () => undefined);
    q.start();
    expect(requested).toEqual(['g0', 'g1', 'g2']);
    q.onProgress(done('g0'));
    expect(requested).toEqual(['g0', 'g1', 'g2', 'g3']);
    // A per-pass event is not a finish.
    q.onProgress({ ...done('g1'), index: 5, status: 'running' });
    q.onProgress({ ...done('g1', 'partial'), index: undefined as never });
    expect(requested.length).toBe(4);
    expect(q.finished).toBe(1);
    expect(q.pending).toBe(3);
  });

  it('runs to the end, counts failures and reports when it stops', () => {
    let changes = 0;
    const q = new AnalyseQueue(['a', 'b'], async () => 'queued' as const, () => changes++, 3);
    q.start();
    expect(q.running).toBe(true);
    q.onProgress(done('a'));
    q.onProgress(done('b', 'failed'));
    expect([q.finished, q.failed, q.running]).toEqual([1, 1, false]);
    expect(changes).toBeGreaterThan(0);
  });

  it('counts a game that cannot be queued and moves on', async () => {
    const q = new AnalyseQueue(['a', 'b', 'c', 'd'], async (id) => {
      if (id === 'a') throw new Error('no engine');
      return 'queued' as const;
    }, () => undefined, 2);
    q.start();
    await Promise.resolve();
    await Promise.resolve();
    expect(q.failed).toBe(1);
    expect(q.pending).toBe(2);
  });

  it('stops handing out games after stop()', () => {
    const requested: string[] = [];
    const q = new AnalyseQueue(ids, async (id) => {
      requested.push(id);
      return 'queued' as const;
    }, () => undefined);
    q.start();
    q.stop();
    q.onProgress(done('g0'));
    expect(requested).toEqual(['g0', 'g1', 'g2']);
    expect(q.running).toBe(false);
  });

  it('ignores games it did not ask for', () => {
    const q = new AnalyseQueue(['a'], async () => 'queued' as const, () => undefined);
    q.start();
    q.onProgress(done('zzz'));
    expect(q.finished).toBe(0);
  });
});

describe('games behind a chart', () => {
  const game = (id: string, over: object) => ({ id, opponent: 'x', opponent_rating: null, outcome: 'win', color: 'w', started_at: 0, speed: 'blitz', opening: null, accuracy: null, analysed: false, ...over });
  const hour = 3_600_000;
  const games = Object.fromEntries([
    game('chesscom:1', { started_at: 7 * hour, accuracy: 90 }),
    game('chesscom:2', { started_at: 8 * hour, outcome: 'loss', accuracy: 60 }),
    game('lichess:3', { started_at: 5 * hour, outcome: 'draw', color: 'b', speed: 'rapid', accuracy: 70 }),
    game('lichess:4', { started_at: 9 * hour, outcome: null }),
  ].map((g) => [g.id, g])) as unknown as InsightsReport['games'];
  const r = { games, filter: {} };

  it('distinguishes imported games sharing the PGN prefix', () => {
    const imported = { filter: {}, games: {
      a: { ...games['chesscom:1']!, id: 'pgn:a', platform: 'over the board' },
      b: { ...games['chesscom:1']!, id: 'pgn:b', platform: 'other sources' },
    } };
    expect(splitGames(imported, 'platform', 'over the board')).toEqual(['pgn:a']);
    expect(splitGames(imported, 'platform', 'other sources')).toEqual(['pgn:b']);
  });

  it('lists the decided games of a slice, losses first', () => {
    expect(splitGames(r, 'color', 'w')).toEqual(['chesscom:2', 'chesscom:1']);
    expect(splitGames(r, 'speed', 'rapid')).toEqual(['lichess:3']);
    expect(splitGames(r, 'platform', 'chess.com')).toEqual(['chesscom:2', 'chesscom:1']);
    expect(splitGames(r, 'platform', 'Lichess')).toEqual(['lichess:3']);
    expect(splitGames(r, 'other', 'w')).toEqual([]);
  });

  it('uses the offset at game time across both daylight saving changes', () => {
    const spring = Date.UTC(2026, 2, 29, 1);
    const autumn = Date.UTC(2026, 9, 25, 1);
    const filter = clockHistory(Date.UTC(2026, 0), Date.UTC(2027, 0), t => t >= spring && t < autumn ? -120 : -60);
    expect(filter.tz_transitions).toEqual([[spring, -120], [autumn, -60]]);
    const seasonal = Object.fromEntries([0, 6, 11].map(month => {
      const id = String(month);
      return [id, game(id, { started_at: Date.UTC(2026, month, 5, 4, 30) })];
    })) as unknown as InsightsReport['games'];
    expect(splitGames({ games: seasonal, filter }, 'hour', 'morning')).toEqual(['6']);
  });

  it('gives a game with only a date no time of day', () => {
    const games = { a: game('a', { started_at: Date.UTC(2026, 0, 5) }), b: game('b', { started_at: Date.UTC(2026, 0, 5, 1) }) } as unknown as InsightsReport['games'];
    expect(splitGames({ games, filter: {} }, 'hour', 'night')).toEqual(['b']);
  });

  it('uses the offset the report was counted with for the time of day', () => {
    expect(splitGames(r, 'hour', 'morning')).toEqual(['chesscom:2', 'chesscom:1']);
    expect(splitGames({ games, filter: { tz_offset_min: 180 } }, 'hour', 'night')).toEqual(['chesscom:2', 'lichess:3', 'chesscom:1']);
  });

  it('falls back to the least accurate games', () => {
    expect(leastAccurateGames(r, 2)).toEqual(['chesscom:2', 'lichess:3']);
  });

  it('prefers the split row own example_ids even when other claims did not include those games', () => {
    const withOwn = {
      games: {},
      filter: {},
      trends: {
        splits: [{
          dimension: 'speed', key: 'rapid', label: 'Rapid',
          games: 10, wins: 5, draws: 0, losses: 5, score: 0.5, score_low: 0.2, score_high: 0.8, accuracy: null,
          example_ids: ['g1', 'g2', 'g3', 'g4', 'g5', 'g6'],
        }],
      },
    };
    expect(splitGames(withOwn, 'speed', 'rapid', 5)).toEqual(['g1', 'g2', 'g3', 'g4', 'g5']);
  });

  it('files errors made on the clock with the clock', () => {
    expect(claimView({ id: 'errors:pressure:low_clock', family: 'errors' })).toBe('time');
    expect(claimView({ id: 'errors:cause:hung_piece', family: 'errors' })).toBe('tactics');
  });
});
