import { hourKey, isDateOnly, localClock } from './insightsTime';
import type { AnalysisProgress, RequestOutcome } from '../data/appTypes';
import type {
  Claim,
  ClaimFamily,
  ClaimKind,
  ClaimStatus,
  FocusItem,
  GameBrief,
  InsightsFilterWire,
  InsightsReport,
  OpeningRow,
  PrincipleInsight,
  PrincipleTrend,
  SplitRow,
} from '../data/insightsTypes';
import type { Color, Speed } from '../data/types';
import type { InsightsViewName } from './router';
import { isTerminal } from './library';
import { PERIODS, periodSince, type PeriodKey } from './periods';
import { documentLanguage, formatDecimal, formatNumber, formatPercent, formatPercentValue, t as tr } from '../i18n';
import { insightsUnit } from '../i18n/findings';

export { PERIODS, type PeriodKey };

/** Pure logic of the Insights screen: filters, view state, claim wording, table sorting, the analyse-rest queue. */

/* ----------------------------------------------------------------------- filters */


export interface InsightsFilters {
  speed: Speed | '';
  colour: Color | '';
  period: PeriodKey | `year-${number}` | `month-${number}-${number}`;
}

export const DEFAULT_INSIGHTS_FILTERS: InsightsFilters = { speed: '', colour: '', period: 'all' };

export function activeInsightsFilters(f: InsightsFilters): number {
  return (f.speed ? 1 : 0) + (f.colour ? 1 : 0) + (f.period !== 'all' ? 1 : 0);
}

export function periodLabel(period: InsightsFilters['period']): string {
  const [kind, year, month] = period.split('-');
  if (kind === 'year') return tr('period.yearInChess', { year });
  if (kind === 'month') return new Date(+year, +month - 1).toLocaleDateString(documentLanguage(), { month: 'long', year: 'numeric' });
  return PERIODS.find(p => p.key === period)?.label ?? tr('period.all');
}

export function calendarPeriods(now: Date): InsightsFilters['period'][] {
  const options: InsightsFilters['period'][] = [];
  for (let i = 0; i < 10; i++) options.push(`year-${now.getFullYear() - i}`);
  for (let i = 0; i < 12; i++) {
    const start = new Date(now.getFullYear(), now.getMonth() - i, 1);
    options.push(`month-${start.getFullYear()}-${start.getMonth() + 1}`);
  }
  return options;
}

/** The wire filter for the screen's filters. `now` and the timezone offset are explicit for tests. */
export function wireFilter(f: InsightsFilters, now: number, tzOffsetMin?: number): InsightsFilterWire {
  const [kind, year, month] = f.period.split('-');
  // Local calendar boundaries can have different UTC offsets across DST.
  const range = kind === 'year' || kind === 'month' ? {
    since_ms: new Date(+year, month ? +month - 1 : 0, 1).getTime(),
    until_ms: new Date(+year, month ? +month : 12, 1).getTime() - 1,
    date_only_from: Date.UTC(+year, month ? +month - 1 : 0, 1),
    date_only_to: Date.UTC(+year, month ? +month : 12, 0),
  } : { since_ms: periodSince(f.period, now) };
  return {
    speed: f.speed || null,
    color: f.colour || null,
    platform: null,
    ...range,
    ...(tzOffsetMin == null ? localClock(now) : { tz_offset_min: tzOffsetMin }),
  };
}

/* ------------------------------------------------------------------- view state */

export type InsightsViewKind =
  | 'loading'
  | 'error'
  | 'empty-archive'
  | 'no-match'
  | 'nothing-analysed'
  | 'ready';

/** Which of the screen's states a loaded (or failed, or pending) report is in. */
export function viewKind(report: InsightsReport | null, loading: boolean, error: string | null): InsightsViewKind {
  if (error && !report) return 'error';
  if (!report) return loading ? 'loading' : 'loading';
  if (report.archive_total === 0) return 'empty-archive';
  if (report.games_considered === 0) return 'no-match';
  if (report.games_analysed === 0) return 'nothing-analysed';
  return 'ready';
}

export interface AnalysedShare {
  analysed: number;
  total: number;
  /** 0..100 */
  percent: number;
  missing: number;
}

export function analysedShare(r: Pick<InsightsReport, 'games_analysed' | 'games_considered'>): AnalysedShare {
  const total = r.games_considered;
  return {
    analysed: r.games_analysed,
    total,
    percent: total === 0 ? 0 : Math.round((r.games_analysed / total) * 100),
    missing: Math.max(0, total - r.games_analysed),
  };
}

/** How many more analysed games the first claim needs, or 0 when the gate is passed. */
export function gamesUntilGate(r: Pick<InsightsReport, 'games_analysed' | 'min_established_n'>): number {
  return Math.max(0, r.min_established_n - r.games_analysed);
}

/* ---------------------------------------------------------------------- wording */

const FAMILY_LABEL: Record<ClaimFamily, string> = {
  get openings() { return tr('insights.openings'); },
  get phases() { return tr('insights.gamePhases'); },
  get errors() { return tr('insights.errors'); },
  get time() { return tr('summary.time'); },
  get conversion() { return tr('insights.conversion'); },
  get splits() { return tr('insights.colourSpeedHour'); },
  get trends() { return tr('insights.progress'); },
};

export const familyLabel = (f: ClaimFamily): string => FAMILY_LABEL[f] ?? f;

export const STATUS_LABEL: Record<ClaimStatus, string> = {
  get established() { return tr('insights.status.established'); },
  get emerging() { return tr('insights.status.emerging'); },
  get resolved() { return tr('insights.status.resolved'); },
  get stale() { return tr('insights.status.stale'); },
};

export const STATUS_HINT: Record<ClaimStatus, string> = {
  get established() { return tr('insights.atLeast20ObservationsIn'); },
  get emerging() { return tr('insights.fewerThan20ObservationsSo'); },
  get resolved() { return tr('insights.itHeldOnYourOlder'); },
  get stale() { return tr('insights.staleHelp'); },
};

const MINUS = '\u2212';

function signed(n: number, digits: number): string {
  const v = Number(n.toFixed(digits));
  if (v === 0) return '0';
  return `${v > 0 ? '+' : MINUS}${formatDecimal(Math.abs(v), digits)}`;
}

/** How a claim's figures are shown: scaled, rounded and with the short name of their unit. */
function effectScale(c: Pick<Claim, 'unit' | 'basis'>): { by: number; digits: number; unit: 'pts' | 'acc' | 'rating' | null; plain: boolean } {
  switch (c.unit) {
    case 'share':
      return { by: 100, digits: 0, unit: c.basis === 'descriptive' ? null : 'pts', plain: c.basis === 'descriptive' };
    case 'accuracy_points':
      return { by: 1, digits: 1, unit: 'acc', plain: false };
    case 'rating_points':
      return { by: 1, digits: 0, unit: 'rating', plain: false };
    case 'points':
      return { by: 1, digits: 2, unit: null, plain: false };
  }
}

const effectUnit = (unit: 'pts' | 'acc' | 'rating' | null): string => (unit ? ` ${tr(`insightsLabel.effect.${unit}`)}` : '');

/** The effect and its interval as shown, without words or number formats: the same in every language. */
export function effectFigures(c: Pick<Claim, 'unit' | 'effect' | 'ci_low' | 'ci_high' | 'basis'>): number[] {
  const { by, digits } = effectScale(c);
  return [c.effect, c.ci_low, c.ci_high].map((n) => Number((n * by).toFixed(digits)));
}

/** The effect in the claim's own unit: a difference for tested claims, the value itself for counted facts. */
export function formatEffect(c: Pick<Claim, 'unit' | 'effect' | 'basis'>): string {
  const { by, digits, unit, plain } = effectScale(c);
  return plain ? formatPercent(c.effect) : `${signed(c.effect * by, digits)}${effectUnit(unit)}`;
}

/** `95% interval −31 to −9 pts`, or null when the claim carries no interval. */
export function formatInterval(c: Pick<Claim, 'unit' | 'ci_low' | 'ci_high' | 'basis' | 'effect'>): string | null {
  if (c.ci_low === c.ci_high) return null;
  const { by, digits, unit: name, plain } = effectScale(c);
  const f = (n: number): string => (plain ? formatPercent(n) : signed(n * by, digits));
  // The rating's unit stands with the effect it belongs to.
  const unit = name === 'rating' ? '' : effectUnit(name);
  return tr('insights.interval', { value: f(c.ci_low), value2: f(c.ci_high), unit });
}

/** `40 games`. */
export function formatN(c: Pick<Claim, 'n' | 'n_unit'>): string {
  return `${formatNumber(c.n)} ${insightsUnit(c.n_unit, c.n)}`;
}

/** The unit of `needs_more`: more than the sample itself lacks can only mean games. */
export function needsMoreUnit(c: Pick<Claim, 'n' | 'needs_more' | 'n_unit'>, min: number): string {
  return c.needs_more > Math.max(0, min - c.n) ? 'games' : c.n_unit;
}

/** One line telling what is missing before a claim can be established, or null. */
export function needsMoreText(
  c: Pick<Claim, 'n' | 'needs_more' | 'n_unit' | 'status'>,
  { min_established_n }: Pick<InsightsReport, 'min_established_n'>,
): string | null {
  if (c.status !== 'emerging' || c.needs_more <= 0) return null;
  const unit = insightsUnit(needsMoreUnit(c, min_established_n), c.needs_more);
  return tr('insights.moreNeededBeforeThisCan', { needs_more: c.needs_more, unit });
}

/** The estimated rating points, rounded as shown, or null when there is nothing to show. */
export function impactPoints(points: number | null | undefined): number | null {
  if (points == null || !Number.isFinite(points) || points <= 0) return null;
  return points >= 20 ? Math.round(points / 5) * 5 : Math.max(1, Math.round(points));
}

export function formatImpact(points: number | null | undefined): string | null {
  const rounded = impactPoints(points);
  return rounded === null ? null : tr('insights.aboutRating', { rounded });
}

export function kindLabel(k: ClaimKind): string {
  return k === 'weakness' ? tr('insights.weakness') : k === 'strength' ? tr('insights.strength') : tr('insights.observationLabel');
}

/* ------------------------------------------------------------------- claim lists */

export type ClaimFilter = 'all' | 'weakness' | 'strength' | 'resolved';

export function matchesClaimFilter(c: Claim, f: ClaimFilter): boolean {
  switch (f) {
    case 'all':
      return true;
    case 'weakness':
      return c.kind === 'weakness' && c.status !== 'resolved';
    case 'strength':
      return c.kind === 'strength' && c.status !== 'resolved';
    case 'resolved':
      return c.status === 'resolved';
  }
}

export function claimCounts(claims: Claim[]): Record<ClaimFilter, number> {
  const out: Record<ClaimFilter, number> = { all: 0, weakness: 0, strength: 0, resolved: 0 };
  for (const c of claims) for (const f of Object.keys(out) as ClaimFilter[]) if (matchesClaimFilter(c, f)) out[f] += 1;
  return out;
}

/** The Overview shows at most this many priorities. */
export const MAX_PRIORITIES = 3;

export const priorities = (r: Pick<InsightsReport, 'focus'>): FocusItem[] => r.focus.slice(0, MAX_PRIORITIES);

/** The view a finding belongs to. Errors made on a low clock or in a hurry sit with the clock. */
export function claimView(c: Pick<Claim, 'id' | 'family'>): Exclude<InsightsViewName, 'overview'> {
  switch (c.family) {
    case 'openings':
      return 'openings';
    case 'time':
    case 'conversion':
      return 'time';
    case 'splits':
    case 'trends':
      return 'progress';
    case 'errors':
      return /^errors:(pressure|rushed):/.test(c.id) ? 'time' : 'tactics';
    default:
      return 'tactics';
  }
}

/** The findings one view lists: its own, without the priorities the Overview already shows. */
export function viewClaims(r: Pick<InsightsReport, 'claims' | 'focus'>, view: InsightsViewName): Claim[] {
  const shown = new Set(priorities(r).map((f) => f.claim_id));
  return r.claims.filter((c) => !shown.has(c.id) && claimView(c) === view);
}

/** Average accuracy of the last 20 analysed games against the 20 before, or null without both. */
export function accuracyChange(s: Pick<InsightsReport['summary'], 'recent_accuracy' | 'previous_accuracy'>): { trend: 'up' | 'down' | 'level'; points: number } | null {
  if (s.recent_accuracy == null || s.previous_accuracy == null) return null;
  const points = s.recent_accuracy - s.previous_accuracy;
  return { trend: Math.abs(points) < 0.05 ? 'level' : points > 0 ? 'up' : 'down', points };
}

/* ---------------------------------------------------------- games behind a chart */

const OUTCOME_ORDER = { loss: 0, draw: 1, win: 2 } as const;

/** Games of one slice (a colour, speed, time of day or platform), losses first, then newest. */
export function splitGames(
  r: Pick<InsightsReport, 'games' | 'filter'> & { trends?: Pick<InsightsReport['trends'], 'splits'> },
  dimension: string,
  key: string,
  limit = 5,
): string[] {
  const row = r.trends?.splits.find((s) => s.dimension === dimension && s.key === key);
  if (row?.example_ids?.length) return row.example_ids.slice(0, limit);
  const matches = (g: GameBrief): boolean => {
    switch (dimension) {
      case 'color':
        return g.color === key;
      case 'speed':
        return g.speed === key;
      case 'hour':
        return g.started_at != null && !isDateOnly(g.started_at) && hourKey(g.started_at, r.filter) === key;
      case 'platform':
        if (g.platform != null) return g.platform === key;
        // Older reports lack a platform field. The report names a platform (`chess.com`); a game id starts with its code (`chesscom:`).
        return g.id.startsWith(`${key.toLowerCase().replace(/[^a-z]/g, '')}:`);
      default:
        return false;
    }
  };
  return Object.values(r.games)
    .filter((g) => g.outcome != null && matches(g))
    .sort((a, b) => OUTCOME_ORDER[a.outcome!] - OUTCOME_ORDER[b.outcome!] || (b.started_at ?? 0) - (a.started_at ?? 0))
    .slice(0, limit)
    .map((g) => g.id);
}

/** The analysed games with the lowest accuracy, for charts whose rows carry no games of their own. */
export function leastAccurateGames(r: Pick<InsightsReport, 'games'>, limit = 5): string[] {
  return Object.values(r.games)
    .filter((g) => g.accuracy != null)
    .sort((a, b) => a.accuracy! - b.accuracy! || (b.started_at ?? 0) - (a.started_at ?? 0))
    .slice(0, limit)
    .map((g) => g.id);
}

/* --------------------------------------------------------------------- openings */

export interface OpeningFilter {
  query: string;
  minimum: number;
}

export const ALL_OPENINGS: OpeningFilter = { query: '', minimum: 1 };

function searchable(value: string): string {
  return value.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().trim();
}

/** Keep the comparison pool independent of table filters. Children overlap their parent. */
export function openingResults(
  rows: OpeningRow[],
  sort: OpeningSort,
  colour: Color | '',
  filter = ALL_OPENINGS,
  splits: readonly SplitRow[] = [],
) {
  const families: OpeningRow[] = [];
  const children = new Map<string, OpeningRow[]>();
  const totals = { w: { games: 0, points: 0 }, b: { games: 0, points: 0 } };
  const key = (row: OpeningRow) => row.color + ':' + row.family;
  for (const row of rows) {
    if (colour && row.color !== colour) continue;
    if (row.variation !== null) {
      const group = children.get(key(row));
      if (group) group.push(row);
      else children.set(key(row), [row]);
      continue;
    }
    families.push(row);
    totals[row.color].games += row.games;
    totals[row.color].points += row.wins + row.draws / 2;
  }
  for (const split of splits) {
    if (split.dimension !== 'color' || (split.key !== 'w' && split.key !== 'b')) continue;
    if (split.games >= totals[split.key].games) {
      totals[split.key] = { games: split.games, points: split.wins + split.draws / 2 };
    }
  }

  const query = searchable(filter.query);
  const matches = (row: OpeningRow) => searchable(row.name + ' ' + (row.eco ?? '')).includes(query);
  const visible = families.filter((row) => row.games >= filter.minimum &&
    (!query || matches(row) || children.get(key(row))?.some(matches)));
  const results = sortOpenings(visible, sort, colour).map((row) => {
    const total = totals[row.color];
    const games = total.games - row.games;
    const points = total.points - row.wins - row.draws / 2;
    const comparison = games > 0 ? { games, score: points / games } : null;
    const variations = children.get(key(row)) ?? [];
    return { row, comparison, variations, match: query && !matches(row) ? variations.find(matches) : undefined };
  });
  return { results, total: families.length };
}

export type OpeningSortKey = 'name' | 'games' | 'score' | 'accuracy';
export interface OpeningSort {
  key: OpeningSortKey;
  dir: 'asc' | 'desc';
}

export const DEFAULT_OPENING_SORT: OpeningSort = { key: 'games', dir: 'desc' };

export function sortOpenings(rows: OpeningRow[], sort: OpeningSort, colour: Color | ''): OpeningRow[] {
  const dir = sort.dir === 'asc' ? 1 : -1;
  const value = (r: OpeningRow): number | string | null => {
    switch (sort.key) {
      case 'name':
        return r.name.toLowerCase();
      case 'games':
        return r.games;
      case 'score':
        return r.score;
      case 'accuracy':
        return r.opening_accuracy;
    }
  };
  return rows
    .filter((r) => !colour || r.color === colour)
    .sort((a, b) => {
      const va = value(a);
      const vb = value(b);
      if (va == null && vb == null) return a.name.localeCompare(b.name);
      if (va == null) return 1; // missing values always last
      if (vb == null) return -1;
      const c = typeof va === 'string' ? va.localeCompare(vb as string) : (va as number) - (vb as number);
      return c !== 0 ? c * dir : a.name.localeCompare(b.name) || (a.color < b.color ? -1 : 1);
    });
}

/** Header click: same key flips the direction, a new key starts at its natural direction. */
export function nextSort(current: OpeningSort, key: OpeningSortKey): OpeningSort {
  if (current.key === key) return { key, dir: current.dir === 'asc' ? 'desc' : 'asc' };
  return { key, dir: key === 'name' ? 'asc' : 'desc' };
}

/* ------------------------------------------------------------------ game labels */

export function briefLabel(b: GameBrief | undefined, id: string): string {
  if (!b) return id;
  const result = b.outcome === 'win' ? tr('insights.won') : b.outcome === 'loss' ? tr('insights.lost') : b.outcome === 'draw' ? tr('insights.drew') : '';
  const colour = b.color === 'w' ? tr('summary.white') : tr('summary.black');
  return tr('insights.opponent', { value: result ? tr('insights.resultWithColour', { result, colour }) : colour, opponent: b.opponent });
}

/* ------------------------------------------------------------ analyse the rest */

/**
 * Hands the unanalysed games to `request_analysis` a few at a time. The shell's queue already
 * serialises the engine; this only keeps the number of games *waiting* small so cancelling and
 * the engine status stay meaningful, and so a thousand-game archive does not enqueue a thousand
 * jobs in one tick.
 */
export class AnalyseQueue {
  private next = 0;
  private readonly waiting = new Set<string>();
  private stopped = false;
  finished = 0;
  failed = 0;

  constructor(
    private readonly ids: readonly string[],
    private readonly request: (id: string) => Promise<RequestOutcome>,
    private readonly onChange: () => void,
    private readonly maxWaiting = 3,
  ) {}

  get total(): number {
    return this.ids.length;
  }
  get pending(): number {
    return this.waiting.size;
  }
  get running(): boolean {
    return !this.stopped && (this.waiting.size > 0 || this.next < this.ids.length);
  }

  start(): void {
    this.stopped = false;
    this.pump();
  }

  stop(): void {
    this.stopped = true;
    this.onChange();
  }

  /** Feed `analysis-progress` events; a terminal one frees a slot. */
  onProgress(p: AnalysisProgress): void {
    if (!this.waiting.has(p.gameId)) return;
    if (p.index != null || !isTerminal(p.status)) return;
    this.waiting.delete(p.gameId);
    if (p.status === 'failed') this.failed += 1;
    else this.finished += 1;
    this.pump();
    this.onChange();
  }

  private pump(): void {
    while (!this.stopped && this.waiting.size < this.maxWaiting && this.next < this.ids.length) {
      const id = this.ids[this.next++] as string;
      this.waiting.add(id);
      void this.request(id).catch(() => {
        // The game could not be queued (no engine, not in the archive): count it and move on.
        if (this.waiting.delete(id)) {
          this.failed += 1;
          this.pump();
          this.onChange();
        }
      });
    }
    this.onChange();
  }
}

/* -------------------------------------------------------------------- principles */

/** Cut-offs of the descriptive weakness / strength labels (mirrors `openply_insights::principles`). */
export const PRINCIPLE_WEAKNESS_RATE = 0.2;
export const PRINCIPLE_STRENGTH_RATE = 0.05;
export const PRINCIPLE_MIN_HALF = 10;

export const TREND_LABEL: Record<PrincipleTrend, string> = {
  get improving() { return tr('insights.improving'); },
  get steady() { return tr('insights.steady'); },
  get worsening() { return tr('insights.worsening'); },
};

export const PRINCIPLE_STATUS_HINT: Record<ClaimStatus, string> = {
  get established() { return tr('insights.atLeast20CheckedMoves'); },
  get emerging() { return tr('insights.fewerThan20CheckedMoves'); },
  get resolved() { return tr('insights.resolvedRuleHelp'); },
  get stale() { return tr('insights.staleHelp'); },
};

/** `12%`; one decimal below 10% so a small rate does not read as zero. */
export function formatRate(rate: number | null): string {
  if (rate == null) return '\u2013';
  const pct = rate * 100;
  return pct > 0 && pct < 10 ? formatPercentValue(pct, 1) : formatPercentValue(Math.round(pct));
}

/** Checked moves still missing before a row can count as a pattern (0 once it can). */
export function principleNeeds(p: Pick<PrincipleInsight, 'observations'>, min: number): number {
  return Math.max(0, min - p.observations);
}

/** Share of the 20-move gate the row has reached, 0..1. */
export function principleProgress(p: Pick<PrincipleInsight, 'observations'>, min: number): number {
  return min <= 0 ? 1 : Math.min(1, p.observations / min);
}

/** The rows of one phase, in display order. */
export function principlesOfPhase(rows: PrincipleInsight[], phase: PrincipleInsight['phase']): PrincipleInsight[] {
  return rows.filter((p) => p.phase === phase);
}

/** Whether both halves have any checked move (so the two rates can be shown side by side). */
export function hasHalves(p: Pick<PrincipleInsight, 'recent_observations' | 'previous_observations'>): boolean {
  return p.recent_observations > 0 && p.previous_observations > 0;
}
