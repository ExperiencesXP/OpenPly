import { describe, expect, it } from 'vitest';
import type { AnalysisProgress, LibraryRow } from '../data/appTypes';
import {
  DEFAULT_FILTERS,
  LIBRARY_SELECTS,
  PAGE_SIZE,
  activeFilterCount,
  filterChips,
  formatAgo,
  formatLibraryCount,
  formatPlayed,
  formatTimeControl,
  isPassDone,
  namesFromTitle,
  matchesOpening,
  needsMore,
  openingFromSubtitle,
  originLabel,
  outcomeFor,
  passPercent,
  queryFromFilters,
  resultBadge,
  rowAnalysis,
  rowFacts,
  virtualWindow,
  hiddenFilterCount,
  isPrimaryFilter,
  withoutSpoilerFilters,
  withoutSpoilers,
} from './library';

it('shows full library counts below one million', () => {
  expect(formatLibraryCount(0)).toBe('0 games');
  expect(formatLibraryCount(1)).toBe('1 game');
  expect(formatLibraryCount(10_432)).toBe('10,432 games');
  expect(formatLibraryCount(999_999)).toBe('999,999 games');
  expect(formatLibraryCount(1_234_567)).toBe('1M+ games');
});

const row = (over: Partial<LibraryRow> = {}): LibraryRow => ({
  id: 'lichess:abc',
  title: 'thibault vs brile50',
  subtitle: 'Scandinavian Defense \u00b7 1-0',
  platform: 'lichess',
  result: '1-0',
  speed: 'blitz',
  started_at: Date.UTC(2026, 10, 21, 9, 35),
  accuracy: 84.2,
  analysed: true,
  ...over,
});

describe('queryFromFilters', () => {
  it('sends nulls for empty filters and the paging window', () => {
    const q = queryFromFilters(DEFAULT_FILTERS, 200);
    expect(q).toMatchObject({ platform: null, player: null, opening_eco: null, favourite_only: false, analysed_only: false });
    expect(q.limit).toBe(PAGE_SIZE);
    expect(q.offset).toBe(200);
    expect(q.sort).toBe('newest_first');
  });

  it('hides practice games by default and filters to them when asked', () => {
    const base = queryFromFilters(DEFAULT_FILTERS, 0);
    expect(base.tag).toBeNull();
    expect(base.exclude_tag).toBe('practice');

    const practice = queryFromFilters({ ...DEFAULT_FILTERS, practice: true }, 0);
    expect(practice.tag).toBe('practice');
    expect(practice.exclude_tag).toBeNull();
    const byPlatform = queryFromFilters({ ...DEFAULT_FILTERS, platform: 'practice' }, 0);
    expect(byPlatform.tag).toBe('practice');
    expect(byPlatform.exclude_tag).toBeNull();
    expect(activeFilterCount({ ...DEFAULT_FILTERS, practice: true })).toBe(1);
    expect(filterChips({ ...DEFAULT_FILTERS, practice: true })).toEqual([{ label: 'Practice games', clear: 'practice' }]);
  });

  it('trims the player and upper-cases the ECO code', () => {
    const q = queryFromFilters({ ...DEFAULT_FILTERS, player: '  Brile ', eco: ' b01', colour: 'b', favourite: true }, 0);
    expect(q.player).toBe('Brile');
    expect(q.opening_eco).toBe('B01');
    expect(q.user_color).toBe('b');
    expect(q.favourite_only).toBe(true);
  });

  it('combines tags, practice and unanalysed filters', () => {
    const filters = { ...DEFAULT_FILTERS, tag: 'prep', practice: true, unanalysed: true };
    expect(queryFromFilters(filters, 0)).toMatchObject({
      tag: 'prep', required_tags: ['practice'], unanalysed_only: true, analysed_only: false, exclude_tag: null,
    });
    expect(activeFilterCount(filters)).toBe(3);
    expect(filterChips(filters).map((chip) => chip.clear)).toEqual(['unanalysed', 'practice', 'tag']);
  });

  it('counts active filters but not the sort', () => {
    expect(activeFilterCount({ ...DEFAULT_FILTERS, sort: 'oldest_first' })).toBe(0);
    expect(activeFilterCount({ ...DEFAULT_FILTERS, platform: 'lichess', analysed: true, player: ' ' })).toBe(2);
  });
  it('maps owner results to queries and active chips without losing colour results', () => {
    const raw = LIBRARY_SELECTS.find((s) => s.key === 'result');
    expect(raw?.options).toEqual([['', 'Any result'], ['1-0', 'White won'], ['0-1', 'Black won'], ['1/2-1/2', 'Draw']]);
    const mine = LIBRARY_SELECTS.find((s) => s.key === 'ownerResult');
    expect(mine?.options).toEqual([
      ['', 'Any owner result'],
      ['win', 'I won'],
      ['loss', 'I lost'],
      ['draw', 'I drew'],
      ['mine', 'My games'],
      ['neither', 'Not my games'],
      ['both', 'Both sides mine'],
    ]);

    const filters = { ...DEFAULT_FILTERS, ownerResult: 'both' as const };
    expect(queryFromFilters(filters, 0).owner_result).toBe('both');
    expect(activeFilterCount(filters)).toBe(1);
    expect(filterChips(filters)).toEqual([{ label: 'Both sides mine', clear: 'ownerResult' }]);
    const own = { ...DEFAULT_FILTERS, ownerResult: 'mine' as const };
    expect(queryFromFilters(own, 0).owner_result).toBe('mine');
    expect(filterChips(own)).toEqual([{ label: 'My games', clear: 'ownerResult' }]);
  });

  it('filters by when the game was played, down to the past day', () => {
    const now = 1_800_000_000_000;
    const played = LIBRARY_SELECTS.find((s) => s.key === 'period');
    expect(played?.options.map(([v]) => v)).toEqual(['all', '1d', '3d', '7d', '30d', '90d', '365d']);
    expect(played?.options[0]).toEqual(['all', 'Any date']);
    expect(played?.options[1]).toEqual(['1d', 'Past day']);

    expect(queryFromFilters(DEFAULT_FILTERS, 0, PAGE_SIZE, now).started_after).toBeNull();
    const day = { ...DEFAULT_FILTERS, period: '1d' as const };
    expect(queryFromFilters(day, 0, PAGE_SIZE, now).started_after).toBe(now - 86_400_000);
    // Later pages of the same listing share the bound within the minute.
    expect(queryFromFilters(day, 100, PAGE_SIZE, now + 20_000).started_after).toBe(now - 86_400_000);
    expect(queryFromFilters({ ...DEFAULT_FILTERS, period: '30d' }, 0, PAGE_SIZE, now).started_after).toBe(now - 30 * 86_400_000);
    expect(activeFilterCount(day)).toBe(1);
    expect(filterChips(day)).toEqual([{ label: 'Past day', clear: 'period' }]);
  });
});

describe('opening, date and opponent rating searches', () => {
  const query = (over: Partial<typeof DEFAULT_FILTERS>) => queryFromFilters({ ...DEFAULT_FILTERS, ...over }, 0);
  const labels = (over: Partial<typeof DEFAULT_FILTERS>) => filterChips({ ...DEFAULT_FILTERS, ...over }).map((chip) => chip.label);

  it('sends a whole ECO code as a code and anything else as opening text', () => {
    expect(query({ eco: 'b90' })).toMatchObject({ opening_eco: 'B90', opening: null });
    expect(query({ eco: ' Najdorf ' })).toMatchObject({ opening_eco: null, opening: 'Najdorf' });
    expect(query({ eco: 'B9' })).toMatchObject({ opening_eco: null, opening: 'B9' });
    expect(labels({ eco: 'b90' })).toEqual(['ECO B90']);
    expect(labels({ eco: ' Najdorf ' })).toEqual(['Opening: Najdorf']);
    expect(activeFilterCount({ ...DEFAULT_FILTERS, eco: ' ? ' })).toBe(0);
  });

  it('matches openings by every word, whatever the accents, apostrophes and spelling', () => {
    const najdorf = { eco: 'B90', name: 'Sicilian Defense: Najdorf Variation' };
    expect(['najdorf SICILIAN', 'sicilian defence', 'b9', 'B90 najdorf', ''].map((text) => matchesOpening(text, najdorf))).toEqual([true, true, true, true, true]);
    expect(['dragon', 'b91', 'c90 najdorf'].map((text) => matchesOpening(text, najdorf))).toEqual([false, false, false]);
    expect(matchesOpening('grunfeld', { eco: null, name: 'Gr\u00fcnfeld Defense' })).toBe(true);
    expect(matchesOpening("king's", { eco: null, name: 'King\u2019s Indian Defense' })).toBe(true);
    expect(matchesOpening('sicilian', null)).toBe(false);
  });

  it('covers whole local days, also when the clocks change', () => {
    // Every day of a year, so that a zone with daylight saving time meets both of its odd days.
    for (let day = 1; day <= 365; day++) {
      const start = new Date(2026, 0, day);
      const text = `2026-${String(start.getMonth() + 1).padStart(2, '0')}-${String(start.getDate()).padStart(2, '0')}`;
      const q = query({ dateFrom: text, dateTo: text });
      expect(q.started_after).toBe(start.getTime());
      expect(q.started_before).toBe(new Date(2026, 0, day + 1).getTime() - 1);
      expect(q.date_only_from).toBe(Date.UTC(start.getFullYear(), start.getMonth(), start.getDate()));
      expect(q.date_only_to).toBe(q.date_only_from);
    }
  });

  it('takes one date alone, two in either order, and ignores a half-typed year', () => {
    expect(query({ dateFrom: '2026-03-03' })).toMatchObject({ started_after: new Date(2026, 2, 3).getTime(), started_before: null });
    // A range replaces the interval, so an old bound cannot linger under a new end date.
    expect(query({ dateTo: '2026-03-03', period: '7d' }).started_after).toBeNull();
    expect(query({ dateFrom: '2026-04-05', dateTo: '2026-03-03' })).toEqual(query({ dateFrom: '2026-03-03', dateTo: '2026-04-05' }));
    expect(query({ dateFrom: '0202-03-03' }).started_after).toBeNull();
    expect(activeFilterCount({ ...DEFAULT_FILTERS, dateFrom: '0202-03-03' })).toBe(0);
    expect(labels({ dateFrom: '2026-03-03' })).toEqual(['Played from 3 Mar 2026']);
    expect(labels({ dateTo: '2026-03-03' })).toEqual(['Played until 3 Mar 2026']);
    expect(labels({ dateFrom: '2026-03-03', dateTo: '2026-04-05' })).toEqual(['Played 3 Mar 2026 \u2013 5 Apr 2026']);
  });

  it('bounds the opponent rating and shows it as one filter', () => {
    expect(query({ opponentFrom: '1500' })).toMatchObject({ opponent_rating_min: 1500, opponent_rating_max: null });
    expect(query({ opponentFrom: '1800', opponentTo: '1500' })).toMatchObject({ opponent_rating_min: 1500, opponent_rating_max: 1800 });
    expect(query({ opponentFrom: '-5', opponentTo: '1e3' })).toMatchObject({ opponent_rating_min: null, opponent_rating_max: null });
    expect(labels({ opponentFrom: '1500' })).toEqual(['Opponent rating from 1500']);
    expect(labels({ opponentTo: '1800' })).toEqual(['Opponent rating up to 1800']);
    const both = { ...DEFAULT_FILTERS, opponentFrom: '1500', opponentTo: '1800' };
    expect(filterChips(both)).toEqual([{ label: 'Opponent rating 1500\u20131800', clear: 'opponentFrom opponentTo' }]);
    expect(activeFilterCount(both)).toBe(1);
    expect(hiddenFilterCount(both, true)).toBe(1);
  });
});

describe('row facts', () => {
  it('uses the stored colour first', () => {
    const f = rowFacts(row({ user_color: 'b' }), new Set());
    expect(f.side).toBe('b');
    expect(f.opponent.name).toBe('thibault');
    expect(f.outcome).toBe('loss');
  });

  it('falls back to the linked account names', () => {
    const f = rowFacts(row(), new Set(['thibault']));
    expect(f.side).toBe('w');
    expect(f.opponent.name).toBe('brile50');
    expect(f.outcome).toBe('win');
  });

  it('does not guess when both names match or none does', () => {
    expect(rowFacts(row(), new Set()).side).toBeNull();
    expect(rowFacts(row(), new Set(['thibault', 'brile50'])).side).toBeNull();
    expect(rowFacts(row(), new Set()).me).toBeNull();
  });

  it('knows draws without a side and unknown results', () => {
    expect(outcomeFor('1/2-1/2', null)).toBe('draw');
    expect(outcomeFor('*', 'w')).toBe('unknown');
    expect(outcomeFor('0-1', 'w')).toBe('loss');
  });

  it('keeps Both and Neither out of personal outcomes and marks their plain scores', () => {
    const both = rowFacts(row({ owner_side: 'both', user_color: 'w' }), new Set());
    expect(both.ownerSide).toBe('both');
    expect(both.side).toBeNull();
    expect(both.me).toBeNull();
    expect(both.outcome).toBe('unknown');
    expect(resultBadge('1-0', 'both')).toEqual({ outcome: 'unknown', text: '1-0', marker: 'both yours' });

    const neither = rowFacts(row({ owner_side: 'neither', result: '1/2-1/2' }), new Set());
    expect(neither.ownerSide).toBe('neither');
    expect(neither.outcome).toBe('unknown');
    expect(resultBadge('1/2-1/2', 'neither')).toEqual({ outcome: 'unknown', text: '½–½', marker: 'not yours' });
    expect(resultBadge('0-1', 'black')).toEqual({ outcome: 'win', text: 'Won', marker: '' });
    expect(resultBadge('1-0', 'black')).toEqual({ outcome: 'loss', text: 'Lost', marker: '' });
    expect(resultBadge('1/2-1/2', 'white')).toEqual({ outcome: 'draw', text: 'Draw', marker: '' });
  });

  it('splits titles and subtitles', () => {
    expect(namesFromTitle('A vs B')).toEqual({ white: 'A', black: 'B' });
    expect(openingFromSubtitle('Sicilian Defense \u00b7 0-1')).toBe('Sicilian Defense');
    expect(openingFromSubtitle('Game \u00b7 1-0')).toBeNull();
  });

  it('names a practice origin by ply and source game, with a start-position form', () => {
    expect(originLabel({ ply: 17, label: 'Alice vs Bob' })).toBe('Ply 17 from Alice vs Bob');
    expect(originLabel({ ply: 0, label: 'Alice vs Bob' })).toBe('Start position of Alice vs Bob');
    expect(originLabel({ ply: 9, label: '  ' })).toBe('Ply 9 from another game');
  });
});

describe('formatting', () => {
  it('writes time controls the way players say them', () => {
    expect(formatTimeControl('180+0')).toBe('3+0');
    expect(formatTimeControl('300+3')).toBe('5+3');
    expect(formatTimeControl('600')).toBe('10+0');
    expect(formatTimeControl('1800')).toBe('30 min');
    expect(formatTimeControl('30+0')).toBe('30s');
    expect(formatTimeControl('1/86400')).toBe('1 day');
    expect(formatTimeControl('1/259200')).toBe('3 days');
    expect(formatTimeControl('-')).toBe('');
    expect(formatTimeControl(null)).toBe('');
  });

  it('shortens dates within the year and says how long ago', () => {
    const now = Date.UTC(2026, 10, 23, 12);
    expect(formatPlayed(Date.UTC(2026, 10, 21, 12), now)).toBe('21 Nov');
    expect(formatPlayed(Date.UTC(2025, 2, 3, 12), now)).toBe('3 Mar 2025');
    expect(formatPlayed(null, now)).toBe('');
    expect(formatAgo(now - 10_000, now)).toBe('just now');
    expect(formatAgo(now - 5 * 60_000, now)).toBe('5 min ago');
    expect(formatAgo(now - 3 * 3600_000, now)).toBe('3 h ago');
    expect(formatAgo(now - 2 * 86400_000, now)).toBe('2 d ago');
    expect(formatAgo(null, now)).toBe('never');
  });
});

describe('analysis status', () => {
  const ev = (over: Partial<AnalysisProgress>): AnalysisProgress => ({ gameId: 'lichess:abc', pass: 0, total: 61, depth: 12, status: 'running', ...over });

  it('is complete from the archive and none when never analysed', () => {
    expect(rowAnalysis(row({ analysis_depth: 24 }), new Map())).toEqual({ state: 'complete', depth: 24, deepen: false });
    expect(rowAnalysis(row({ analysed: false }), new Map())).toEqual({ state: 'none' });
  });

  it('offers deepen for an analysis below the configured maximum', () => {
    expect(rowAnalysis(row({ analysis_depth: 18 }), new Map())).toEqual({ state: 'complete', depth: 18, deepen: true });
    expect(rowAnalysis(row({ analysis_depth: 18 }), new Map(), 18)).toEqual({ state: 'complete', depth: 18, deepen: false });
    expect(rowAnalysis(row({ analysis_depth: null }), new Map())).toEqual({ state: 'complete', depth: null, deepen: false });
    // A run that just reached its target below the maximum is complete, with Deepen still on offer.
    const live = new Map([['lichess:abc', ev({ status: 'complete', depth: 18, target: 'deep' })]]);
    expect(rowAnalysis(row({ analysis_depth: 12 }), live)).toEqual({ state: 'complete', depth: 18, deepen: true });
  });

  it('lets live events override the archive', () => {
    const live = new Map([['lichess:abc', ev({ index: 30 })]]);
    expect(rowAnalysis(row(), live)).toEqual({ state: 'running', percent: 51, depth: 12 });
    expect(rowAnalysis(row(), new Map([['lichess:abc', ev({ status: 'queued', total: 0 })]]))).toEqual({ state: 'queued' });
    expect(rowAnalysis(row(), new Map([['lichess:abc', ev({ status: 'partial', depth: 18 })]]))).toEqual({ state: 'partial', depth: 18 });
    expect(rowAnalysis(row(), new Map([['lichess:abc', ev({ status: 'failed' })]]))).toEqual({ state: 'failed' });
  });

  it('computes pass percent safely and spots pass-level events', () => {
    expect(passPercent(ev({ index: 60 }))).toBe(100);
    expect(passPercent(ev({ index: undefined }))).toBe(0);
    expect(passPercent(ev({ total: 0, index: 3 }))).toBe(0);
    expect(isPassDone(ev({ status: 'partial' }))).toBe(true);
    expect(isPassDone(ev({ status: 'running', index: 4 }))).toBe(false);
    expect(isPassDone(ev({ status: 'complete', index: 4 }))).toBe(false);
  });
});

describe('virtual window', () => {
  it('renders the visible rows plus overscan and keeps the full height', () => {
    const w = virtualWindow(640, 500, 64, 1000, 4);
    expect(w.start).toBe(6);
    expect(w.end).toBe(10 + 8 + 4);
    expect(w.offsetY).toBe(6 * 64);
    expect(w.totalHeight).toBe(64_000);
  });

  it('clamps at both ends', () => {
    expect(virtualWindow(-50, 300, 64, 3).start).toBe(0);
    expect(virtualWindow(0, 300, 64, 3).end).toBe(3);
    expect(virtualWindow(0, 300, 64, 0).end).toBe(0);
  });

  it('asks for more only near the end of what is loaded', () => {
    const near = virtualWindow(64 * 70, 500, 64, 100);
    expect(needsMore(near, 100, false)).toBe(true);
    expect(needsMore(near, 100, true)).toBe(false);
    expect(needsMore(virtualWindow(0, 500, 64, 1000), 1000, false)).toBe(false);
  });
});

describe('filter disclosure', () => {
  const filters = { ...DEFAULT_FILTERS, player: 'anna', platform: 'lichess', speed: 'blitz', colour: 'w', eco: 'B01' } as const;

  it('keeps platform, speed and result on the toolbar', () => {
    expect(['platform', 'speed', 'result', 'colour', 'period', 'tag'].map((key) => isPrimaryFilter(key as keyof typeof DEFAULT_FILTERS)))
      .toEqual([true, true, true, false, false, false]);
  });

  it('counts only the active filters that are out of sight', () => {
    expect(hiddenFilterCount(filters, true)).toBe(2);
    expect(hiddenFilterCount(filters, false)).toBe(4);
    expect(hiddenFilterCount(DEFAULT_FILTERS, true)).toBe(0);
  });
});

describe('spoiler-free library', () => {
  const row = {
    id: 'g1', title: 'Alice vs Bob', subtitle: 'Sicilian Defense \u00b7 1-0', result: '1-0', accuracy: 91.2,
    platform: 'chesscom', user_color: 'w', analysed: true,
  } as LibraryRow;

  it('leaves nothing in the row that tells how the game went', () => {
    const hidden = withoutSpoilers(row);
    expect(JSON.stringify(hidden)).not.toMatch(/1-0|0-1|1\/2|91\.2/);
    expect(rowFacts(hidden, new Set()).outcome).toBe('unknown');
    expect(resultBadge(hidden.result, 'white').outcome).toBe('unknown');
    // What it takes to pick a game stays.
    expect(hidden).toMatchObject({ id: 'g1', title: 'Alice vs Bob', user_color: 'w' });
    expect(openingFromSubtitle(hidden.subtitle)).toBe('Sicilian Defense');
    expect(row.result).toBe('1-0');
  });

  it('drops only the filters and the order that would tell the result', () => {
    const f = { ...DEFAULT_FILTERS, player: 'bob', result: '1-0', ownerResult: 'win', sort: 'accuracy_first' } as const;
    expect(withoutSpoilerFilters(f)).toEqual({ ...DEFAULT_FILTERS, player: 'bob' });
    const mine = { ...DEFAULT_FILTERS, ownerResult: 'mine', sort: 'rating_first' } as const;
    expect(withoutSpoilerFilters(mine)).toEqual(mine);
  });
});

it('shows a game with only a date on that date in every time zone', () => {
  expect(formatPlayed(Date.UTC(2025, 2, 5), Date.UTC(2026, 5, 1))).toBe('5 Mar 2025');
  expect(formatPlayed(Date.UTC(2026, 0, 1), Date.UTC(2026, 5, 1))).toBe('1 Jan');
});
