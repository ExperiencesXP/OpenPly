import type { AnalysisPhase, AnalysisProgress, GameQuery, GameSort, LibraryRow, OwnerResult, OwnerSide, Platform, ReviewStatus } from '../data/appTypes';
import type { Color, GameResult, Speed } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';
import { deepenChoices, isTimeMode, type LimitSettings } from './timedAnalysis';
import { PERIODS, periodSince, type PeriodKey } from './periods';
import { formatMediumDate, formatNumber, formatShortDate, t, tn } from '../i18n';

/** Pure library logic: filters to queries, row facts, formatting, the virtual window. */

export interface LibraryFilters {
  platform: Platform | '';
  speed: Speed | '';
  colour: Color | '';
  result: GameResult | '';
  ownerResult: OwnerResult | '';
  reviewStatus: ReviewStatus | '';
  player: string;
  /** Opening name or ECO code. The key dates from when it held only a code; saved filters use it. */
  eco: string;
  tag: string;
  favourite: boolean;
  analysed: boolean;
  unanalysed: boolean;
  /** Show only practice/play-out games; ordinary views hide them. */
  practice: boolean;
  /** Played within this interval before now (`all` for any date). */
  period: PeriodKey;
  /** First and last local day played (`YYYY-MM-DD`), or empty. Used instead of `period`. */
  dateFrom: string;
  dateTo: string;
  /** Bounds on the opponent's rating, as typed. */
  opponentFrom: string;
  opponentTo: string;
  sort: GameSort;
}

export const DEFAULT_FILTERS: LibraryFilters = {
  platform: '',
  speed: '',
  colour: '',
  result: '',
  ownerResult: '',
  reviewStatus: '',
  player: '',
  eco: '',
  tag: '',
  favourite: false,
  analysed: false,
  unanalysed: false,
  practice: false,
  period: 'all',
  dateFrom: '',
  dateTo: '',
  opponentFrom: '',
  opponentTo: '',
  sort: 'newest_first',
};

export const LIBRARY_SELECTS: { key: keyof LibraryFilters; label: string; options: [string, string][] }[] = [
  { key: 'platform', get label() { return t('insights.platform'); }, get options(): [string, string][] { return [['', t('libraryView.library.anyPlatform')], ['chesscom', 'chess.com'], ['lichess', 'Lichess'], ['otb', t('libraryView.import.overTheBoard')], ['unknown', t('summary.other')], ['practice', t('libraryView.library.practice')]]; } },
  { key: 'speed', get label() { return t('insights.speed'); }, get options(): [string, string][] { return [['', t('insights.anySpeed')], ['bullet', t('insights.bullet')], ['blitz', t('insights.blitz')], ['rapid', t('insights.rapid')], ['classical', t('insights.classical')], ['daily', t('insights.daily')]]; } },
  { key: 'colour', get label() { return t('insights.colour'); }, get options(): [string, string][] { return [['', t('insights.eitherColour')], ['w', t('insights.filterWhite')], ['b', t('insights.filterBlack')]]; } },
  { key: 'result', get label() { return t('libraryView.library.result'); }, get options(): [string, string][] { return [['', t('libraryView.library.anyResult')], ['1-0', t('libraryView.library.whiteWon')], ['0-1', t('libraryView.library.blackWon')], ['1/2-1/2', t('libraryView.library.draw')]]; } },
  { key: 'ownerResult', get label() { return t('libraryView.library.myResult'); }, get options(): [string, string][] { return [['', t('libraryView.library.anyOwnerResult')], ['win', t('libraryView.library.iWon')], ['loss', t('libraryView.library.iLost')], ['draw', t('libraryView.library.iDrew')], ['mine', t('libraryView.library.myGames')], ['neither', t('libraryView.library.notMyGames')], ['both', t('libraryView.library.bothSidesMine')]]; } },
  { key: 'reviewStatus', get label() { return t('nav.review'); }, get options(): [string, string][] { return [['', t('libraryView.library.anyReviewState')], ['unreviewed', t('summary.notReviewed')], ['in_review', t('summary.inReview')], ['reviewed', t('summary.reviewed')]]; } },
  { key: 'period', get label() { return t('libraryView.library.played'); }, get options(): [string, string][] { return PERIODS.map((p): [string, string] => [p.key, p.key === 'all' ? t('libraryView.library.anyDate') : t(`period.${p.key}`)]); } },
];

export const PAGE_SIZE = 100;

const isEcoCode = (text: string): boolean => /^[A-E]\d\d$/i.test(text);

/** Spellings that do not matter in an opening search, as in the archive's `OPENING_FOLDS`. */
function foldOpening(text: string): string {
  return text.toLowerCase().normalize('NFD').replace(/[\p{M}'\u2019]/gu, '').replace(/ø/g, 'o').replace(/defence/g, 'defense');
}

const openingWords = (text: string): string[] => foldOpening(text).split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** The archive's `GameQuery.opening` rule, for the browser preview. */
export function matchesOpening(search: string, opening: { eco: string | null; name: string } | null): boolean {
  const name = foldOpening(opening?.name ?? '');
  const eco = (opening?.eco ?? '').toLowerCase();
  return openingWords(search).every((word) => name.includes(word) || (/^[a-e]\d{1,2}$/.test(word) && eco.startsWith(word)));
}

/** Local midnight at the start of a `YYYY-MM-DD` day (`plus` days later), or null for no valid day. */
function dayStart(day: string | null, plus = 0): number | null {
  const m = /^([1-9]\d{3})-(\d\d)-(\d\d)$/.exec(day ?? '');
  return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]) + plus).getTime() : null;
}

/** The same day as midnight UTC, where games with only a date stand. */
function utcDay(day: string | null): number | null {
  return dayStart(day) == null ? null : Date.parse(`${day}T00:00:00Z`);
}

/** Two bounds in either order: a range typed backwards means the same range. */
function ordered<T>(from: T | null, to: T | null): [T | null, T | null] {
  return from != null && to != null && from > to ? [to, from] : [from, to];
}

/** The first and last day that bound the list. Half-typed years do not count yet. */
function dayRange(f: LibraryFilters): [string | null, string | null] {
  const day = (value: string) => (dayStart(value) == null ? null : value);
  return ordered(day(f.dateFrom), day(f.dateTo));
}

function opponentRange(f: LibraryFilters): [number | null, number | null] {
  const rating = (value: string) => (/^\d{1,4}$/.test(value) ? Number(value) : null);
  return ordered(rating(f.opponentFrom), rating(f.opponentTo));
}

/** `now` is rounded down to the minute so the pages of one listing share the same date bound. */
export function queryFromFilters(f: LibraryFilters, offset: number, limit = PAGE_SIZE, now = Date.now()): GameQuery {
  const practiceView = f.practice || f.platform === 'practice';
  const opening = f.eco.trim();
  const [firstDay, lastDay] = dayRange(f);
  const [opponentMin, opponentMax] = opponentRange(f);
  const nextDay = dayStart(lastDay, 1);
  return {
    platform: f.platform || null,
    speed: f.speed || null,
    user_color: f.colour || null,
    result: f.result || null,
    owner_result: f.ownerResult || null,
    review_status: f.reviewStatus || null,
    player: f.player.trim() || null,
    opening_eco: isEcoCode(opening) ? opening.toUpperCase() : null,
    opening: isEcoCode(opening) ? null : opening || null,
    opponent_rating_min: opponentMin,
    opponent_rating_max: opponentMax,
    tag: f.tag || (practiceView ? 'practice' : null),
    required_tags: practiceView && f.tag ? ['practice'] : [],
    exclude_tag: practiceView ? null : 'practice',
    favourite_only: f.favourite,
    analysed_only: f.analysed,
    unanalysed_only: f.unanalysed,
    started_after: firstDay || lastDay ? dayStart(firstDay) : periodSince(f.period, Math.floor(now / 60_000) * 60_000),
    started_before: nextDay == null ? null : nextDay - 1,
    date_only_from: utcDay(firstDay),
    date_only_to: utcDay(lastDay),
    sort: f.sort,
    limit,
    offset,
  };
}

/** Filters other than the sort order that are switched on. */
export function activeFilterCount(f: LibraryFilters): number {
  return [f.platform, f.speed, f.colour, f.result, f.ownerResult, f.reviewStatus, f.player.trim(), openingWords(f.eco).length, f.tag].filter(Boolean).length +
    Number(opponentRange(f).some((bound) => bound != null)) +
    (f.favourite ? 1 : 0) +
    Number(f.analysed || f.unanalysed) +
    (f.practice ? 1 : 0) +
    Number(f.period !== 'all' || dayRange(f).some(Boolean));
}

/** The selects that stay on the toolbar; the rest wait behind "More filters". */
export function isPrimaryFilter(key: keyof LibraryFilters): boolean {
  return key === 'platform' || key === 'speed' || key === 'result';
}

/** Active filters whose control is out of sight while the panel is closed, for the button's badge. */
export function hiddenFilterCount(f: LibraryFilters, primaryVisible: boolean): number {
  const onToolbar = [f.player.trim(), ...(primaryVisible ? [f.platform, f.speed, f.result] : [])].filter(Boolean).length;
  return activeFilterCount(f) - onToolbar;
}

/** A chip's text for a range with one or both ends set. */
function rangeLabel(key: 'played' | 'opponent', from: string | null, to: string | null): string {
  if (from && to) return t(`libraryView.library.${key}Range`, { from, to });
  return from ? t(`libraryView.library.${key}Min`, { from }) : t(`libraryView.library.${key}Max`, { to: to ?? '' });
}

/** Active filters by name; `clear` lists the filter keys the chip resets. */
export function filterChips(f: LibraryFilters): { label: string; clear: string }[] {
  const chips: { label: string; clear: string }[] = [];
  const sel = (k: (typeof LIBRARY_SELECTS)[number]['key']) => LIBRARY_SELECTS.find((s) => s.key === k)?.options.find(([v]) => v === String(f[k]))?.[1] ?? '';
  if (f.player.trim()) chips.push({ label: t('libraryView.library.player', { value: f.player.trim() }), clear: 'player' });
  if (f.platform) chips.push({ label: sel('platform'), clear: 'platform' });
  if (f.speed) chips.push({ label: sel('speed'), clear: 'speed' });
  if (f.colour) chips.push({ label: sel('colour'), clear: 'colour' });
  if (f.result) chips.push({ label: sel('result'), clear: 'result' });
  if (f.ownerResult) chips.push({ label: sel('ownerResult'), clear: 'ownerResult' });
  if (f.reviewStatus) chips.push({ label: sel('reviewStatus'), clear: 'reviewStatus' });
  const opening = f.eco.trim();
  if (openingWords(opening).length) chips.push({ label: isEcoCode(opening) ? t('libraryView.library.eco', { value: opening.toUpperCase() }) : t('libraryView.library.openingChip', { value: opening }), clear: 'eco' });
  const [firstDay, lastDay] = dayRange(f).map((day) => { const at = dayStart(day); return at == null ? null : formatMediumDate(at); });
  if (firstDay || lastDay) chips.push({ label: rangeLabel('played', firstDay ?? null, lastDay ?? null), clear: 'dateFrom dateTo' });
  else if (f.period !== 'all') chips.push({ label: sel('period'), clear: 'period' });
  const [opponentMin, opponentMax] = opponentRange(f).map((rating) => (rating == null ? null : String(rating)));
  if (opponentMin || opponentMax) chips.push({ label: rangeLabel('opponent', opponentMin ?? null, opponentMax ?? null), clear: 'opponentFrom opponentTo' });
  if (f.favourite) chips.push({ label: t('libraryView.library.favourites'), clear: 'favourite' });
  if (f.analysed) chips.push({ label: t('insights.analysed'), clear: 'analysed' });
  if (f.unanalysed) chips.push({ label: t('libraryView.library.unanalysed'), clear: 'unanalysed' });
  if (f.practice) chips.push({ label: t('libraryView.library.practiceGames'), clear: 'practice' });
  if (f.tag) chips.push({ label: t('libraryView.library.tagMore', { value: f.tag }), clear: 'tag' });
  return chips;
}

/** Match SQLite's case-insensitive comparison for the browser preview. */
export function libraryTagKey(tag: string): string {
  return tag.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
}

/* ------------------------------------------------------------------ row facts */

/** `"Alice vs Bob"` back into its two names (the list command only sends the title). */
export function namesFromTitle(title: string): { white: string; black: string } {
  const at = title.indexOf(` ${t('libraryView.library.vs')} `);
  if (at < 0) return { white: title, black: '' };
  return { white: title.slice(0, at), black: title.slice(at + 4) };
}

/** The opening name carried in the subtitle (`"Opening \u00b7 1-0"`), or null for "Game". */
export function openingFromSubtitle(subtitle: string): string | null {
  const name = subtitle.split(' \u00b7 ')[0]?.trim();
  return name && name !== 'Game' ? name : null;
}

/** "Ply 17 from Alice vs Bob" for a game started from another game's position. */
export function originLabel(origin: { ply: number; label: string }): string {
  const from = origin.label.trim() || t('summary.anotherGame');
  return origin.ply > 0 ? t('libraryView.library.plyFromMore', { value: origin.ply, value2: from }) : t('libraryView.library.startPositionOfMore', { value: from });
}

/** The full owner relationship, preferring the backend's query-time derivation. */
export function ownerSideFor(row: LibraryRow, accountNames: ReadonlySet<string>): OwnerSide {
  if (row.owner_side) return row.owner_side;
  if (row.user_color === 'w') return 'white';
  if (row.user_color === 'b') return 'black';
  const { white, black } = row.white && row.black ? { white: row.white.name, black: row.black.name } : namesFromTitle(row.title);
  const w = accountNames.has(white.toLowerCase());
  const b = accountNames.has(black.toLowerCase());
  if (w && b) return 'both';
  if (w) return 'white';
  if (b) return 'black';
  return 'neither';
}

export type Outcome = 'win' | 'loss' | 'draw' | 'unknown';

export function outcomeFor(result: string, side: Color | null): Outcome {
  if (result === '1/2-1/2') return 'draw';
  if (!side || (result !== '1-0' && result !== '0-1')) return 'unknown';
  const whiteWon = result === '1-0';
  return whiteWon === (side === 'w') ? 'win' : 'loss';
}

export const OUTCOME_LABEL: Readonly<Record<Outcome, string>> = {
  get win() { return t('insights.won'); },
  get loss() { return t('insights.lost'); },
  get draw() { return t('libraryView.library.draw'); },
  unknown: '',
};

export function resultBadge(result: string, ownerSide: OwnerSide): { outcome: Outcome; text: string; marker: string } {
  const side = ownerSide === 'white' ? 'w' : ownerSide === 'black' ? 'b' : null;
  const outcome = side ? outcomeFor(result, side) : 'unknown';
  const marker = ownerSide === 'both' ? t('libraryView.library.bothYours') : ownerSide === 'neither' ? t('libraryView.library.notYours') : '';
  const text = outcome === 'unknown' ? (result === '1/2-1/2' ? '½–½' : result) : OUTCOME_LABEL[outcome];
  return { outcome, text, marker };
}

/** The row with everything that tells how the game went taken out, for the spoiler-free list. */
export function withoutSpoilers(row: LibraryRow): LibraryRow {
  return { ...row, result: '*', subtitle: openingFromSubtitle(row.subtitle) ?? 'Game', accuracy: null };
}

/** The filters without those that give a result away: every game under "I won" was won. */
export function withoutSpoilerFilters(f: LibraryFilters): LibraryFilters {
  const outcome = f.ownerResult === 'win' || f.ownerResult === 'loss' || f.ownerResult === 'draw';
  return {
    ...f,
    result: '',
    ownerResult: outcome ? '' : f.ownerResult,
    sort: f.sort === 'accuracy_first' ? DEFAULT_FILTERS.sort : f.sort,
  };
}

export interface RowFacts {
  side: Color | null;
  ownerSide: OwnerSide;
  /** The player to show first: the user when known, else White. */
  me: { name: string; rating: number | null } | null;
  opponent: { name: string; rating: number | null; title: string | null };
  outcome: Outcome;
}

export function rowFacts(row: LibraryRow, accountNames: ReadonlySet<string>): RowFacts {
  const ownerSide = ownerSideFor(row, accountNames);
  const side = ownerSide === 'white' ? 'w' : ownerSide === 'black' ? 'b' : null;
  const names = namesFromTitle(row.title);
  const white = { name: row.white?.name ?? names.white, rating: row.white?.rating ?? null, title: row.white?.title ?? null };
  const black = { name: row.black?.name ?? names.black, rating: row.black?.rating ?? null, title: row.black?.title ?? null };
  const outcome = side ? outcomeFor(row.result, side) : 'unknown';
  if (side === 'b') return { side, ownerSide, me: black, opponent: white, outcome };
  if (side === 'w') return { side, ownerSide, me: white, opponent: black, outcome };
  return { side, ownerSide, me: null, opponent: white, outcome };
}

/* ------------------------------------------------------------------ formatting */

/** `"180+2"` -> `"3+2"`, `"600"` -> `"10 min"`, `"1/86400"` -> `"1 day"`, unknown -> `""`. */
export function formatTimeControl(raw: string | null | undefined): string {
  if (!raw || raw === '-' || raw === '?') return '';
  const daily = /^1\/(\d+)$/.exec(raw);
  if (daily) {
    const days = Math.round(Number(daily[1]) / 86400);
    return days <= 1 ? t('libraryView.library.1Day') : t('libraryView.library.days', { value: days });
  }
  const m = /^(\d+)(?:\+(\d+))?$/.exec(raw);
  if (!m) return raw;
  const base = Number(m[1]);
  const inc = Number(m[2] ?? 0);
  const minutes = base / 60;
  const shown = Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1).replace(/\.0$/, '');
  if (base < 60) return inc ? `${base}s+${inc}` : `${base}s`;
  return inc ? `${shown}+${inc}` : Number(shown) >= 15 ? t('libraryView.library.min', { value: shown }) : `${shown}+0`;
}

const SPEED_LABEL: Record<string, string> = {
  ultrabullet: 'UltraBullet',
  get bullet() { return t('insights.bullet'); },
  get blitz() { return t('insights.blitz'); },
  get rapid() { return t('insights.rapid'); },
  get classical() { return t('insights.classical'); },
  get daily() { return t('insights.daily'); },
  get correspondence() { return t('libraryView.library.correspondence'); },
};

export function speedLabel(speed: string | null | undefined): string {
  return speed ? (SPEED_LABEL[speed] ?? speed) : '';
}


/** `21 Nov 2026`, or `21 Nov` within the current year; empty when the game has no date. */
export function formatPlayed(ms: number | null | undefined, now = Date.now()): string {
  if (ms == null) return '';
  const d = new Date(ms);
  return formatShortDate(d.getTime(), now);
}

/** `"just now"`, `"5 min ago"`, `"3 h ago"`, `"2 d ago"`, else the date. */
export function formatAgo(ms: number | null | undefined, now = Date.now()): string {
  if (ms == null) return t('time.never');
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 45) return t('time.justNow');
  if (s < 3600) return tn('time.minutesAgo', Math.max(1, Math.round(s / 60)));
  if (s < 86400) return tn('time.hoursAgo', Math.round(s / 3600));
  if (s < 86400 * 14) return tn('time.daysAgo', Math.round(s / 86400));
  return formatPlayed(ms, now);
}

export function formatCount(n: number): string {
  return formatNumber(n);
}

export function formatLibraryCount(n: number): string {
  const count = n >= 1_000_000 ? `${formatCount(Math.floor(n / 1_000_000))}M+` : formatCount(n);
  return n >= 1_000_000 ? t('libraryView.library.compactCount', { count }) : tn('count.games', n);
}

/* ------------------------------------------------------------- analysis status */

export type RowAnalysis =
  | { state: 'none' }
  | { state: 'queued' }
  | { state: 'running'; percent: number; depth: number; searchMs?: number | null }
  /** A pass is stored and the request's next pass is still to come. */
  | { state: 'partial'; depth: number | null; searchMs?: number | null }
  /** `deepen`: the stored analysis is below the configured maximum, so Deepen is on offer. */
  | { state: 'complete'; depth: number | null; searchMs?: number | null; deepen: boolean }
  | { state: 'failed' };

/** Live progress per game id, as the library keeps it from `analysis-progress` events. */
export type LiveMap = ReadonlyMap<string, AnalysisProgress>;

/** Percent of the current pass done, 0..100. */
export function passPercent(p: AnalysisProgress): number {
  if (p.total <= 0 || p.index == null) return 0;
  return Math.max(0, Math.min(100, Math.round(((p.index + 1) / p.total) * 100)));
}

export function rowAnalysis(
  row: LibraryRow,
  live: LiveMap,
  maximum = DEFAULT_DEPTHS.maximum,
  settings?: LimitSettings | null,
): RowAnalysis {
  const p = live.get(row.id);
  const phase: AnalysisPhase | null = p?.status ?? null;
  const done = (depth: number | null, searchMs: number | null | undefined): RowAnalysis => ({
    state: 'complete',
    depth,
    ...(searchMs != null ? { searchMs } : {}),
    deepen: settings && isTimeMode(settings)
      ? deepenChoices(depth, searchMs, settings).length > 0
      : depth != null && depth < maximum,
  });
  if (phase === 'queued') return { state: 'queued' };
  if (phase === 'running') {
    return {
      state: 'running',
      percent: passPercent(p as AnalysisProgress),
      depth: p?.depth ?? 0,
      ...(p?.searchMs != null ? { searchMs: p.searchMs } : {}),
    };
  }
  if (phase === 'failed') return { state: 'failed' };
  if (phase === 'partial') {
    const sm = p?.searchMs ?? row.analysis_search_ms ?? null;
    return {
      state: 'partial',
      depth: p?.depth ?? row.analysis_depth ?? null,
      ...(sm != null ? { searchMs: sm } : {}),
    };
  }
  if (phase === 'complete') {
    return done(p?.depth ?? row.analysis_depth ?? null, p?.searchMs ?? row.analysis_search_ms ?? null);
  }
  if (!row.analysed) return { state: 'none' };
  return done(row.analysis_depth ?? null, row.analysis_search_ms ?? null);
}

/** True when a new progress event finished a pass (the stored analysis changed). */
export function isPassDone(p: AnalysisProgress): boolean {
  return p.index == null && (p.status === 'partial' || p.status === 'complete');
}

/** True when the queue has nothing more to do for this game. */
export function isTerminal(status: AnalysisPhase): boolean {
  return status === 'complete' || status === 'cancelled' || status === 'failed';
}

/* ----------------------------------------------------------------- virtual list */

export interface VirtualWindow {
  start: number;
  end: number;
  offsetY: number;
  totalHeight: number;
}

/** Rows to render for a scroll position: a fixed row height keeps this exact. */
export function virtualWindow(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan = 6,
): VirtualWindow {
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const visible = Math.ceil(viewportHeight / rowHeight);
  const start = Math.max(0, first - overscan);
  const end = Math.min(count, first + visible + overscan);
  return { start, end, offsetY: start * rowHeight, totalHeight: count * rowHeight };
}

/** True when the visible window is close enough to the end of what is loaded to fetch more. */
export function needsMore(window: VirtualWindow, loaded: number, done: boolean, lookahead = 30): boolean {
  return !done && window.end >= loaded - lookahead;
}
