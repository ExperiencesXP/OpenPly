import { describe, expect, it } from 'vitest';
import { buildPreviewInsights, type PreviewFact } from '../data/previewInsights';
import type { InsightsReport } from '../data/insightsTypes';
import { DEFAULT_INSIGHTS_FILTERS, DEFAULT_OPENING_SORT, viewKind } from '../logic/insightsModel';
import { renderAnalysedBar, renderBody, renderFilters, renderFindings, renderFocus, renderGate, renderOpenings, type RenderState } from './insightsRender';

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
    analyse: null,
    engineReady: true,
    now: NOW,
    ...over,
  };
}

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
    expect(html).not.toContain('Focus next');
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
    expect(html).toContain('Results by opening');
    expect(html).not.toContain('Accuracy by phase');
    expect(html).not.toContain('class="ins-chart"');
  });

  it('says there is no engine yet when it is missing', () => {
    const html = renderBody(state(report(30, 'unanalysed'), { engineReady: false }));
    expect(html).toContain('No chess engine is set up yet');
  });
});

describe('too few games', () => {
  const r = report(12, 'few');
  it('tells how many more analysed games the gate needs', () => {
    const gate = renderGate(r, true);
    expect(r.games_analysed).toBeLessThan(20);
    expect(gate).toContain(`${r.games_analysed} games analysed`);
    expect(gate).toContain(`${20 - r.games_analysed} more games`);
    expect(gate).toContain('emerging');
  });
  it('no claim is established below the gate', () => {
    expect(r.claims.filter((c) => c.status === 'established')).toEqual([]);
  });
  it('an emerging claim says how many more it needs', () => {
    const html = renderFindings(r, state(r));
    if (r.claims.length > 0) expect(html).toMatch(/more (games|moves|losses|blunders) needed before this can be established/);
  });
  it('the focus section explains itself when there is nothing to rank', () => {
    const none = { ...r, focus: [], claims: [] };
    expect(renderFocus(none, state(none))).toContain('more would let a pattern be established');
  });
});

describe('a full report', () => {
  const r = report(240);
  const s = state(r);
  const html = renderBody(s);

  it('has every section', () => {
    for (const heading of ['Focus next', 'Progress', 'Results by opening', 'Moves and errors', 'Time and conversion', 'Colour, speed and hour', 'All findings']) {
      expect(html).toContain(heading);
    }
    expect(html).toContain('data-chart="accuracy"');
    expect(html).toContain('data-chart="rating"');
  });

  it('every claim card shows its sample size and links its games to Review', () => {
    const findings = renderFindings(r, s);
    expect(r.claims.length).toBeGreaterThan(0);
    for (const c of r.claims) {
      expect(findings).toContain(`data-claim="${c.id}"`);
      expect(findings).toContain(`#/review/${encodeURIComponent(c.example_ids[0] as string)}`);
    }
    expect(findings).toMatch(/\d+ (games|moves|losses|blunders)/);
    expect(findings).toContain('95% interval');
  });

  it('shows all games of a claim when it is expanded', () => {
    const c = r.claims.find((x) => x.game_ids.length > 6) as NonNullable<(typeof r.claims)[number]>;
    const closed = renderFindings(r, s);
    const open = renderFindings(r, state(r, { expanded: new Set([`cl:${c.id}`]) }));
    expect((open.match(/class="gchip"/g) ?? []).length).toBeGreaterThan((closed.match(/class="gchip"/g) ?? []).length);
    expect(open).toContain('Show fewer');
  });

  it('weaknesses carry advice, strengths do not', () => {
    for (const c of r.claims) {
      if (c.kind === 'weakness') expect(c.action).not.toBe('');
      if (c.kind === 'strength') expect(c.action).toBe('');
    }
  });

  it('the focus cards are ranked and each links example games', () => {
    expect(r.focus.length).toBeGreaterThan(0);
    const focus = renderFocus(r, s);
    expect(focus).toContain('data-rank="1"');
    expect(focus).toContain('Example games');
    expect(focus).toContain('about +');
  });

  it('filters the findings by kind', () => {
    const weak = renderFindings(r, state(r, { claimFilter: 'weakness' }));
    expect(weak).not.toContain('data-kind="strength"><header');
    expect(weak).toContain('aria-pressed="true"');
  });

  it('escapes opponent names', () => {
    const everything = renderBody(state(report(240), { expanded: new Set(report(240).claims.map((c) => `cl:${c.id}`)) }));
    expect(everything).not.toContain('<img src=x');
    expect(everything).toContain('&lt;img');
  });

  it('opening rows expand to their games and the sort marks the header', () => {
    const key = `${r.trends.openings[0]?.color}:${r.trends.openings[0]?.name}`;
    const open = renderOpenings(r, state(r, { expanded: new Set([`op:${key}`]), openingSort: { key: 'score', dir: 'asc' } }));
    expect(open).toContain('aria-sort="ascending"');
    expect(open).toContain('Games in this opening');
    expect(renderOpenings(r, s)).not.toContain('Games in this opening');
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
