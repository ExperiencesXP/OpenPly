import { describe, expect, it } from 'vitest';
import { buildPreviewInsights, type PreviewFact } from '../data/previewInsights';
import type { BrilliantMove, InsightsReport, PrincipleInsight } from '../data/insightsTypes';
import { PRINCIPLE_IDS, PRINCIPLE_LABELS } from '../data/types';
import { claimView, DEFAULT_INSIGHTS_FILTERS, DEFAULT_OPENING_SORT, viewClaims, viewKind, wireFilter } from '../logic/insightsModel';
import { INSIGHTS_VIEWS, type InsightsViewName } from '../logic/router';
import {
  insightsSections,
  renderAccuracyMethod,
  renderAnalysedBar,
  renderBody,
  renderBetter,
  renderBrilliants,
  renderConversion,
  renderConversionLadder,
  renderDepths,
  renderFilters,
  renderFindings,
  renderGameBands,
  renderGate,
  renderOpenings,
  renderHighlights,
  renderPrinciples,
  renderPriorities,
  renderProgress,
  renderSkillProfile,
  renderTacticsMotifs,
  renderTime,
  renderViewLinks,
  type RenderState,
} from './insightsRender';

const NOW = 1_800_000_000_000;
const DAY = 86_400_000;

function facts(n: number, analysedEvery = 4): PreviewFact[] {
  const names = ['Italian Game: Giuoco Piano', 'Sicilian Defense: Najdorf Variation', 'French Defense', 'London System'];
  return Array.from({ length: n }, (_, i) => ({
    id: `chesscom:${100 + i}`,
    t: NOW - i * DAY,
    color: i % 2 === 0 ? ('w' as const) : ('b' as const),
    // The Sicilian is the planted weak spot.
    outcome: i % 4 === 1 ? (i % 8 === 1 ? ('win' as const) : ('loss' as const)) : i % 3 === 0 ? ('loss' as const) : ('win' as const),
    opening: names[i % names.length] as string,
    eco: 'B01',
    speed: i % 3 === 0 ? ('rapid' as const) : ('blitz' as const),
    platform: 'chesscom',
    analysed: i % analysedEvery !== 3,
    opponent: i === 0 ? '<img src=x onerror=alert(1)>' : `opp${i}`,
    opponentRating: 1500,
    rating: 1600 + (n - i),
  }));
}

function report(n: number, mode: Parameters<typeof buildPreviewInsights>[3] = ''): InsightsReport {
  return buildPreviewInsights(facts(n), {}, NOW, mode, n);
}

function state(r: InsightsReport | null, over: Partial<RenderState> = {}): RenderState {
  return {
    report: r,
    kind: viewKind(r, r == null, null),
    error: null,
    refreshing: false,
    filters: DEFAULT_INSIGHTS_FILTERS,
    openingSort: DEFAULT_OPENING_SORT,
    claimFilter: 'all',
    expanded: new Set(),
    speedTab: 'blitz',
    ratingTab: 'blitz',
    accuracyMethod: 'lichess',
    classLabels: {},
    analyse: null,
    engineReady: true,
    now: NOW,
    ...over,
  };
}

/** Every view of a report, one after the other. */
const allViews = (r: InsightsReport, over: Partial<RenderState> = {}): string => INSIGHTS_VIEWS.map((view) => renderBody(state(r, { ...over, view }))).join('\n');
const inView = (r: InsightsReport, view: InsightsViewName, over: Partial<RenderState> = {}): string => renderBody(state(r, { ...over, view }));

describe('view states', () => {
  it('loading shows a status message, not an empty page', () => {
    const html = renderBody(state(null));
    expect(html).toContain('Reading your archive');
    expect(html).toContain('role="status"');
  });

  it('error shows the message and a retry button', () => {
    const html = renderBody(state(null, { kind: 'error', error: 'database is locked' }));
    expect(html).toContain('could not be computed');
    expect(html).toContain('database is locked');
    expect(html).toContain('data-action="reload"');
    expect(html).toContain('role="alert"');
  });

  it('an empty archive leads to Import', () => {
    const html = renderBody(state(report(30, 'empty')));
    expect(html).toContain('No games to learn from yet');
    expect(html).toContain('data-action="go-import"');
    expect(html).not.toContain('What should I work on?');
  });

  it('filters that match nothing offer to clear them', () => {
    const r = buildPreviewInsights(facts(30), { speed: 'daily' }, NOW, '', 30);
    const html = renderBody(state(r));
    expect(r.games_considered).toBe(0);
    expect(html).toContain('No games match these filters');
    expect(html).toContain('data-action="reset-filters"');
    expect(html).toContain('30 games are in the archive');
  });

  it('nothing analysed offers to analyse, and still shows the parts that need no engine', () => {
    const r = report(30, 'unanalysed');
    const s = state(r);
    expect(s.kind).toBe('nothing-analysed');
    const html = renderBody(s);
    expect(html).toContain('Your games are not analysed yet');
    expect(html).toContain('data-action="analyse-rest"');
    expect((html.match(/data-action="analyse-rest"/g) ?? []).length).toBe(1);
    expect(renderAnalysedBar(s)).not.toContain('analyse-rest');
    expect(inView(r, 'openings')).toContain('Results by opening');
    expect(inView(r, 'progress')).toContain('data-chart="rating"');
    for (const view of ['tactics', 'time'] as const) {
      const waiting = inView(r, view);
      expect(waiting).toContain('needs analysed games');
      expect((waiting.match(/data-action="analyse-rest"/g) ?? []).length).toBe(1);
      expect(waiting).not.toContain('Accuracy by phase');
    }
  });

  it('while the first games are analysed, the bar has the controls and the card no second button', () => {
    const s = state(report(30, 'unanalysed'), { analyse: { running: true, finished: 1, failed: 0, total: 30, pending: 3 } });
    expect(renderBody(s)).not.toContain('data-action="analyse-rest"');
    expect(renderAnalysedBar(s)).toContain('data-action="stop-analyse"');
  });

  it('a failed refresh says that the report on screen is the earlier one', () => {
    const html = renderBody(state(report(60), { error: 'database is <locked>' }));
    expect(html).toContain('this is the earlier report');
    expect(html).toContain('database is &lt;locked&gt;');
    expect(html).toContain('data-action="reload"');
    expect(html).toContain('What should I work on?');
  });

  it('says there is no engine yet when it is missing', () => {
    const html = renderBody(state(report(30, 'unanalysed'), { engineReady: false }));
    expect(html).toContain('No chess engine is set up yet');
  });
});

describe('too few games', () => {
  const r = report(12, 'few');
  it('tells how many more analysed games the gate needs', () => {
    const gate = renderGate(r);
    expect(r.games_analysed).toBeLessThan(20);
    expect(gate).toContain(`${r.games_analysed} games analysed`);
    expect(gate).toContain(`${20 - r.games_analysed} more games`);
    expect(gate).toContain('emerging');
  });
  it('no claim is established below the gate', () => {
    expect(r.claims.filter((c) => c.status === 'established')).toEqual([]);
  });
  it('an emerging claim says how many more it needs', () => {
    const html = allViews(r);
    if (r.claims.length > 0) expect(html).toMatch(/more (games|moves|losses|blunders) needed before this can be established/);
  });
  it('says that priorities from few games are early leads', () => {
    if (r.focus.length > 0) expect(renderPriorities(r, state(r))).toContain('Early leads only');
  });
  it('the priorities explain themselves when there is nothing to rank', () => {
    const none = { ...r, focus: [], claims: [] };
    expect(renderPriorities(none, state(none))).toContain('more would let a pattern be established');
  });
});

describe('move classifications', () => {
  it('charts the share of classified moves in the selected analysed games', () => {
    const [white, black, blitz] = facts(3);
    const games = [
      { ...white, moveClassCounts: { book: 2, best: 27, excellent: 27 } },
      { ...white, id: 'another', moveClassCounts: { best: 3, good: 41 } },
      { ...white, id: 'pending', analysed: false, moveClassCounts: { blunder: 40 } },
      { ...black, speed: 'rapid' as const, moveClassCounts: { blunder: 40 } },
      { ...blitz, moveClassCounts: { inaccuracy: 30 } },
    ];
    const report = buildPreviewInsights(games, { color: 'w', speed: 'rapid' }, NOW, '', games.length);
    expect(report.move_class_counts).toEqual({ book: 2, best: 30, excellent: 27, good: 41 });

    const s = state(report, { view: 'tactics', classLabels: { book: 'Theory' } });
    const section = insightsSections(s).find(({ id }) => id === 'classifications');
    expect(section?.html).toContain('100 classified moves');
    expect(section?.html).toContain('conic-gradient(var(--c-best) 0% 30%,var(--ins-class-excellent) 30% 57%');
    expect(section?.html).toContain('badge badge-book');
    expect(section?.html).toContain('<span>Theory</span><b>2%</b>');
    expect(section?.html).toContain('<span>Best</span><b>30%</b>');
    expect(section?.html).toContain('<span>Excellent</span><b>27%</b>');
    expect(renderBody(s)).toContain('data-ins-jump="classifications"');
  });

  it('fills the pie when every move has the same classification', () => {
    const r = { ...report(1), move_class_counts: { forced: 1 } };
    const section = insightsSections(state(r, { view: 'tactics' })).find(({ id }) => id === 'classifications');
    expect(section?.html).toContain('style="background:var(--c-forced)"');
    expect(section?.html).toContain('<span>Forced</span><b>100%</b>');
  });
});

describe('a full report', () => {
  const r = report(240);
  const s = state(r);
  const html = allViews(r);

  it('has every section in one of the views', () => {
    for (const heading of ['What should I work on?', 'Is it getting better?', 'Your skills', 'Tactics motif collection', 'Principles', 'Game quality bands', 'Brilliant moves', 'Recurring positions', 'Conversion ladder', 'Errors against the clock', 'Accuracy by phase', 'Progress', 'Results by opening', 'Moves and errors', 'Time and conversion', 'Colour, speed and hour', 'How findings are tested']) {
      expect(html).toContain(heading);
    }
    expect(html).toContain('data-chart="accuracy"');
    expect(html).toContain('data-chart="rating"');
  });

  it('every claim card shows its sample size and links its games to Review', () => {
    const findings = html;
    expect(r.claims.length).toBeGreaterThan(0);
    for (const c of r.claims) {
      expect(findings).toContain(`data-claim="${c.id}"`);
      expect(findings).toContain(`#/review/${encodeURIComponent(c.example_ids[0] as string)}`);
    }
    expect(findings).toMatch(/\d+ (games|moves|losses|blunders)/);
    expect(findings).toContain('95% interval');
  });

  it('shows each finding once across all views, and in the view of its subject', () => {
    for (const c of r.claims) expect(html.split(`data-claim="${c.id}"`)).toHaveLength(2);
    for (const view of INSIGHTS_VIEWS) {
      for (const c of viewClaims(r, view)) {
        expect(claimView(c)).toBe(view);
        expect(inView(r, view)).toContain(`data-claim="${c.id}"`);
      }
    }
  });

  it('shows all games of a claim when it is expanded', () => {
    const c = viewClaims(r, 'tactics').find((x) => x.game_ids.length > 6) as NonNullable<(typeof r.claims)[number]>;
    const closed = renderFindings(r, state(r, { view: 'tactics' }));
    const open = renderFindings(r, state(r, { view: 'tactics', expanded: new Set([`cl:${c.id}`]) }));
    expect((open.match(/class="gchip"/g) ?? []).length).toBeGreaterThan((closed.match(/class="gchip"/g) ?? []).length);
    expect(open).toContain('Show fewer');
  });

  it('weaknesses carry advice, strengths do not', () => {
    for (const c of r.claims) {
      if (c.kind === 'weakness') expect(c.action).not.toBe('');
      if (c.kind === 'strength') expect(c.action).toBe('');
    }
  });

  it('opens on at most three ranked priorities, each with evidence, games and one action', () => {
    expect(r.focus.length).toBeGreaterThan(0);
    const cards = renderPriorities(r, s).split('<article').slice(1);
    expect(cards.length).toBeLessThanOrEqual(3);
    cards.forEach((card, i) => {
      expect(card).toContain(`data-rank="${i + 1}"`);
      expect(card).toContain('class="ins-status" data-status=');
      expect(card).toContain('Example games');
      expect(card).toContain('class="gchip"');
      expect(card).toContain('What to do');
      expect(card.match(/data-primary/g)).toHaveLength(1);
    });
    expect(renderPriorities(r, s)).toContain('about +');
    const four = { ...r, focus: [...r.focus, { ...r.focus[0]!, rank: 4, claim_id: 'gone' }] };
    expect(renderPriorities(four, s).split('<article')).toHaveLength(4);
  });

  it('starts from the weakest skill area when no finding stands out', () => {
    const none = { ...r, focus: [], claims: [], coach_brief: { ...r.coach_brief!, top_bottleneck: 'Clock (40/100)', next_focus: 'Tighten clock.' } };
    const html = renderPriorities(none, state(none));
    expect(html).toContain('Nothing stands out');
    expect(html).toContain('Clock (40/100)');
    expect(html).toContain('Tighten clock.');
  });

  it('filters the findings by kind', () => {
    const weak = renderFindings(r, state(r, { view: 'tactics', claimFilter: 'weakness' }));
    expect(weak).not.toMatch(/<article[^>]*data-kind="strength"/);
    expect(weak).toContain('aria-pressed="true"');
  });

  it('escapes opponent names', () => {
    const everything = allViews(r, { expanded: new Set(r.claims.map((c) => `cl:${c.id}`)) });
    expect(everything).not.toContain('<img src=x');
    expect(everything).toContain('&lt;img');
  });

  it('finds a family by variation or ECO and compares only other same-colour families', () => {
    const base = { ...r.trends.openings[0]!, color: 'w' as const, family: 'French', name: 'French',
      variation: null, eco: 'C00', games: 10, wins: 5, draws: 2, losses: 3, score: 0.6 };
    const openings = [
      { ...base, name: 'French: Rubinstein', variation: 'Rubinstein', eco: 'C10' },
      base,
      { ...base, family: 'Réti', name: 'Réti', games: 4, wins: 1, draws: 1, losses: 2, score: 0.375 },
      { ...base, color: 'b' as const },
    ];
    const splits = [
      { dimension: 'color', key: 'w', label: 'White', games: 14, wins: 6, draws: 3, losses: 5, score: 7.5 / 14, score_low: 0.3, score_high: 0.8, accuracy: null },
      { dimension: 'color', key: 'b', label: 'Black', games: 10, wins: 5, draws: 2, losses: 3, score: 0.6, score_low: 0.3, score_high: 0.8, accuracy: null },
    ];
    const data = { ...r, trends: { ...r.trends, openings, splits } };
    const search = (query: string, minimum = 5) => renderOpenings(data, state(data, {
      openingFilter: { query, minimum }, expanded: new Set(['op:w:French']),
    }));
    for (const query of ['  RUBINstein ', 'c10']) {
      const html = search(query);
      expect(html).toContain('Showing 1 of 3');
      expect(html).toContain('37.5% across 4 games');
      expect(html).toContain('+22.5');
      expect(html).not.toContain('data-key="b:French"');
    }
    expect(search('reti')).toContain('No matches');
    expect(search('reti', 1)).toContain('data-key="w:Réti"');
    expect(search('"><img>')).not.toContain('<img>');
  });

  it('omits comparisons without peers and leaves closed variations unrendered', () => {
    const family = r.trends.openings.find((row) => row.variation === null)!;
    const splits = [{
      dimension: 'color', key: family.color, label: family.color === 'w' ? 'White' : 'Black',
      games: family.games, wins: family.wins, draws: family.draws, losses: family.losses,
      score: family.score, score_low: family.score_low, score_high: family.score_high, accuracy: null,
    }];
    const data = { ...r, trends: { ...r.trends, openings: [family], splits } };
    const expanded = new Set([`op:${family.color}:${family.name}`]);
    expect(renderOpenings(data, state(data, { expanded }))).not.toContain('ins-benchmark');
    expect(renderOpenings(r, s)).not.toContain('data-variation=');
  });

  it('opening rows expand to their games and the sort marks the header', () => {
    const key = `${r.trends.openings[0]?.color}:${r.trends.openings[0]?.name}`;
    const open = renderOpenings(r, state(r, { expanded: new Set([`op:${key}`]), openingSort: { key: 'score', dir: 'asc' } }));
    expect(open).toContain('aria-sort="ascending"');
    expect(open).toContain('Games in this opening');
    expect(renderOpenings(r, s)).not.toContain('Games in this opening');
  });

  it('drills families down to variations and keeps one-game families in the tail', () => {
    const family = r.trends.openings.find((row) =>
      row.variation === null && r.trends.openings.some((child) => child.family === row.family && child.color === row.color && child.variation != null),
    );
    expect(family).toBeDefined();
    const key = `${family?.color}:${family?.name}`;
    const rareBase = r.trends.openings[0]!;
    const rare = {
      ...rareBase,
      name: 'Rare Opening',
      family: 'Rare Opening',
      variation: null,
      games: 1,
      wins: 0,
      draws: 1,
      losses: 0,
      score: 0.5,
      game_ids: [rareBase.game_ids[0]!],
      example_ids: [rareBase.game_ids[0]!],
    };
    const withRare = { ...r, trends: { ...r.trends, openings: [...r.trends.openings, rare] } };
    const open = renderOpenings(withRare, state(withRare, { expanded: new Set([`op:${key}`]) }));
    expect(open).toContain('Variations');
    expect(open).toContain('data-variation=');
    expect(open).toContain('Rare Opening');
    expect(open).not.toContain('No opening has been played twice yet');
  });

  it('shows the analysed count with a progress bar and the analyse button', () => {
    const bar = renderAnalysedBar(s);
    expect(bar).toContain(`<b>${r.games_analysed}</b> of <b>${r.games_considered}</b> games analysed`);
    expect(bar).toContain('role="progressbar"');
    expect(bar).toContain(`Analyse ${r.games_considered - r.games_analysed} more`);
  });

  it('while analysing, the button becomes progress with a stop control', () => {
    const bar = renderAnalysedBar(state(r, { analyse: { running: true, finished: 4, failed: 1, total: 60, pending: 3 } }));
    expect(bar).toContain('Analysing 5 of 60');
    expect(bar).toContain('data-action="stop-analyse"');
    expect(bar).not.toContain('data-action="analyse-rest"');
  });

  it('renders the three filters with the current values selected', () => {
    const f = renderFilters({ speed: 'blitz', colour: 'b', period: '90d' });
    expect(f).toContain('<option value="blitz" selected>');
    expect(f).toContain('<option value="b" selected>');
    expect(f).toContain('<option value="90d" selected>');
  });

  it('offers the past day right after All time in the period menu', () => {
    const f = renderFilters({ ...DEFAULT_INSIGHTS_FILTERS, period: '1d' });
    expect(f).toContain('<option value="1d" selected>Past day</option>');
    expect(f.indexOf('value="all"')).toBeLessThan(f.indexOf('value="1d"'));
    expect(f.indexOf('value="1d"')).toBeLessThan(f.indexOf('value="3d"'));
  });

  it('keeps only the last 24 hours of games for the past day', () => {
    const all = facts(60);
    const filter = wireFilter({ ...DEFAULT_INSIGHTS_FILTERS, period: '1d' }, NOW, 0);
    const r = buildPreviewInsights(all, filter, NOW, '', 60);
    // One game a day: today's and the one exactly 24 hours old.
    expect(r.games_considered).toBe(2);
  });
});

describe('requested insights UX', () => {
  it('marks the highlighted speed as pressed, and none once the highlight is cleared', () => {
    const r = report(40);
    const on = renderProgress(r, state(r));
    expect(on).toMatch(/data-action="accuracy-tab" data-series="blitz" aria-pressed="true"/);
    expect(on).toMatch(/data-action="rating-tab" data-series="blitz" aria-pressed="true"/);
    const off = renderProgress(r, state(r, { speedTab: '', ratingTab: '' }));
    expect(off).toContain('data-action="accuracy-tab"');
    expect(off).not.toContain('aria-pressed="true"');
  });

  it('names the platform of a rating line when a speed was played on several', () => {
    const r = report(40);
    const line = r.trends.rating[0]!;
    const rating = [{ ...line, platform: 'chesscom' as const }, { ...line, platform: 'lichess' as const, points: line.points.slice(0, 5) }];
    const html = renderProgress({ ...r, trends: { ...r.trends, rating } }, state(r));
    expect(html).toContain('data-series="rapid:chesscom"');
    expect(html).toContain('Rapid · chess.com');
    expect(html).toContain('Rapid · Lichess');
  });

  it('compares the last 20 games only with 20 full games before them', () => {
    expect(report(39).summary.previous_accuracy).toBeNull();
    expect(report(4).cohort!.metrics.every((m) => m.status === 'insufficient_data')).toBe(true);
  });

  it('labels the accuracy method and switches every preview accuracy figure and trend', () => {
    const toggle = renderAccuracyMethod('chess_com_style');
    expect(toggle).toContain('data-method="chess_com_style" aria-pressed="true"');
    expect(toggle).toContain('data-method="lichess" aria-pressed="false"');
    const all = facts(60);
    const lichess = buildPreviewInsights(all, {}, NOW, '', 60, 0, 'lichess');
    const chessCom = buildPreviewInsights(all, {}, NOW, '', 60, 0, 'chess_com_style');
    expect(chessCom.summary.mean_accuracy).not.toBe(lichess.summary.mean_accuracy);
    expect(chessCom.trends.accuracy[0]?.points[0]?.value).not.toBe(lichess.trends.accuracy[0]?.points[0]?.value);
    expect(chessCom.trends.phases.map((p) => p.accuracy)).not.toEqual(lichess.trends.phases.map((p) => p.accuracy));
    expect(renderProgress(chessCom, state(chessCom, { accuracyMethod: 'chess_com_style' }))).toContain('chess.com-style estimate');
  });

  it('puts conversion results and engine expectations in points over the same games', () => {
    const base = report(60);
    const r: InsightsReport = {
      ...base,
      trends: {
        ...base.trends,
        conversion: {
          winning_games: 36,
          winning_won: 12,
          winning_drawn: 7,
          winning_lost: 17,
          winning_score: 15.5,
          winning_expected_points: 26.1,
          losing_games: 20,
          losing_saved_points: 2,
          losing_expected_points: 2.6,
        },
      },
    };
    const html = renderConversion(r);
    expect(html).toContain('From winning positions (36 games)');
    expect(html).toContain('You scored 43.1%');
    expect(html).toContain('15.5 / 36');
    expect(html).toContain('engine curve expects 26.1 / 36 (72.5%)');
    expect(html).toContain('-10.6 points');
    expect(html).toContain('From losing positions (20 games)');
    expect(html).toContain('engine curve expects 2.6 / 20 (13.0%)');
  });

  it('lists only owner Brilliant moves with thumbnails, dates and exact-ply review links', () => {
    const base = report(30);
    const brief = Object.values(base.games)[0]!;
    const moves: BrilliantMove[] = [
      { game_id: brief.id, ply: 3, san: 'Nf3', uci: 'g1f3', class: 'brilliant', fen_after: 'rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq - 2 2', color: 'w', started_at: NOW - DAY },
      { game_id: brief.id, ply: 5, san: 'Bb5', uci: 'f1b5', class: 'great', fen_after: 'rnbqkbnr/pppppppp/8/1B6/8/5N2/PPPPPPPP/RNBQK2R b KQkq - 3 3', color: 'w', started_at: NOW - DAY },
    ];
    const r = { ...base, brilliants: moves };
    const html = renderBrilliants(r, state(r));
    expect(html).toContain('Brilliant moves');
    expect(html).toContain('1 Brilliant');
    expect(html).not.toContain('Brilliant and Great moves');
    expect(html).not.toContain('data-class="great"');
    expect(html).not.toContain('1 Great');
    expect(html).toContain('data-fen-after=');
    expect(html).toContain('class="ins-brilliant-date"');
    expect(html).toContain(`#/review/${encodeURIComponent(brief.id)}?ply=3`);
    expect(html).toContain('2. Nf3');
    expect(html).not.toContain('3. Bb5');
    expect(html).toContain('&lt;img src=x onerror=alert(1)&gt;');
    expect(html).not.toContain('<img src=x onerror=alert(1)>');
    const empty = { ...base, brilliants: [] };
    expect(renderBrilliants(empty, state(empty))).toContain('No Brilliant moves in this period');
    const onlyGreat = { ...base, brilliants: moves.filter((m) => m.class === 'great') };
    expect(renderBrilliants(onlyGreat, state(onlyGreat))).toContain('No Brilliant moves in this period');
  });
});

describe('the preview report', () => {
  it('respects the colour and speed filters and the established gate', () => {
    const all = report(240);
    const white = buildPreviewInsights(facts(240), { color: 'w' }, NOW, '', 240);
    expect(white.games_considered).toBe(120);
    expect(all.games_considered).toBe(240);
    for (const c of all.claims) {
      if (c.status === 'established') expect(c.n).toBeGreaterThanOrEqual(20);
      expect(c.example_ids.every((id) => c.game_ids.includes(id))).toBe(true);
    }
    for (const id of all.claims.flatMap((c) => c.example_ids)) expect(all.games[id]).toBeDefined();
  });
});

function principleRow(id: PrincipleInsight['id'], over: Partial<PrincipleInsight> = {}): PrincipleInsight {
  return {
    id,
    label: PRINCIPLE_LABELS[id],
    phase: id === 'develop' || id === 'centre' || id === 'castle' ? 'opening' : 'middlegame',
    rule: `Rule of ${id}.`,
    games: 0,
    observations: 0,
    violations: 0,
    games_with_violations: 0,
    violation_rate: null,
    recent_rate: null,
    previous_rate: null,
    recent_observations: 0,
    previous_observations: 0,
    kind: 'observation',
    trend: null,
    status: 'emerging',
    examples: [],
    ...over,
  };
}

function withPrinciples(over: Partial<Record<PrincipleInsight['id'], Partial<PrincipleInsight>>>, base = report(240)): InsightsReport {
  return { ...base, principles: PRINCIPLE_IDS.map((id) => principleRow(id, over[id])) };
}

describe('the principles panel', () => {
  const example = {
    game_id: 'chesscom:101',
    ply: 7,
    san: 'Qh5',
    title: 'Queen out before the minor pieces',
    explanation: '4. Qh5 brings the queen from d1 to h5 while 4 of 4 minor pieces still stand at home.',
    started_at: NOW - DAY,
  };

  it('sits after the findings and the move charts', () => {
    const html = inView(withPrinciples({}), 'tactics');
    const at = (s: string) => html.indexOf(s);
    expect(at('id="insFindH"')).toBeGreaterThan(-1);
    expect(at('id="insMovesH"')).toBeGreaterThan(at('id="insFindH"'));
    expect(at('id="insPrH"')).toBeGreaterThan(at('id="insMovesH"'));
  });

  it('shows all eight cards in two phase groups', () => {
    const html = renderPrinciples(withPrinciples({}), state(null));
    expect(html.match(/<article class="prx"/g)).toHaveLength(8);
    expect(html).toContain('data-phase="opening"');
    expect(html).toContain('data-phase="middlegame"');
    for (const id of PRINCIPLE_IDS) expect(html).toContain(`data-principle="${id}"`);
  });

  it('below 20 checked moves a row is emerging and says how many more it needs, never a weakness', () => {
    const r = withPrinciples({ develop: { games: 3, observations: 12, violations: 8, games_with_violations: 3, violation_rate: 8 / 12, kind: 'observation', status: 'emerging' } });
    const html = renderPrinciples(r, state(r));
    const card = html.slice(html.indexOf('data-principle="develop"'), html.indexOf('data-principle="centre"'));
    expect(card).toContain('67%');
    expect(card).toContain('8 of 12 checked moves broke it');
    expect(card).toContain('8 more checked moves needed before this can count as a pattern.');
    expect(card).toContain('data-status="emerging"');
    expect(card).not.toContain('data-kind="weakness"');
    expect(card).not.toContain('class="ins-kind"');
  });

  it('an established weakness and an established strength are labelled as such', () => {
    const r = withPrinciples({
      pawns: { games: 9, observations: 30, violations: 9, games_with_violations: 7, violation_rate: 0.3, kind: 'weakness', status: 'established', examples: [example] },
      castle: { games: 9, observations: 24, violations: 0, violation_rate: 0, kind: 'strength', status: 'established' },
    });
    const html = renderPrinciples(r, state(r));
    expect(html).toContain('data-kind="weakness"');
    expect(html).toContain('data-kind="strength"');
    expect(html).toContain('Weakness');
    expect(html).toContain('Strength');
    expect(html).toContain('No move broke this rule in these games.');
    expect(html).not.toContain('needed before this can count as a pattern');
  });

  it('shows the newer and older halves and a trend only when the model has one', () => {
    const halves = { recent_rate: 0.1, previous_rate: 0.35, recent_observations: 18, previous_observations: 16, games: 10, observations: 34, violations: 8, violation_rate: 8 / 34 };
    const withTrend = withPrinciples({ rooks: { ...halves, trend: 'improving', kind: 'weakness', status: 'established' } });
    const html = renderPrinciples(withTrend, state(withTrend));
    expect(html).toContain('Newer games');
    expect(html).toContain('Older games');
    expect(html).toContain('10%');
    expect(html).toContain('35%');
    expect(html).toContain('data-trend="improving"');
    expect(html).toContain('Improving');
    const without = withPrinciples({ rooks: { ...halves, recent_observations: 6, previous_observations: 5, trend: null } });
    const plain = renderPrinciples(without, state(without));
    expect(plain).not.toContain('data-trend=');
    expect(plain).toContain('A trend needs at least 10 checked moves in each half');
  });

  it('every example opens the game at its exact ply', () => {
    const r = withPrinciples({ develop: { games: 1, observations: 6, violations: 1, games_with_violations: 1, violation_rate: 1 / 6, examples: [example] } });
    const html = renderPrinciples(r, state(r));
    expect(html).toContain('href="#/review/chesscom%3A101?ply=7"');
    expect(html).toContain('data-ply="7"');
    expect(html).toMatch(/4(\.|\u2026) Qh5/);
    expect(html).toContain('brings the queen from d1 to h5');
    expect(html).toMatch(/aria-label="Open 4(\.|\u2026) Qh5 in Review/);
  });

  it('a rule that never applied looks intentional, not broken', () => {
    const html = renderPrinciples(withPrinciples({}), state(null));
    expect(html).toContain('No checked moves yet');
    expect(html).toContain('This rule has not applied in your analysed games yet.');
    expect(html).toContain('data-empty="true"');
  });

  it('has a real empty state before anything is analysed, and for games with no data', () => {
    const none = { ...report(30, 'unanalysed'), principles: [] };
    expect(renderPrinciples(none, state(none))).toContain('Principles appear once games are analysed');
    const noData = { ...report(30), principles: [] };
    expect(renderPrinciples(noData, state(noData))).toContain('No principle data in the analysed games yet');
  });

  it('says plainly that the counts are descriptive and carry no population baseline', () => {
    const html = renderPrinciples(withPrinciples({}), state(null));
    expect(html).toContain('not a comparison with other players');
    expect(html).toContain('at least 20% of 20 or more checked moves');
  });

  it('escapes example text', () => {
    const r = withPrinciples({ develop: { games: 1, observations: 3, violations: 1, violation_rate: 1 / 3, examples: [{ ...example, title: '<i>x</i>', explanation: '<script>1</script>' }] } });
    const html = renderPrinciples(r, state(r));
    expect(html).not.toContain('<script>1</script>');
    expect(html).toContain('&lt;script&gt;');
  });
});

describe('recurring positions and stored depths', () => {
  it('compares choices across distinct games and links their exact plies', () => {
    const games = facts(3, 1);
    games[0].positions = [
      { fen: '4k3/8/8/8/8/8/R7/4K3 w - - 1 15', uci: 'a2a4', san: 'Ra4', ply: 29, ep_loss: 0.02 },
      { fen: '4k3/8/8/8/8/8/R7/4K3 w - - 8 22', uci: 'a2a3', san: 'Ra3', ply: 43, ep_loss: 0.22 },
    ];
    games[1].positions = [
      { fen: '4k3/8/8/8/8/8/R7/4K3 w - - 0 18', uci: 'a2a3', san: 'Ra3', ply: 35, ep_loss: 0.10 },
    ];
    const r = buildPreviewInsights(games, {}, NOW, '', 3);
    expect(r.recurring_positions).toHaveLength(1);
    expect(r.recurring_positions?.[0].games).toBe(2);
    const html = inView(r, 'openings');
    expect(html).toContain('Recurring positions');
    expect(html).toContain('#/review/chesscom%3A100?ply=29');
    expect(html).toContain('#/review/chesscom%3A101?ply=35');
    expect(html).not.toContain('?ply=43');
    expect(html).toContain('10.0 pp');
    expect(html).not.toContain('<img src=x');
  });

  it('shows counts at each stored depth and queues only the loaded missing IDs', () => {
    const games = facts(4);
    games[0].analysisDepth = 12;
    games[1].analysisDepth = 18;
    games[2].analysisDepth = 18;
    const r = buildPreviewInsights(games, {}, NOW, '', 4);
    expect(renderDepths(r)).toContain('Depth 12 <b>1</b>');
    expect(renderDepths(r)).toContain('Depth 18 <b>2</b>');
    expect(renderDepths(r)).toContain('1 game has only a fast pass');
    expect(renderAnalysedBar(state(r))).toContain('Analyse 1 more');
  });
});

describe('views', () => {
  const r = report(240);

  it('links every view by its own address and marks the open one', () => {
    const html = renderViewLinks('time');
    for (const href of ['#/insights', '#/insights/openings', '#/insights/tactics', '#/insights/time', '#/insights/progress']) expect(html).toContain(`href="${href}"`);
    expect(html).toMatch(/data-ins-view="time" aria-current="page"/);
    expect(html.match(/aria-current/g)).toHaveLength(1);
  });

  it('lists the sections of a long view once, in page order, with matching anchors', () => {
    const s = state(r, { view: 'tactics' });
    const ids = insightsSections(s).map((x) => x.id);
    expect(ids).toEqual(['findings', 'moves', 'motifs', 'principles', 'quality', 'brilliants']);
    const html = renderBody(s);
    let last = -1;
    for (const id of ids) {
      expect(html).toContain(`data-ins-jump="${id}"`);
      const at = html.indexOf(`id="ins-s-${id}"`);
      expect(at).toBeGreaterThan(last);
      last = at;
    }
    expect(html).toMatch(/data-ins-jump="findings" class="is-current"/);
    expect(inView(r, 'tactics', { section: 'principles' })).toMatch(/data-ins-jump="principles" class="is-current"/);
    expect(inView(r, 'tactics', { section: 'gone' })).toMatch(/data-ins-jump="findings" class="is-current"/);
    expect(renderBody(state(r))).not.toContain('class="ins-nav"');
  });

  it('says whether play is improving, or that it is too early', () => {
    const with_ = (recent: number | null, previous: number | null) => {
      const x = { ...r, summary: { ...r.summary, recent_accuracy: recent, previous_accuracy: previous } };
      return renderBetter(x, state(x));
    };
    expect(with_(80, 77)).toContain('up 3.0 points');
    expect(with_(75, 77)).toContain('down 2.0 points');
    expect(with_(77, 77)).toContain('holding level');
    expect(with_(77, null)).toContain('Too early to say');
    expect(with_(80, 77)).toContain('href="#/insights/progress"');
    expect(with_(80, 77)).toContain(`${r.summary.wins} won`);
  });

  it('points from the overview to the other findings without repeating them', () => {
    const html = renderHighlights(r, state(r));
    const total = INSIGHTS_VIEWS.reduce((n, view) => n + viewClaims(r, view).length, 0);
    expect(total).toBe(r.claims.length - r.focus.length);
    const counted = [...html.matchAll(/(\d+) more findings?:/g)].reduce((n, m) => n + Number(m[1]), 0);
    expect(counted).toBe(total);
    for (const c of r.claims) expect(html).not.toContain(c.title);
  });

  it('keeps an opened disclosure open when it is drawn again', () => {
    expect(renderBody(state(r))).toContain('data-more="method">');
    expect(renderBody(state(r, { expanded: new Set(['more:method']) }))).toContain('data-more="method" open>');
  });

  it('charts without games of their own lead to games all the same', () => {
    const none = { ...r, claims: [], focus: [] };
    const html = inView(none, 'tactics');
    for (const key of ['phases', 'causes']) expect(html).toMatch(new RegExp(`data-more="${key}">.*?Your least accurate games.*?class="gchip"`, 's'));
    const timeHtml = renderTime(none, state(none));
    expect(timeHtml).toMatch(/data-more="pressure">.*?class="gchip"/s);
    expect(inView(r, 'progress')).toMatch(/data-more="split:color:w">.*?class="gchip"/s);
  });

  it('notes the analysed denominator on the lost-on-time tile when some flagged losses are unanalysed', () => {
    const partial = {
      ...r,
      trends: {
        ...r.trends,
        time: { ...r.trends.time, losses: 20, losses_on_time: 10, flagged_from_equal: 3, flagged_analysed: 4 },
      },
    };
    expect(renderTime(partial, state(partial))).toContain('3 of 4 analysed when the position was at least equal');
    const allAnalysed = {
      ...r,
      trends: {
        ...r.trends,
        time: { ...r.trends.time, losses: 20, losses_on_time: 10, flagged_from_equal: 3, flagged_analysed: 10 },
      },
    };
    expect(renderTime(allAnalysed, state(allAnalysed))).toContain('3 when the position was at least equal');
  });

  it('uses plain words', () => {
    expect(allViews(r)).not.toMatch(/5-axis|chess dna|bottleneck/i);
    const few = report(12, 'few');
    expect(allViews(few)).not.toMatch(/5-axis|chess dna|bottleneck/i);
  });
});

describe('skills and patterns across games', () => {
  it('shows the five skill areas and the peer comparison, each area linked to its view', () => {
    const r = report(120);
    const html = renderBody(state(r));
    expect(html).toContain('Your skills');
    expect(html).toContain('class="dna-svg"');
    expect(html).toContain('You vs typical');
    for (const axis of ['Openings', 'Tactics', 'Blunder Control', 'Conversion', 'Clock']) {
      expect(html).toContain(`aria-label="Open ${axis}"`);
    }
    expect(html).toContain('data-ins-target="conversion"');
  });

  it('marks the skills provisional for 5..19 analysed games', () => {
    const r = report(12, 'few');
    expect(r.games_analysed).toBeGreaterThanOrEqual(5);
    expect(r.games_analysed).toBeLessThan(20);
    const html = renderSkillProfile(r);
    expect(html).toContain('data-provisional="true"');
    expect(html).toContain(`${r.games_analysed}/20 games`);
  });

  it('renders the Tactics Motif Collection with Found / Missed / Allowed counts and clickable ply links', () => {
    const r = report(120);
    const html = renderTacticsMotifs(r, state(r));
    expect(html).toContain('Tactics motif collection');
    expect(html).toContain('data-motif="fork"');
    expect(html).toContain('Found');
    expect(html).toContain('Missed');
    expect(html).toContain('Allowed');
    expect(html).toMatch(/#\/review\/[^"]+\?ply=\d+/);
    expect(html).not.toContain('<img src=x');
  });

  it('renders the Conversion Ladder and reveals clickable boards behind these numbers when expanded', () => {
    const r = report(120);
    const closed = renderConversionLadder(r, state(r));
    expect(closed).toContain('Conversion ladder');
    expect(closed).toContain('+3 pawns ahead');
    expect(closed).toContain('+5 pawns ahead');
    expect(closed).toContain('+8 pawns ahead');
    expect(closed).toContain('-3 pawns behind');
    expect(closed).toContain('Boards behind these numbers');
    expect(closed).not.toContain('class="lad-boards"');

    const open = renderConversionLadder(r, state(r, { expanded: new Set(['ladder:3']) }));
    expect(open).toContain('class="lad-boards"');
    expect(open).toContain('Hide boards');
    expect(open).toMatch(/#\/review\/[^"]+\?ply=\d+/);
  });

  it('renders Game Quality Bands with the stacked bar and four bands', () => {
    const r = report(120);
    const html = renderGameBands(r, state(r));
    expect(html).toContain('Game quality bands');
    expect(html).toContain('class="qband-bar"');
    for (const band of ['Spotless', 'Clean', 'Had a blunder', 'Thrown by one move']) {
      expect(html).toContain(band);
    }
    expect(html).toContain('class="gchip"');
  });

  it('shows no skills when nothing is analysed', () => {
    expect(renderBody(state(report(30, 'unanalysed')))).not.toContain('Your skills');
  });
});
