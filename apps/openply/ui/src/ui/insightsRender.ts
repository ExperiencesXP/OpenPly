import { causeLabel } from '../logic/blunderCauses';
import type {
  BrilliantMove,
  Claim,
  CohortMetricComparison,
  ConversionLadderRung,
  FocusItem,
  GameBrief,
  GameQualityBand,
  InsightsReport,
  LadderExample,
  MotifExample,
  OpeningRow,
  PhaseRow,
  PressureRow,
  PrincipleInsight,
  Series,
  SkillAxis,
  SplitRow,
  TacticsMotifRow,
} from '../data/insightsTypes';
import { MOVE_CLASSES, type AccuracyMethod, type MoveClass, type ReviewSettings } from '../data/types';
import {
  PERIODS,
  calendarPeriods,
  periodLabel,
  STATUS_HINT,
  STATUS_LABEL,
  analysedShare,
  briefLabel,
  accuracyChange,
  claimCounts,
  claimView,
  leastAccurateGames,
  priorities,
  splitGames,
  viewClaims,
  familyLabel,
  formatEffect,
  formatImpact,
  formatInterval,
  formatN,
  gamesUntilGate,
  kindLabel,
  matchesClaimFilter,
  formatRate,
  hasHalves,
  needsMoreText,
  principleNeeds,
  principleProgress,
  principlesOfPhase,
  PRINCIPLE_MIN_HALF,
  PRINCIPLE_STATUS_HINT,
  PRINCIPLE_STRENGTH_RATE,
  PRINCIPLE_WEAKNESS_RATE,
  openingResults,
  ALL_OPENINGS,
  type OpeningFilter,
  TREND_LABEL,
  type ClaimFilter,
  type InsightsFilters,
  type InsightsViewKind,
  type OpeningSort,
} from '../logic/insightsModel';
import { formatPlayed } from '../logic/library';
import { moveLabel } from '../logic/insights';
import { formatRoute, INSIGHTS_VIEWS, insightsRoute, type InsightsViewName } from '../logic/router';
import { classLabel } from './format';
import { drawSkillRadar, intervalBar, seriesKey, speedColor } from './insightsCharts';
import { escapeHtml as esc, classBadge, icons } from './icons';
import { formatDecimal, formatNumber, formatPercent, formatPercentValue, t as tr, tn } from '../i18n';
import { findingText, insightsLabel, ladderLabel, platformLabel } from '../i18n/findings';
import { principleText } from '../i18n/principles';

/**
 * Markup of the Insights screen. Everything here is a pure function of its input (the report, the
 * filters and a few view switches) so the states can be asserted without a DOM; the view only
 * assigns the strings and wires events by delegation (`data-action`).
 */

export interface AnalyseStatus {
  running: boolean;
  finished: number;
  failed: number;
  total: number;
  pending: number;
}

export interface RenderState {
  report: InsightsReport | null;
  /** The open view; the overview when left out. */
  view?: InsightsViewName;
  kind: InsightsViewKind;
  error: string | null;
  refreshing: boolean;
  filters: InsightsFilters;
  openingSort: OpeningSort;
  openingFilter?: OpeningFilter;
  claimFilter: ClaimFilter;
  expanded: ReadonlySet<string>;
  /** Speed highlighted in each progress chart; empty highlights none. */
  speedTab: string;
  ratingTab: string;
  accuracyMethod: AccuracyMethod;
  classLabels: ReviewSettings['class_labels'];
  analyse: AnalyseStatus | null;
  engineReady: boolean;
  now: number;
  /** The section the reader is in, highlighted in the sidebar. */
  section?: string | null;
}

const fmt1 = (n: number): string => formatDecimal(n, 1);
const pctText = (x: number): string => formatPercentValue(Math.round(x * 100));
const plural = (n: number, one: string, many: string): string => `${formatNumber(n)} ${n === 1 ? one : many}`;

/* -------------------------------------------------------------- views and disclosures */

const viewLabel = (view: InsightsViewName): string => {
  switch (view) {
    case 'overview':
      return tr('insights.overview');
    case 'openings':
      return tr('insights.openings');
    case 'tactics':
      return tr('insights.viewTactics');
    case 'time':
      return tr('insights.timeAndConversion');
    case 'progress':
      return tr('insights.progress');
  }
};

/** A link to a view, and to one of its sections when the address alone is not enough. */
const viewHref = (view: InsightsViewName, section?: string): string =>
  `href="${formatRoute(insightsRoute(view))}" data-ins-view="${view}"${section ? ` data-ins-target="${section}"` : ''}`;

export function renderViewLinks(current: InsightsViewName): string {
  return INSIGHTS_VIEWS.map((view) => `<a ${viewHref(view)}${view === current ? ' aria-current="page"' : ''}>${viewLabel(view)}</a>`).join('');
}

/** Details the reader can open. The view records which are open, so a repaint keeps them. */
function disclosure(key: string, summary: string, body: string, s: Pick<RenderState, 'expanded'>): string {
  return `<details class="ins-more" data-more="${esc(key)}"${s.expanded.has(`more:${key}`) ? ' open' : ''}><summary>${icons.chevronRight(14)}<span>${summary}</span></summary><div class="ins-more-body">${body}</div></details>`;
}

/** The games a chart was drawn from, or an honest stand-in when its rows carry none. */
function chartGames(key: string, ids: string[], r: InsightsReport, s: RenderState): string {
  const own = [...new Set(ids)];
  const shown = own.length ? own : leastAccurateGames(r);
  if (shown.length === 0) return '';
  return disclosure(key, own.length ? tr('insights.gamesBehind') : tr('insights.leastAccurate'), `<div class="ins-chips">${gameChips(shown, r, s.now, 10)}</div>`, s);
}

const claimGames = (r: InsightsReport, match: (id: string) => boolean): string[] => r.claims.filter((c) => match(c.id)).flatMap((c) => c.example_ids);

/* ------------------------------------------------------------------ header bits */

const speedOptions = (): [string, string][] => [
  ['', tr('insights.anySpeed')],
  ['bullet', tr('insights.bullet')],
  ['blitz', tr('insights.blitz')],
  ['rapid', tr('insights.rapid')],
  ['classical', tr('insights.classical')],
  ['daily', tr('insights.daily')],
];
const axisLabel = (a: { id: string; label: string }): string => insightsLabel('axis', a.id, a.label);
const bandLabel = (b: { id: string; label: string }): string => insightsLabel('band', b.id, b.label);
const motifLabel = (m: { id: string; label: string }): string => insightsLabel('motif', m.id, m.label);
const speedLabel = (speed: string) => speedOptions().find(([id]) => id === speed)?.[1];
const colourOptions = (): [string, string][] => [
  ['', tr('insights.eitherColour')],
  ['w', tr('insights.filterWhite')],
  ['b', tr('insights.filterBlack')],
];

function select(key: string, label: string, options: [string, string][], value: string): string {
  return `<label class="sel"><span class="sr-only">${label}</span><select data-ins-filter="${key}" aria-label="${label}">${options
    .map(([v, l]) => `<option value="${v}"${v === value ? ' selected' : ''}>${esc(l)}</option>`)
    .join('')}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`;
}

export function renderFilters(f: InsightsFilters): string {
  return [
    select('speed', tr('insights.speed'), speedOptions(), f.speed),
    select('colour', tr('insights.colour'), colourOptions(), f.colour),
    select('period', tr('insights.period'), [
      ...PERIODS.map((p) => [p.key, tr(`period.${p.key}`)] as [string, string]),
      ...calendarPeriods(new Date()).map(key => [key, periodLabel(key)] as [string, string]),
    ], f.period),
  ].join('');
}

const accuracyMethodLabel = (method: AccuracyMethod): string => (method === 'lichess' ? tr('insights.lichessFormula') : tr('insights.chessComStyleEstimate'));

export function renderAccuracyMethod(method: AccuracyMethod, saving = false): string {
  const button = (value: AccuracyMethod, label: string, title = ''): string =>
    `<button data-action="accuracy-method" data-method="${value}" aria-pressed="${method === value}"${saving ? ' disabled' : ''}${title ? ` title="${esc(title)}"` : ''}>${label}</button>`;
  return `<span class="ins-accuracy-label">${tr('summary.accuracy')}</span><div class="seg seg-sm" role="group" aria-label="${tr('insights.insightsAccuracyMethod')}">${button('lichess', 'Lichess')}${button('chess_com_style', tr('summary.chessComStyle'), tr('insights.expectedPointsApproximationChessCom'))}</div><span class="sr-only">${tr('insights.showing', { value: accuracyMethodLabel(method) })}</span>`;
}

/** The analysed count with its progress bar, and the one button that analyses the rest. */
export function renderAnalysedBar(s: RenderState): string {
  const r = s.report;
  if (!r || r.games_considered === 0) return '';
  const share = analysedShare(r);
  const a = s.analyse;
  let action = '';
  if (a?.running) {
    const done = a.finished + a.failed;
    action = `<span class="ins-run" role="status">${tr('insights.analysingOf', { done: formatNumber(done), total: formatNumber(a.total) })}</span><button class="chip-btn" data-action="stop-analyse">${tr('insights.stop')}</button>`;
  } else if (r.unanalysed_ids.length > 0 && s.kind !== 'nothing-analysed') {
    // With nothing analysed the hero card below carries the one button.
    const why = s.engineReady ? '' : ` title="${tr('insights.noChessEngineFoundYet')}"`;
    action = `<button class="chip-btn" data-primary data-action="analyse-rest"${why}>${icons.cpu(14)}<span>${tr('insights.analyseMore', { length: formatNumber(r.unanalysed_ids.length) })}</span></button>`;
  }
  return `<div class="ins-analysed"><div class="ins-an-text"><b>${formatNumber(share.analysed)}</b> ${tr('insights.of')} <b>${formatNumber(share.total)}</b> ${tr('insights.gamesAnalysed', { partial: '', depths: '' })} (${formatPercentValue(share.percent)})</div><div class="ins-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${share.percent}" aria-label="${tr('insights.analysedLabel')}"><i style="width:${share.percent}%"></i></div><div class="ins-an-action">${action}</div></div>`;
}

/** How deep the stored analyses are, for the "How this is measured" details. */
export function renderDepths(r: InsightsReport | null): string {
  if (!r || r.games_considered === 0) return '';
  const partial = r.games_partial > 0 ? `<span class="ins-faint">${plural(r.games_partial, tr('insights.gameHasOnlyAFast'), tr('insights.gamesHaveOnlyAFast'))}</span>` : '';
  const depths = r.analysis_depths?.length
    ? `<ul class="ins-depths" aria-label="${tr('insights.storedAnalysisDepths')}">${r.analysis_depths.map(({ depth, games }) => `<li>${depth > 0 ? tr('insights.depth', { depth }) : tr('insights.unknownDepth')} <b>${formatNumber(games)}</b></li>`).join('')}</ul>` : '';
  return depths + partial;
}

/* ----------------------------------------------------------------------- states */

export function renderState(s: RenderState): string {
  switch (s.kind) {
    case 'loading':
      return `<div class="ins-state" role="status" aria-live="polite"><div class="ins-skel" aria-hidden="true"><i></i><i></i><i></i></div><p class="ins-state-title">${tr('insights.readingYourArchive')}</p><p class="ins-state-body">${tr('insights.countingGamesOpeningsAndClock')}</p></div>`;
    case 'error':
      return `<div class="ins-state" role="alert"><span class="ins-state-icon is-warn">${icons.warn(26)}</span><p class="ins-state-title">${tr('insights.insightsCouldNotBeComputed')}</p><p class="ins-state-body">${esc(s.error ?? tr('insights.unknownError'))}</p><div class="btn-row"><button class="btn-primary" data-action="reload">${tr('insights.tryAgain')}</button></div></div>`;
    case 'empty-archive':
      return `<div class="ins-state"><span class="ins-state-icon">${icons.importIcon(26)}</span><p class="ins-state-title">${tr('insights.noGamesToLearnFrom')}</p><p class="ins-state-body">${tr('insights.emptyArchiveHelp')}</p><div class="btn-row"><button class="btn-primary" data-action="go-import">${tr('insights.importGames')}</button></div></div>`;
    case 'no-match':
      return `<div class="ins-state"><span class="ins-state-icon">${icons.filter(26)}</span><p class="ins-state-title">${tr('insights.noGamesMatchTheseFilters')}</p><p class="ins-state-body">${s.report ? tr('insights.emptySelection', { value: plural(s.report.archive_total, tr('insights.gameIs'), tr('insights.gamesAre')) }) : ''}</p><div class="btn-row"><button class="chip-btn" data-action="reset-filters">${tr('insights.clearFilters')}</button></div></div>`;
    case 'nothing-analysed':
      return '';
    case 'ready':
      return '';
  }
}

/** A refresh failed while an earlier report is on screen: say so instead of passing it off as current. */
export function renderRefreshError(s: RenderState): string {
  if (!s.error || !s.report) return '';
  return `<div class="ins-gate is-warn" role="alert"><span class="ins-gate-icon">${icons.warn(18)}</span><p>${esc(tr('insights.refreshFailed', { value: s.error }))}</p><button class="chip-btn" data-action="reload">${tr('insights.tryAgain')}</button></div>`;
}

/** Shown above the content when games exist but none has been analysed. */
export function renderNothingAnalysed(s: RenderState): string {
  const r = s.report;
  if (!r) return '';
  const missing = r.unanalysed_ids.length;
  const lead = s.view && s.view !== 'overview' ? `${tr('insights.viewNeedsAnalysis')} ` : '';
  const engine = s.engineReady
    ? tr('insights.theEngineIsReady')
    : tr('insights.noChessEngineIsSet');
  // While the queue runs, the bar above shows its progress and the Stop button.
  const button = s.analyse?.running ? '' : `<div class="btn-row"><button class="btn-primary" data-action="analyse-rest">${tr('insights.analyse', { missing: formatNumber(missing), value: missing === 1 ? tr('insights.game') : tr('insights.games') })}</button></div>`;
  return `<section class="ins-card ins-hero" aria-labelledby="insNothing"><span class="ins-state-icon">${icons.cpu(26)}</span><div><h2 id="insNothing">${tr('insights.yourGamesAreNotAnalysed')}</h2><p>${lead}${tr('insights.hereAndInsightsIsMostly', { value: plural(r.games_considered, tr('insights.gameIs'), tr('insights.gamesAre')), engine: esc(engine) })}</p>${button}</div></section>`;
}

/** Shown when some games are analysed but not enough for a claim to be established. */
export function renderGate(r: InsightsReport): string {
  const need = gamesUntilGate(r);
  if (need <= 0) return '';
  return `<div class="ins-gate" role="note"><span class="ins-gate-icon">${icons.info(18)}</span><p><b>${tr('insights.analysedCount', { value: plural(r.games_analysed, tr('insights.game'), tr('insights.games')) })}</b> ${tr('insights.findingsMinimum', { min: r.min_established_n, remaining: tn('insights.remaining', need) })}</p></div>`;
}

/* ------------------------------------------------------------------ game chips */

const OUTCOME_CLASS: Record<string, string> = { win: 'win', loss: 'loss', draw: 'draw' };

export function gameChip(id: string, brief: GameBrief | undefined, now: number): string {
  const href = formatRoute({ name: 'review', gameId: id });
  const o = brief?.outcome ? OUTCOME_CLASS[brief.outcome] : 'unknown';
  const when = brief?.started_at != null ? formatPlayed(brief.started_at, now) : '';
  const meta = [when, brief?.speed ? speedLabel(brief.speed) : '', brief?.accuracy != null ? formatPercentValue(brief.accuracy, 1) : '']
    .filter(Boolean)
    .join(' \u00b7 ');
  const label = briefLabel(brief, id);
  return `<a class="gchip" href="${esc(href)}" data-game="${esc(id)}" aria-label="${tr('insights.reviewGame', { label: esc(label), value: meta ? ` ${esc(meta)}` : '' })}"><i class="gchip-dot" data-o="${o}" aria-hidden="true"></i><span class="gchip-main"><span class="gchip-name">${esc(label)}</span>${meta ? ` <small>${esc(meta)}</small>` : ''}</span><span class="gchip-go" aria-hidden="true">${icons.chevronRight(14)}</span></a>`;
}

function gameChips(ids: string[], r: InsightsReport, now: number, limit: number): string {
  return ids
    .slice(0, limit)
    .map((id) => gameChip(id, r.games[id], now))
    .join('');
}

/* ------------------------------------------------------------------ focus next */

function evidenceLine(c: Claim): string {
  const interval = formatInterval(c);
  const bits = [formatN(c), interval, c.q_value != null ? `q = ${c.q_value < 0.001 ? `<${formatDecimal(0.001, 3)}` : formatDecimal(c.q_value, 3)}` : null].filter(Boolean);
  return bits.join(' \u00b7 ');
}

/** The advice and the numbers behind one finding; both cards share it. */
function claimDetails(c: Claim, action: string, s: RenderState): string {
  const evidence = `<div class="ins-evidence">${c.basis === 'tested' ? intervalBar(c.effect, c.ci_low, c.ci_high) : ''}<span class="ins-ev-main"><b>${esc(formatEffect(c))}</b>${c.basis === 'tested' && c.baseline != null ? tr('insights.againstTheRest') : ''}</span><span class="ins-ev-meta">${esc(evidenceLine(c))}${c.basis === 'descriptive' ? tr('insights.countedNotTested') : ''}</span></div><p class="ins-hint">${esc(STATUS_HINT[c.status])}</p>`;
  return action
    ? disclosure(`claim:${c.id}`, tr('insights.whatToDoAndEvidence'), `<div class="ins-do"><b>${tr('insights.whatToDo')}</b><p>${esc(action)}</p></div>${evidence}`, s)
    : disclosure(`claim:${c.id}`, tr('insights.theEvidence'), evidence, s);
}

/** Example games of a finding, or all of them once the reader asks. */
function claimGamesBlock(c: Claim, r: InsightsReport, s: RenderState, examples: number): string {
  const open = s.expanded.has(`cl:${c.id}`);
  const ids = open ? c.game_ids.slice(0, 200) : c.example_ids.slice(0, examples);
  const more = c.game_ids.length > Math.min(examples, c.example_ids.length);
  const label = open ? tr('insights.ofGames', { value: Math.min(200, c.game_ids.length), length: formatNumber(c.game_ids.length) }) : tr('insights.exampleGames');
  // A long list scrolls inside the card, so it needs a name and a place in the tab order.
  const scroll = open && ids.length > 8 ? ` data-scroll role="group" tabindex="0" aria-label="${esc(label)}"` : '';
  return `<div class="ins-games"><span class="ins-label">${label}</span><div class="ins-chips"${scroll}>${gameChips(ids, r, s.now, 200)}</div>${more ? `<button class="chip-btn" data-action="toggle-games" data-id="${esc(c.id)}" aria-expanded="${open}">${open ? tr('insights.showFewer') : tr('insights.showAllGames', { length: formatNumber(c.game_ids.length) })}</button>` : ''}</div>`;
}

const statusTag = (c: Claim): string => `<span class="ins-status" data-status="${c.status}" title="${esc(STATUS_HINT[c.status])}">${STATUS_LABEL[c.status]}</span>`;

function priorityCard(f: FocusItem, claim: Claim | undefined, r: InsightsReport, s: RenderState): string {
  const impact = formatImpact(f.rating_points);
  const need = claim ? needsMoreText(claim, r) : null;
  const first = f.example_ids[0];
  // One action: train a weakness, otherwise go to the games.
  const action = claim?.kind === 'weakness'
    ? `<button class="chip-btn" data-primary data-action="train-claim" data-id="${esc(claim.id)}">${tr('insights.trainThis')}</button>`
    : first ? `<a class="chip-btn" data-primary href="${esc(formatRoute({ name: 'review', gameId: first }))}">${tr('insights.openTheGames')}</a>` : '';
  return `<article class="ins-focus" data-rank="${f.rank}" data-status="${claim?.status ?? ''}"${claim ? ` data-claim="${esc(claim.id)}"` : ''}>
    <header class="ins-focus-head"><span class="ins-rank" aria-hidden="true">${f.rank}</span><h3>${esc(findingText(f.headline))}</h3></header>
    <div class="ins-tags">${claim ? `${statusTag(claim)}<span class="ins-n">${esc(formatN(claim))}</span>` : ''}${impact ? `<span class="ins-impact" title="${tr('insights.aRoughEstimateTheExpected')}">${esc(impact)}</span>` : ''}</div>
    <p class="ins-focus-why">${esc(findingText(f.reason))}</p>
    ${need ? `<p class="ins-need">${esc(need)}.</p>` : ''}
    <div class="ins-focus-act">${action}</div>
    ${claim ? claimGamesBlock(claim, r, s, 2) : `<div class="ins-games"><span class="ins-label">${tr('insights.exampleGames')}</span><div class="ins-chips">${gameChips(f.example_ids, r, s.now, 2)}</div></div>`}
    ${claim ? claimDetails(claim, findingText(f.action), s) : f.action ? `<div class="ins-do"><b>${tr('insights.whatToDo')}</b><p>${esc(findingText(f.action))}</p></div>` : ''}
  </article>`;
}

/** The answer the screen opens on: at most three things to work on. */
export function renderPriorities(r: InsightsReport, s: RenderState): string {
  const byId = new Map(r.claims.map((c) => [c.id, c] as const));
  const items = priorities(r);
  const need = gamesUntilGate(r);
  let sub = '';
  let body: string;
  if (items.length === 0) {
    // Without a finding to rank, the weakest skill area is still a place to start.
    const b = r.games_analysed >= 5 ? r.coach_brief : null;
    const hint = b?.top_bottleneck || b?.next_focus
      ? `<p><b>${tr('insights.weakestArea')}:</b> ${esc(b.top_bottleneck ?? '')}${b.next_focus ? `<br>${esc(b.next_focus)}` : ''}</p>` : '';
    body = `<div class="ins-empty"><p>${r.games_analysed === 0
        ? tr('insights.focusPending')
        : need > 0
          ? tr('insights.focusInsufficient', { value: plural(r.games_analysed, tr('insights.analysedGame'), tr('insights.analysedGames')), need })
          : tr('insights.nothingStandsOutInThese')}</p>${hint}</div>`;
  } else {
    const early = items.every((f) => byId.get(f.claim_id)?.status === 'emerging');
    sub = `<p>${early ? tr('insights.prioritiesEmerging') : tr('insights.prioritiesHelp')}</p>`;
    body = `<div class="ins-focus-grid" data-count="${items.length}">${items.map((f) => priorityCard(f, byId.get(f.claim_id), r, s)).join('')}</div>`;
  }
  return `<section class="ins-sec" aria-labelledby="insFocusH"><div class="ins-sec-head"><h2 id="insFocusH">${tr('insights.priorities')}</h2>${sub}</div>${body}</section>`;
}

/* ------------------------------------------------------------------- principles */

function principleExample(e: PrincipleInsight['examples'][number], r: InsightsReport, now: number): string {
  const brief = r.games[e.game_id];
  const color = brief?.color ?? (e.ply % 2 === 1 ? 'w' : 'b');
  const label = moveLabel({ ply: e.ply, san: e.san, color });
  const href = formatRoute({ name: 'review', gameId: e.game_id, ply: e.ply });
  const when = brief?.started_at != null ? formatPlayed(brief.started_at, now) : e.started_at != null ? formatPlayed(e.started_at, now) : '';
  const game = [brief ? briefLabel(brief, e.game_id) : '', when].filter(Boolean).join(' \u00b7 ');
  const title = principleText(e.title);
  const explanation = principleText(e.explanation);
  return `<a class="prx-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" aria-label="${esc(tr('insights.reviewExample', { label, title }))}">
    <span class="prx-ex-top"><b class="prx-ex-move">${esc(label)}</b><span class="prx-ex-title">${esc(title)}</span></span>
    <span class="prx-ex-why">${esc(explanation)}</span>
    ${game ? `<span class="prx-ex-game">${esc(game)}</span>` : ''}
  </a>`;
}

function principleHalves(p: PrincipleInsight): string {
  if (!hasHalves(p)) return '';
  const half = (title: string, rate: number | null, n: number): string =>
    `<div class="prx-half"><span>${title}</span><b>${formatRate(rate)}</b><small>${plural(n, tr('insights.checkedMove'), tr('insights.checkedMoves'))}</small></div>`;
  const note =
    p.trend == null
      ? `<p class="prx-note">${tr('insights.aTrendNeedsAtLeast', { PRINCIPLE_MIN_HALF })}</p>`
      : '';
  return `<div class="prx-halves" role="group" aria-label="${tr('insights.newerAndOlderGames')}">${half(tr('insights.newerGames'), p.recent_rate, p.recent_observations)}${half(tr('insights.olderGames'), p.previous_rate, p.previous_observations)}</div>${note}`;
}

function principleCard(p: PrincipleInsight, r: InsightsReport, s: RenderState): string {
  const min = r.min_established_n;
  const empty = p.observations === 0;
  const need = principleNeeds(p, min);
  const kind = p.kind !== 'observation' ? `<span class="ins-kind" data-kind="${p.kind}">${kindLabel(p.kind)}</span>` : '';
  const status = empty ? '' : `<span class="ins-status" data-status="${p.status}" title="${esc(PRINCIPLE_STATUS_HINT[p.status])}">${STATUS_LABEL[p.status]}</span>`;
  const trend = p.trend ? `<span class="ins-trend" data-trend="${p.trend}" title="${tr('insights.newerHalfOfYourGames')}">${TREND_LABEL[p.trend]}</span>` : '';
  const rate = empty
    ? `<div class="prx-rate is-none"><b>–</b><span>${tr('insights.noCheckedMovesYet')}</span></div>`
    : `<div class="prx-rate"><b>${formatRate(p.violation_rate)}</b><span>${tr('insights.ofBrokeIt', { violations: formatNumber(p.violations), value: plural(p.observations, tr('insights.checkedMove'), tr('insights.checkedMoves')) })}</span></div>`;
  const sample = empty
    ? `<div class="prx-sample"><small>${tr('insights.thisRuleHasNotApplied')}</small></div>`
    : `<div class="prx-sample"><span><b>${tr('insights.sample')}</b> ${tr('insights.ruleSample', { value: plural(p.observations, tr('insights.checkedMove'), tr('insights.checkedMoves')), value2: plural(p.games, tr('insights.game'), tr('insights.games')), value3: p.violations > 0 ? tr('insights.brokenIn', { value: plural(p.games_with_violations, tr('insights.game'), tr('insights.games')) }) : '' })}</span>${need > 0 ? `<div class="prx-meter" role="progressbar" aria-valuemin="0" aria-valuemax="${min}" aria-valuenow="${Math.min(min, p.observations)}" aria-label="${tr('insights.checkedMovesNeeded', { min })}"><i style="width:${Math.round(principleProgress(p, min) * 100)}%"></i></div>` : ''}</div>`;
  const examples =
    p.examples.length > 0
      ? `<div class="prx-examples"><span class="ins-label">${tr('insights.examplesFromYourGames')}</span>${p.examples.map((e) => principleExample(e, r, s.now)).join('')}</div>`
      : p.violations === 0 && !empty
        ? `<p class="prx-note">${tr('insights.noMoveBrokeThisRule')}</p>`
        : '';
  return `<article class="prx" data-principle="${p.id}" data-kind="${p.kind}" data-status="${p.status}" data-empty="${empty}">
    <header><div class="prx-top"><h3>${esc(insightsLabel('principle', p.id, p.label))}</h3><div class="ins-tags">${kind}${status}${trend}</div></div><p class="prx-rule">${esc(insightsLabel('principleRule', p.id, p.rule))}</p></header>
    <div class="prx-stat">${rate}</div>
    ${need > 0 && !empty ? `<p class="ins-need">${tr('insights.neededBeforeThisCanCount', { value: plural(need, tr('insights.moreCheckedMove'), tr('insights.moreCheckedMoves')) })}</p>` : ''}
    ${empty ? sample : disclosure(`rule:${p.id}`, tr('insights.ruleDetails'), `${sample}${principleHalves(p)}${examples}`, s)}
  </article>`;
}

/** The eight principles over the owner's analysed games: counts, samples, halves, real examples. */
export function renderPrinciples(r: InsightsReport, s: RenderState): string {
  const head = `<div class="ins-sec-head"><h2 id="insPrH">${tr('summary.principles')}</h2><p>${tr('insights.principlesHelp', { value: plural(r.games_analysed, tr('insights.analysedGame'), tr('insights.analysedGames')) })}</p></div>`;
  if (r.principles.length === 0) {
    const text =
      r.games_analysed === 0
        ? tr('insights.principlesAppearOnceGamesAre')
        : tr('insights.principlesMissing');
    return `<section class="ins-sec" aria-labelledby="insPrH" data-section="principles">${head}<p class="ins-empty">${esc(text)}</p></section>`;
  }
  const phases = [
    ['opening', tr('summary.opening'), tr('insights.theFirstEightMovesDevelopment')],
    ['middlegame', tr('summary.middlegame'), tr('insights.theRestOfTheGame')],
  ] as const;
  const groups = phases
    .map(([phase, title, sub]) => {
      const rows = principlesOfPhase(r.principles, phase);
      if (rows.length === 0) return '';
      return `<div class="ins-pr-group" data-phase="${phase}"><h3 class="ins-pr-group-h">${title}<small>${sub}</small></h3><div class="ins-pr-grid">${rows.map((p) => principleCard(p, r, s)).join('')}</div></div>`;
    })
    .join('');
  const foot = disclosure('principles', tr('insights.howRulesAreCounted'), `<p>${tr('insights.principlesMethod', { value: Math.round(PRINCIPLE_WEAKNESS_RATE * 100), value2: Math.round(PRINCIPLE_STRENGTH_RATE * 100) })}</p>`, s);
  return `<section class="ins-sec" aria-labelledby="insPrH" data-section="principles">${head}${groups}${foot}</section>`;
}

/* --------------------------------------------------------------------- progress */

/** "Rapid", or "Rapid · Lichess" for a speed with a line for each platform. */
function seriesLabel(s: Series): string {
  const speed = speedLabel(s.speed) || s.speed;
  return s.platform ? `${speed} · ${insightsLabel('platform', s.platform, s.platform)}` : speed;
}

/** Toggle buttons: the pressed speed is highlighted in the chart; pressing it again clears the highlight. */
function speedToggles(series: Series[], active: string, action: string): string {
  if (series.length < 2) return '';
  return `<div class="ins-tabs" role="group" aria-label="${tr('insights.speed')}">${series
    .map(
      (sr) =>
        `<button type="button" class="ins-tab" data-action="${action}" data-series="${esc(seriesKey(sr))}" aria-pressed="${seriesKey(sr) === active}"><i style="background:${speedColor(sr.speed)}"></i>${esc(seriesLabel(sr))}<small>${sr.points.length}</small></button>`,
    )
    .join('')}</div>`;
}

function chartCard(id: string, title: string, sub: string, series: Series[], active: string, tabAction: string, emptyText: string): string {
  const has = series.some((x) => x.points.length >= 3);
  return `<section class="ins-card ins-chart-card" aria-labelledby="${id}H"><div class="ins-card-head"><div><h3 id="${id}H">${title}</h3><p>${sub}</p></div>${speedToggles(series, active, tabAction)}</div>${has
      ? `<div class="ins-chart" data-chart="${id}"><div class="ins-chart-host"></div><button type="button" class="ins-tip" hidden aria-label="${tr('insights.openThisGameInReview')}"></button></div><div class="ins-legend"><span><i class="lg-dot"></i>${tr('insights.oneGame')}</span><span><i class="lg-line"></i>${tr('insights.averageOfTheLast15')}</span><span class="ins-chart-hint">${tr('insights.chartHint')}</span></div>`
      : `<p class="ins-empty">${emptyText}</p>`}</section>`;
}

export function renderProgress(r: InsightsReport, s: RenderState): string {
  const summary = r.summary;
  let delta = '';
  if (summary.recent_accuracy != null && summary.previous_accuracy != null) {
    const d = summary.recent_accuracy - summary.previous_accuracy;
    delta = tr('insights.yourLast20AnalysedGames', { value: fmt1(summary.recent_accuracy), value2: Math.abs(d) < 0.05 ? tr('insights.levelWith') : d > 0 ? tr('insights.pointsAbove', { value: fmt1(d) }) : tr('insights.pointsBelow', { value: fmt1(-d) }) });
  }
  return `<section class="ins-sec" aria-labelledby="insProgH"><div class="ins-sec-head"><h2 id="insProgH">${tr('insights.progress')}</h2><p>${tr('insights.howYourAccuracyAndRating', { delta })}</p></div><div class="ins-two">${chartCard(
    'accuracy',
    tr('summary.accuracy'),
    tr('insights.accuracyChartHelp', { value: accuracyMethodLabel(s.accuracyMethod) }),
    r.trends.accuracy,
    s.speedTab,
    'accuracy-tab',
    tr('insights.accuracyMinimum'),
  )}${chartCard(
    'rating',
    tr('insights.rating'),
    tr('insights.yourRatingAtTheStart'),
    r.trends.rating,
    s.ratingTab,
    'rating-tab',
    tr('insights.ratingMinimum'),
  )}</div></section>`;
}

/* --------------------------------------------------------------------- openings */

function recordBar(w: number, d: number, l: number): string {
  const n = Math.max(1, w + d + l);
  const p = (x: number): string => ((x / n) * 100).toFixed(1);
  return `<span class="rec" role="img" aria-label="${tr('insights.winsDrawsLosses', { value: w, value2: d, value3: l })}"><i class="rec-w" style="width:${p(w)}%"></i><i class="rec-d" style="width:${p(d)}%"></i><i class="rec-l" style="width:${p(l)}%"></i></span>`;
}

function scoreBar(score: number, low: number, high: number): string {
  return `<span class="sbar" aria-hidden="true"><i class="sbar-mid"></i><i class="sbar-ci" style="left:${(low * 100).toFixed(1)}%;width:${Math.max(1, (high - low) * 100).toFixed(1)}%"></i><i class="sbar-dot" style="left:${(score * 100).toFixed(1)}%"></i></span>`;
}

type OpeningResult = ReturnType<typeof openingResults>['results'][number];

function openingRow(result: OpeningResult, key: string, open: boolean, r: InsightsReport, now: number): string {
  const { row: o, variations, comparison, match } = result;
  let benchmark = '';
  if (open && comparison) {
    const gap = Math.round((o.score - comparison.score) * 1000) / 10;
    const context = tr('openings.compare', { score: formatPercent(comparison.score, 1), games: tn('count.games', comparison.games) });
    benchmark = `<p class="ins-benchmark">${esc(context)} ${tr('openings.gap')}: <b>${gap > 0 ? '+' : ''}${formatDecimal(gap, 1)}</b></p>`;
  }
  const variationDetails = open && variations.length > 0 ? `<div class="ins-variations"><span class="ins-label">${tr('insights.variations')}</span>${variations.map((v) => `<div class="ins-variation" data-variation="${esc(v.variation ?? '')}"><div class="ins-variation-stats"><a class="oc-name oc-profile" href="${formatRoute({ name: 'opening', opening: v.name })}" aria-label="${esc(`Opening profile for ${v.name}`)}">${esc(v.variation ?? v.name)}</a>${v.eco ? `<small class="oc-eco">${esc(v.eco)}</small>` : ''}<b>${v.games} ${v.games === 1 ? tr('insights.game') : tr('insights.games')}</b><span class="rec-text">${v.wins}-${v.draws}-${v.losses}</span><span class="sc"><b>${pctText(v.score)}</b>${scoreBar(v.score, v.score_low, v.score_high)}</span></div><div class="ins-chips">${gameChips(v.example_ids, r, now, 3)}<button class="chip-btn" data-action="train-opening" data-key="${esc(`${v.color}:${v.name}`)}">${tr('insights.trainThis')}</button></div></div>`).join('')}</div>` : '';
  const profile = `<p class="ins-profile-link"><a class="chip-btn" href="${formatRoute({ name: 'opening', opening: o.name })}">${icons.library(14)}<span>${esc(`Your opening profile for ${o.name}`)}</span></a></p>`;
  const examples = open ? `<tr class="ins-row-more"><td colspan="5">${profile}${benchmark}${variationDetails}<div class="ins-games"><span class="ins-label">${tr('insights.gamesInThisOpeningWorst')}</span><div class="ins-chips">${gameChips(o.example_ids, r, now, 5)}</div></div></td></tr>` : '';
  const acc = o.opening_accuracy != null ? formatPercentValue(o.opening_accuracy, 1) : '\u2013';
  return `<tr class="ins-row" data-key="${esc(key)}" data-open="${open}"><th scope="row"><button class="ins-row-btn" data-action="toggle-opening" data-key="${esc(key)}" aria-expanded="${open}"><span class="oc-dot" data-c="${o.color}" title="${o.color === 'w' ? tr('insights.filterWhite') : tr('insights.filterBlack')}"></span><span class="oc-name">${esc(o.name)}${match ? `<small class="ins-match">${esc(match.variation ?? match.name)} ${esc(match.eco ?? '')}</small>` : ''}</span>${o.eco ? `<small class="oc-eco">${esc(o.eco)}</small>` : ''}</button></th><td class="num" data-l="${tr('insights.gamesHeading')}">${o.games}</td><td data-l="${tr('insights.record')}">${recordBar(o.wins, o.draws, o.losses)}<small class="rec-text">${o.wins}-${o.draws}-${o.losses}</small></td><td data-l="${tr('insights.scoreHeading')}"><span class="sc"><b>${pctText(o.score)}</b>${scoreBar(o.score, o.score_low, o.score_high)}</span></td><td class="num" data-l="${tr('insights.openingAccuracy')}">${acc}<small class="ins-faint"> ${o.analysed > 0 ? `n=${o.analysed}` : ''}</small> <button class="chip-btn" data-action="train-opening" data-key="${esc(key)}">${tr('insights.trainThis')}</button></td></tr>${examples}`;
}

export function renderOpeningResults(r: InsightsReport, s: RenderState): string {
  const { results, total } = openingResults(r.trends.openings, s.openingSort, s.filters.colour, s.openingFilter, r.trends.splits);
  const th = (key: string, label: string, align = ''): string => {
    const on = s.openingSort.key === key;
    return `<th scope="col" class="${align}" aria-sort="${on ? (s.openingSort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}"><button class="ins-sort" data-action="sort-openings" data-key="${key}">${label}<span class="ins-sort-ind" aria-hidden="true">${on ? (s.openingSort.dir === 'asc' ? icons.chevronUp(12) : icons.chevronDown(12)) : ''}</span></button></th>`;
  };
  let body: string;
  if (results.length === 0) {
    body = `<p class="ins-empty">${total ? tr('openings.none') : tr('insights.noNamedOpeningPositionsWere')}</p>`;
  } else {
    body = `<div class="ins-table-wrap"><table class="ins-table"><thead><tr>${th('name', tr('summary.opening'))}${th('games', tr('insights.gamesHeading'), 'num')}<th scope="col">${tr('insights.record')}</th>${th('score', tr('insights.scoreHeading'))}${th('accuracy', tr('insights.openingAccuracy'), 'num')}</tr></thead><tbody>${results
      .map((result) => {
        const key = `${result.row.color}:${result.row.name}`;
        return openingRow(result, key, s.expanded.has(`op:${key}`), r, s.now);
      })
      .join('')}</tbody></table></div>`;
  }
  return `<div class="ins-opening-count" role="status">${tr('openings.count', { shown: results.length, total })}</div>${body}`;
}

export function renderOpenings(r: InsightsReport, s: RenderState): string {
  const { query, minimum } = s.openingFilter ?? ALL_OPENINGS;
  const options = [1, 5, 10, 20, 50].map((n) =>
    `<option value="${n}"${n === minimum ? ' selected' : ''}>${n === 1 ? tr('openings.any') : tr('openings.atLeast', { count: n })}</option>`).join('');
  return `<section class="ins-sec" aria-labelledby="insOpenH">
    <div class="ins-sec-head"><h2 id="insOpenH">${tr('insights.resultsByOpening')}</h2><p>${tr('openings.help')}</p></div>
    <div class="ins-card ins-card-flush">
      <div class="ins-opening-tools">
        <input type="search" id="insOpeningSearch" aria-label="${esc(tr('openings.search'))}" placeholder="${esc(tr('openings.search'))}" value="${esc(query)}">
        <label class="sel"><select id="insOpeningMin" aria-label="${esc(tr('openings.minimum'))}">${options}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
        <button class="chip-btn" data-action="reset-openings">${tr('openings.clear')}</button>
      </div>
      <div id="insOpeningResults">${renderOpeningResults(r, s)}</div>
    </div>
  </section>`;
}

/* ----------------------------------------------------------- phases and errors */

const PHASE_LABEL: Record<string, string> = { get opening() { return tr('summary.opening'); }, get middlegame() { return tr('summary.middlegame'); }, get endgame() { return tr('summary.endgame'); } };

function phaseRow(p: PhaseRow, mean: number | null): string {
  if (p.accuracy == null) {
    return `<li class="ph-row"><span class="ph-name">${PHASE_LABEL[p.phase]}</span><span class="ins-faint">${tr('insights.notEnoughAnalysedGames')}</span></li>`;
  }
  const pos = (v: number): number => Math.max(0, Math.min(100, ((v - 50) / 50) * 100));
  const range = p.acc_low != null && p.acc_high != null ? `<i class="ph-ci" style="left:${pos(p.acc_low).toFixed(1)}%;width:${Math.max(1, pos(p.acc_high) - pos(p.acc_low)).toFixed(1)}%"></i>` : '';
  const mark = mean != null ? `<i class="ph-mean" style="left:${pos(mean).toFixed(1)}%" title="${tr('insights.yourAverage', { value: fmt1(mean) })}"></i>` : '';
  return `<li class="ph-row"><span class="ph-name">${PHASE_LABEL[p.phase]}</span><span class="ph-track" aria-hidden="true"><i class="ph-fill" style="width:${pos(p.accuracy).toFixed(1)}%"></i>${range}${mark}</span><span class="ph-val"><b>${formatPercentValue(p.accuracy, 1)}</b><small>${tr('insights.phaseSample', { games: p.games, value: p.errors_per_100 != null ? tr('insights.errorsPer100Moves', { value: fmt1(p.errors_per_100) }) : '' })}</small></span></li>`;
}

export function renderPhases(r: InsightsReport, s: RenderState): string {
  const mean = r.summary.mean_accuracy;
  const rows = r.trends.phases;
  const any = rows.some((p) => p.accuracy != null);
  return `<section class="ins-card" aria-labelledby="insPhaseH"><div class="ins-card-head"><div><h3 id="insPhaseH">${tr('insights.accuracyByPhase')}</h3><p>${tr('insights.meanAccuracyOfYourMoves', { value: accuracyMethodLabel(s.accuracyMethod) })}</p></div></div>${any ? `<ul class="ph-list">${rows.map((p) => phaseRow(p, mean)).join('')}</ul>${chartGames('phases', claimGames(r, (id) => id.startsWith('phases:')), r, s)}` : `<p class="ins-empty">${tr('insights.analysisRequired')}</p>`}</section>`;
}

export function renderCauses(r: InsightsReport, s: RenderState): string {
  const rows = r.trends.causes;
  const total = rows.reduce((a, c) => a + c.count, 0);
  const body =
    rows.length === 0
      ? `<p class="ins-empty">${tr('insights.noBlundersWithARecorded')}</p>`
      : `<ul class="cause-list">${rows
          .map(
            (c) =>
              `<li><span class="cause-name">${esc(causeLabel(c.cause, c.label))}</span><span class="cause-track" aria-hidden="true"><i style="width:${(c.share * 100).toFixed(1)}%"></i></span><span class="cause-val"><b>${pctText(c.share)}</b><small>${c.count}</small></span></li>`,
          )
          .join('')}</ul><p class="ins-note">${tr('insights.causeCount', { value: tn('count.blunders', total) })}</p>${chartGames('causes', claimGames(r, (id) => id.startsWith('errors:cause:')), r, s)}`;
  return `<section class="ins-card" aria-labelledby="insCauseH"><div class="ins-card-head"><div><h3 id="insCauseH">${tr('insights.whyTheBlundersHappen')}</h3><p>${tr('insights.theCauseTheGraderTagged')}</p></div></div>${body}</section>`;
}

function pressureCol(p: PressureRow, max: number): string {
  const h = (v: number): string => `${Math.min(100, (v / max) * 100).toFixed(1)}%`;
  return `<li class="pr-col" data-p="${p.pressure}"><span class="pr-plot" aria-hidden="true"><i class="pr-bar" style="height:${h(p.error_rate)}"></i><i class="pr-ci" style="bottom:${h(p.error_low)};height:${Math.max(2, ((p.error_high - p.error_low) / max) * 100).toFixed(1)}%"></i></span><b>${pctText(p.error_rate)}</b><span class="pr-label">${esc(insightsLabel('pressure', p.pressure, p.label))}</span><small>${tr('insights.moveCount', { moves: formatNumber(p.moves) })}</small></li>`;
}

export function renderPressure(r: InsightsReport, s: RenderState): string {
  const rows = r.trends.pressure;
  const max = Math.max(0.05, ...rows.map((p) => p.error_high));
  const body =
    rows.length === 0
      ? `<p class="ins-empty">${tr('insights.needsAnalysedGamesThatHave')}</p>`
      : `<ol class="pr-list" aria-label="${tr('insights.errorRateByClockPressure')}">${rows.map((p) => pressureCol(p, max)).join('')}</ol><p class="ins-note">${tr('insights.errorRateHelp')}</p>${chartGames('pressure', claimGames(r, (id) => id.startsWith('errors:pressure:')), r, s)}`;
  return `<section class="ins-card" aria-labelledby="insPressH"><div class="ins-card-head"><div><h3 id="insPressH">${tr('insights.errorsAgainstTheClock')}</h3><p>${tr('insights.timePressureQuestion')}</p></div></div>${body}</section>`;
}

/* ------------------------------------------------------------------------ time */

function tile(label: string, value: string, sub: string, tone = ''): string {
  return `<div class="ins-tile"${tone ? ` data-tone="${tone}"` : ''}><span class="ins-tile-label">${label}</span><b>${value}</b><small>${sub}</small></div>`;
}

export function renderTime(r: InsightsReport, s: RenderState): string {
  const t = r.trends.time;
  const tiles: string[] = [];
  if (t.games_with_clock > 0) {
    for (const row of t.median_think_by_phase) {
      tiles.push(tile(tr('insights.thinkTime', { value: PHASE_LABEL[row.phase] }), `${row.median_seconds < 10 ? fmt1(row.median_seconds) : Math.round(row.median_seconds)} s`, tr('insights.medianPerMoveMoves', { moves: formatNumber(row.moves) })));
    }
    if (t.book_time_share != null) tiles.push(tile(tr('insights.clockOnBookMoves'), pctText(t.book_time_share), tr('insights.ofTheTimeYouUsed', { games_with_clock: t.book_time_games ?? t.games_with_clock })));
    tiles.push(tile(tr('insights.scrambles'), String(t.scramble_games), tr('insights.gamesWith3MovesIn')));
  }
  if (t.losses > 0) {
    const equalNote = t.flagged_from_equal > 0
      ? t.flagged_analysed != null && t.flagged_analysed < t.losses_on_time
        ? tr('insights.flaggedWhileEqualAnalysed', { flagged_from_equal: t.flagged_from_equal, flagged_analysed: t.flagged_analysed })
        : tr('insights.flaggedWhileEqual', { flagged_from_equal: t.flagged_from_equal })
      : tr('insights.lossesEndedOnTheClock');
    tiles.push(tile(tr('insights.lostOnTime'), tr('insights.lossesOnTime', { losses_on_time: t.losses_on_time, losses: t.losses }), equalNote, t.losses_on_time > 0 && t.losses_on_time / t.losses >= 0.2 ? 'warn' : ''));
  }
  const behind = claimGames(r, (id) => id.startsWith('time:'));
  const games = behind.length ? chartGames('time', behind, r, s) : '';
  const timeBody = tiles.length === 0 ? `<p class="ins-empty">${tr('insights.clockTimesAreNotStored')}</p>` : `<div class="ins-tiles">${tiles.join('')}</div>${games}`;
  return `<section class="ins-sec" aria-labelledby="insTimeH"><div class="ins-sec-head"><h2 id="insTimeH">${tr('summary.time')}</h2><p>${tr('insights.howYouSpendTheClock')}</p></div><div class="ins-two"><section class="ins-card" aria-label="${tr('summary.clock')}"><div class="ins-card-head"><div><h3>${tr('summary.clock')}</h3><p>${tr('insights.thinkTimesAndTimeTrouble')}</p></div></div>${timeBody}</section>${renderPressure(r, s)}</div></section>`;
}

/** What became of winning and losing positions, in points against the engine's expectation. */
export function renderConversion(r: InsightsReport): string {
  const c = r.trends.conversion;

  const conv: string[] = [];
  const pointText = (v: number): string => (Number.isInteger(v) ? String(v) : fmt1(v));
  const pct1 = (v: number): string => formatPercentValue(v * 100, 1);
  const comparison = (label: string, games: number, actual: number, expected: number | null, verb: string): string => {
    const value = tr('insights.pointsOfGames', { value: pointText(actual), games });
    if (expected == null) return tile(label, value, `${verb} ${pct1(actual / games)}`);
    const delta = actual - expected;
    const deltaText = tr('insights.points', { value: delta > 0 ? '+' : '', value2: fmt1(delta) });
    return tile(label, value, tr('insights.engineCurveExpects', { verb, value: pct1(actual / games), value2: pointText(expected), games, value3: pct1(expected / games), deltaText }));
  };
  if (c.winning_games > 0) {
    conv.push(comparison(tr('insights.fromWinningPositionsGames', { winning_games: c.winning_games }), c.winning_games, c.winning_score, c.winning_expected_points, tr('insights.youScored')));
  }
  if (c.losing_games > 0) {
    conv.push(comparison(tr('insights.fromLosingPositionsGames', { losing_games: c.losing_games }), c.losing_games, c.losing_saved_points, c.losing_expected_points, tr('insights.youSaved')));
  }
  const convBody = conv.length === 0 ? `<p class="ins-empty">${tr('insights.noGameReachedAClearly')}</p>` : `<div class="ins-tiles">${conv.join('')}</div>`;
  return `<section class="ins-sec" aria-labelledby="insConvH"><div class="ins-sec-head"><h2 id="insConvH">${tr('insights.conversion')}</h2><p>${tr('insights.winningMeans75OrMore')}</p></div><div class="ins-conversion">${convBody}</div></section>`;
}

export function renderRecurringPositions(r: InsightsReport): string {
  if (!r.recurring_positions) return '';
  const rows = r.recurring_positions.map((position) => {
    const color = position.fen.split(' ')[1] === 'b' ? 'b' : 'w';
    const choices = position.choices.map((choice) => {
      const examples = choice.examples.map((example) => {
        const href = formatRoute({ name: 'review', gameId: example.game_id, ply: example.ply });
        return `<a href="${esc(href)}" data-game="${esc(example.game_id)}" data-ply="${example.ply}">${tr('insights.ply', { opponent: esc(example.opponent), ply: example.ply })}</a>`;
      }).join('');
      return `<tr><th scope="row">${esc(choice.san || choice.uci)}</th><td>${choice.games}</td><td>${tr('insights.percentagePoints', { value: fmt1(choice.mean_ep_loss * 100) })}</td><td><div class="ins-position-links">${examples}</div></td></tr>`;
    }).join('');
    return `<article class="ins-card ins-recurring">
      <div><span class="ins-recurring-board" aria-hidden="true" data-fen-after="${esc(position.fen)}" data-color="${color}"></span>
        <p>${tr('insights.toMove', { value: plural(position.games, tr('insights.game'), tr('insights.games')), value2: color === 'b' ? tr('summary.black') : tr('summary.white') })}</p><button class="chip-btn" data-action="train-position" data-fen="${esc(position.fen)}">${tr('insights.trainThis')}</button></div>
      <div class="ins-recurring-table"><table aria-label="${tr('insights.movesFromThisPosition')}"><thead><tr><th>${tr('insights.move')}</th><th>${tr('insights.gamesHeading')}</th><th>${tr('insights.meanLoss')}</th><th>${tr('insights.reviewExamples')}</th></tr></thead><tbody>${choices}</tbody></table></div>
    </article>`;
  }).join('');
  return `<section class="ins-sec" aria-labelledby="insRecurringH"><div class="ins-sec-head">
    <h2 id="insRecurringH">${tr('insights.recurringPositions')}</h2><p>${tr('insights.recurringHelp')}</p>
    </div><div class="ins-recurring-list">${rows || `<p class="ins-empty">${tr('insights.noPositionsWithDifferentChoices')}</p>`}</div></section>`;
}

/* ------------------------------------------------------------------------ Brilliant moves */

function brilliantCard(m: BrilliantMove, r: InsightsReport, now: number): string {
  const brief = r.games[m.game_id];
  const label = moveLabel({ ply: m.ply, san: m.san, color: m.color });
  const href = formatRoute({ name: 'review', gameId: m.game_id, ply: m.ply });
  const game = briefLabel(brief, m.game_id);
  const when = m.started_at != null ? formatPlayed(m.started_at, now) : brief?.started_at != null ? formatPlayed(brief.started_at, now) : tr('insights.dateUnknown');
  return `<a class="ins-brilliant" data-class="brilliant" href="${esc(href)}" data-game="${esc(m.game_id)}" data-ply="${m.ply}" aria-label="${tr('insights.openBrilliantInReview', { label: esc(label), game: esc(game) })}">
    <span class="ins-brilliant-board" data-fen-after="${esc(m.fen_after)}" data-uci="${esc(m.uci)}" data-color="${m.color}" aria-hidden="true"></span>
    <span class="ins-brilliant-copy"><span class="ins-brilliant-top">${classBadge('brilliant', 24)}<span><b>${esc(label)}</b><small>${tr('class.brilliant')}</small></span></span><span class="ins-brilliant-game">${esc(game)}</span><span class="ins-brilliant-date">${esc(when)}</span></span><span class="ins-brilliant-go" aria-hidden="true">${icons.chevronRight(16)}</span>
  </a>`;
}

export function renderBrilliants(r: InsightsReport, s: RenderState): string {
  const brilliants = r.brilliants.filter((m) => m.class === 'brilliant');
  const counts = `<div class="ins-brilliant-counts" aria-label="${tr('insights.brilliantMovesInTheSelected')}"><span data-class="brilliant">${plural(brilliants.length, tr('class.brilliant'), tr('insights.brilliants'))}</span></div>`;
  const head = `<div class="ins-sec-head ins-brilliant-head"><div><h2 id="insBrilliantH">${tr('insights.brilliantMoves')}</h2><p>${tr('insights.brilliantsHelp')}</p></div>${counts}</div>`;
  if (brilliants.length === 0) {
    const text = r.games_analysed === 0 ? tr('insights.brilliantsPending') : tr('insights.noBrilliantMovesInThis');
    return `<section class="ins-sec" aria-labelledby="insBrilliantH" data-section="brilliants">${head}<p class="ins-empty">${text}</p></section>`;
  }
  const open = s.expanded.has('brilliants:all');
  const visible = open ? brilliants : brilliants.slice(0, 12);
  const more = brilliants.length > visible.length || open;
  return `<section class="ins-sec" aria-labelledby="insBrilliantH" data-section="brilliants">${head}<div class="ins-brilliant-grid">${visible.map((m) => brilliantCard(m, r, s.now)).join('')}</div>${more ? `<button class="chip-btn ins-brilliant-more" data-action="toggle-brilliants" data-key="brilliants" aria-expanded="${open}">${open ? tr('insights.showFewer') : tr('insights.showAllMoves', { length: brilliants.length })}</button>` : ''}</section>`;
}

/* ------------------------------------------------------------------------ splits */

function splitGroup(title: string, rows: SplitRow[], r: InsightsReport, s: RenderState): string {
  if (rows.length < 2) return '';
  return `<div class="sp-group"><h4>${title}</h4><ul class="sp-list">${rows
    .map((x) => {
      const ids = splitGames(r, x.dimension, x.key);
      const cells = `<span class="sp-n">${x.games}</span><span class="sc"><b>${pctText(x.score)}</b>${scoreBar(x.score, x.score_low, x.score_high)}</span>${x.accuracy != null ? `<span class="sp-acc">${formatPercentValue(x.accuracy, 1)}</span>` : '<span class="sp-acc ins-faint">\u2013</span>'}`;
      if (ids.length === 0) return `<li><div class="sp-row"><span class="sp-name">${esc(x.label)}</span>${cells}</div></li>`;
      // The whole row opens the games of its slice.
      const key = `split:${x.dimension}:${x.key}`;
      return `<li><details class="ins-more" data-more="${esc(key)}"${s.expanded.has(`more:${key}`) ? ' open' : ''}><summary class="sp-row"><span class="sp-name">${icons.chevronRight(14)}${esc(x.label)}</span>${cells}</summary><div class="ins-more-body"><span class="ins-label">${tr('insights.exampleGames')}</span><div class="ins-chips">${gameChips(ids, r, s.now, 5)}</div></div></details></li>`;
    })
    .join('')}</ul></div>`;
}

const HOUR_ORDER = ['night', 'morning', 'afternoon', 'evening'];
const HOUR_NAME: Record<string, string> = { get night() { return tr('insights.night0006'); }, get morning() { return tr('insights.morning0612'); }, get afternoon() { return tr('insights.afternoon1218'); }, get evening() { return tr('insights.evening1824'); } };

export function renderSplits(r: InsightsReport, s: RenderState): string {
  const by = (d: string): SplitRow[] => r.trends.splits.filter((x) => x.dimension === d);
  const hours = by('hour')
    .map((x) => ({ ...x, label: HOUR_NAME[x.key] ?? x.label }))
    .sort((a, b) => HOUR_ORDER.indexOf(a.key) - HOUR_ORDER.indexOf(b.key));
  const speeds = by('speed').map((x) => ({ ...x, label: speedLabel(x.key) || x.label }));
  const colours = by('color').map((x) => ({ ...x, label: tr(x.key === 'w' ? 'summary.white' : 'summary.black') }));
  const platforms = by('platform').map((x) => ({ ...x, label: platformLabel(x.label) }));
  const groups = [splitGroup(tr('insights.colour'), colours, r, s), splitGroup(tr('insights.timeControl'), speeds, r, s), splitGroup(tr('insights.hourOfDay'), hours, r, s), splitGroup(tr('insights.platform'), platforms, r, s)].filter(Boolean);
  const body =
    groups.length === 0
      ? `<p class="ins-empty">${tr('insights.splitsAppearOnceThereAre')}</p>`
      : `<div class="sp-grid"><div class="sp-head" aria-hidden="true"><span></span><span>${tr('insights.gamesHeading')}</span><span>${tr('insights.scoreHeading')}</span><span>${tr('summary.accuracy')}</span></div>${groups.join('')}</div>`;
  return `<section class="ins-sec" aria-labelledby="insSplitH"><div class="ins-sec-head"><h2 id="insSplitH">${tr('insights.colourSpeedAndHour')}</h2><p>${tr('insights.yourScoreInEachSlice')}</p></div><div class="ins-card">${body}</div></section>`;
}

/* ---------------------------------------------------------------------- findings */

function claimCard(c: Claim, r: InsightsReport, s: RenderState): string {
  const need = needsMoreText(c, r);
  const impact = formatImpact(c.impact?.rating_points);
  return `<article class="ins-claim" id="claim-${esc(c.id.replace(/[^a-z0-9]+/gi, '-'))}" data-claim="${esc(c.id)}" data-kind="${c.kind}" data-status="${c.status}">
    <header><div class="ins-tags"><span class="ins-fam">${esc(familyLabel(c.family))}</span><span class="ins-kind" data-kind="${c.kind}">${kindLabel(c.kind)}</span>${statusTag(c)}<span class="ins-n">${esc(formatN(c))}</span>${impact ? `<span class="ins-impact">${esc(impact)}</span>` : ''}</div><h3>${esc(findingText(c.title))}</h3></header>
    <p class="ins-claim-body">${esc(findingText(c.body))}</p>
    ${need ? `<p class="ins-need">${esc(need)}.</p>` : ''}
    ${c.kind === 'weakness' ? `<button class="chip-btn" data-action="train-claim" data-id="${esc(c.id)}">${tr('insights.trainThis')}</button>` : ''}
    ${claimGamesBlock(c, r, s, 3)}
    ${claimDetails(c, findingText(c.action), s)}
  </article>`;
}

const groups = (): { status: Claim['status']; title: string; hint: string }[] => [
  { status: 'established', title: tr('insights.established'), hint: tr('insights.atLeast20ObservationsAnd') },
  { status: 'emerging', title: tr('insights.emerging'), hint: tr('insights.notEnoughGamesYetTreat') },
  { status: 'resolved', title: tr('insights.resolved'), hint: tr('insights.trueOfYourOlderGames') },
  { status: 'stale', title: tr('insights.stale'), hint: tr('insights.notSeenInYourLast') },
];

/** How a finding becomes established: the long version of the status labels. */
function renderMethod(r: InsightsReport, s: RenderState, extra = ''): string {
  return disclosure('method', tr('insights.howFindingsWork'), `<p>${tr('insights.everyClaimListsTheGames', { min_established_n: r.min_established_n, min_established_n2: r.min_established_n })}</p><dl class="ins-method">${groups().map((g) => `<div><dt>${g.title}</dt><dd>${g.hint}</dd></div>`).join('')}</dl>${extra}`, s);
}

/** One view's findings. Priorities are on the Overview and are only counted here, not repeated. */
export function renderFindings(r: InsightsReport, s: RenderState): string {
  const view = s.view ?? 'overview';
  const claims = viewClaims(r, view);
  const byId = new Map(r.claims.map((c) => [c.id, c] as const));
  const elsewhere = priorities(r).filter((f) => {
    const c = byId.get(f.claim_id);
    return c && claimView(c) === view;
  }).length;
  if (claims.length === 0 && elsewhere === 0) return '';
  const counts = claimCounts(claims);
  const chips: [ClaimFilter, string][] = [
    ['all', tr('insights.all')],
    ['weakness', tr('insights.weaknesses')],
    ['strength', tr('insights.strengths')],
    ['resolved', tr('insights.resolved')],
  ];
  const filterBar = claims.length === 0 ? '' : `<div class="ins-filter" role="group" aria-label="${tr('insights.filterFindings')}">${chips
    .map(([k, l]) => `<button class="tgl" data-action="claim-filter" data-filter="${k}" aria-pressed="${s.claimFilter === k}">${l}<small>${counts[k]}</small></button>`)
    .join('')}</div>`;
  const visible = claims.filter((c) => matchesClaimFilter(c, s.claimFilter));
  const sections = groups().map((g) => {
    const list = visible.filter((c) => c.status === g.status);
    if (list.length === 0) return '';
    return `<div class="ins-group" data-status="${g.status}"><h3 class="ins-group-h">${g.title}<small>${list.length}</small></h3><div class="ins-claims">${list.map((c) => claimCard(c, r, s)).join('')}</div></div>`;
  }).join('');
  const body = claims.length === 0 ? '' : sections || `<p class="ins-empty">${tr('insights.noFindingsInThisGroup')}</p>`;
  const link = elsewhere > 0 ? `<p><a class="ins-link" ${viewHref('overview')}>${tn('insights.prioritiesElsewhere', elsewhere)}</a></p>` : '';
  return `<section class="ins-sec" aria-labelledby="insFindH"><div class="ins-sec-head"><h2 id="insFindH">${tr('insights.findingsInView')}</h2>${link}</div>${filterBar}${body}${claims.length ? renderMethod(r, s) : ''}</section>`;
}

/* ----------------------------------------------------------- move classifications */

// Best and Excellent share the same review colour. Give Excellent its own shade in the pie.
const sliceColor = (cls: MoveClass): string => cls === 'excellent' ? 'var(--ins-class-excellent)' : `var(--c-${cls})`;

function renderMoveClassifications(r: InsightsReport, classLabels: RenderState['classLabels']): string {
  const rows = MOVE_CLASSES
    .map((cls) => ({ cls, count: r.move_class_counts?.[cls] ?? 0 }))
    .filter(({ count }) => count > 0);
  const total = rows.reduce((sum, { count }) => sum + count, 0);
  if (!total) return '';

  let end = 0;
  const slices = rows.map(({ cls, count }) => {
    const start = end;
    end += count;
    return `${sliceColor(cls)} ${(start * 100) / total}% ${(end * 100) / total}%`;
  });
  const background = rows.length === 1 ? sliceColor(rows[0].cls) : `conic-gradient(${slices.join(',')})`;
  const legend = rows.map(({ cls, count }) => {
    const share = count / total;
    const label = classLabel({ class_labels: classLabels }, cls);
    return `<li><span aria-hidden="true">${classBadge(cls, 20)}</span><span>${esc(label)}</span><b>${share < 0.001 ? `&lt;${formatPercentValue(0.1, 1)}` : formatPercent(share, 1)}</b></li>`;
  });

  return `<section class="ins-sec" aria-labelledby="insClassH">
    <div class="ins-sec-head"><h2 id="insClassH">${tr('insights.moveClassifications')}</h2><p>${tr('insights.classificationSample', { value: plural(total, tr('insights.classifiedMove'), tr('insights.classifiedMoves')) })}</p></div>
    <div class="ins-card ins-class-card">
      <div class="ins-class-pie" aria-hidden="true" style="background:${background}"></div>
      <ul class="ins-class-legend" role="list">${legend.join('')}</ul>
    </div>
  </section>`;
}

/* ------------------------------------------------------------------------- page */

/* --------------------------------------------------------------------- overview */

/** The time control with the most dated points, for the headline rating. */
function mainSeries(series: Series[]): Series | null {
  return [...series].sort((a, b) => b.points.length - a.points.length)[0] ?? null;
}

function signed(n: number, digits = 0): string {
  const v = digits ? formatDecimal(n, digits) : String(Math.round(n));
  return n > 0 ? `+${v}` : n < 0 ? `−${v.replace('-', '')}` : v;
}

/** One line in the "Worth a look" list; it opens the view and section that explain it. */
function glanceRow(tone: 'weak' | 'strong' | 'info', label: string, text: string, view: InsightsViewName, section: string): string {
  const icon = tone === 'weak' ? icons.warn(16) : tone === 'strong' ? icons.star(16) : icons.info(16);
  return `<li><a class="ins-glance" ${viewHref(view, section)} data-tone="${tone}"><span class="ins-glance-icon" aria-hidden="true">${icon}</span><span class="ins-glance-text"><small>${esc(label)}</small><b>${esc(text)}</b></span><span class="ins-glance-go" aria-hidden="true">${icons.chevronRight(14)}</span></a></li>`;
}

/** "Is it getting better?": accuracy, rating and record on one line, each opening Progress. */
export function renderBetter(r: InsightsReport, s: RenderState): string {
  const sm = r.summary;
  const tiles: string[] = [];
  const tile = (label: string, value: string, sub: string, trend = ''): void => {
    const arrow = trend ? `<span class="ins-kpi-trend" aria-hidden="true">${trend === 'up' ? '\u25b2' : '\u25bc'}</span>` : '';
    tiles.push(`<a class="ins-tile ins-kpi" ${viewHref('progress')}${trend ? ` data-trend="${trend}"` : ''}><span class="ins-tile-label">${label}</span> <b>${value}</b> <small>${arrow}${sub}</small></a>`);
  };

  const change = accuracyChange(sm);
  const verdict = !change
    ? tr('insights.betterUnknown')
    : change.trend === 'level'
      ? tr('insights.betterLevel')
      : tr(change.trend === 'up' ? 'insights.betterUp' : 'insights.betterDown', { value: fmt1(Math.abs(change.points)) });
  tile(
    tr('summary.accuracy'),
    sm.mean_accuracy != null ? `${fmt1(sm.mean_accuracy)}<span class="ins-kpi-unit">%</span>` : '\u2013',
    esc(change
      ? change.trend === 'level' ? tr('insights.last20GamesLevelWith') : tr('insights.last20GamesVsThe', { value: signed(change.points, 1) })
      : s.kind === 'ready' ? accuracyMethodLabel(s.accuracyMethod) : tr('insights.needsAnalysedGames')),
    change && change.trend !== 'level' ? change.trend : '',
  );

  const rs = mainSeries(r.trends.rating);
  if (rs && rs.points.length > 0) {
    const last = rs.points[rs.points.length - 1]!.value;
    const d = last - rs.points[0]!.value;
    const trend = rs.points.length < 2 || d === 0 ? '' : d > 0 ? 'up' : 'down';
    const count = plural(rs.points.length, tr('insights.game'), tr('insights.games'));
    tile(tr('insights.speedRating', { label: esc(seriesLabel(rs)) }), String(Math.round(last)), trend ? tr('insights.trendOverPeriod', { value: signed(d), value2: count }) : tr('insights.over', { value: count }), trend);
  } else {
    tile(tr('insights.rating'), '\u2013', tr('insights.noRatedGamesWithDates'));
  }

  const games = sm.wins + sm.draws + sm.losses;
  const score = sm.score ?? (games > 0 ? (sm.wins + sm.draws / 2) / games : null);
  tile(tr('insights.record'), `${score != null ? pctText(score) : '\u2013'}<span class="ins-kpi-unit">${tr('insights.scoreUnit')}</span>`, tr('insights.wonDrawnLost', { wins: sm.wins, draws: sm.draws, losses: sm.losses }));

  return `<section class="ins-sec ins-better" aria-labelledby="insBetterH"><div class="ins-sec-head"><h2 id="insBetterH">${tr('insights.gettingBetter')}</h2><p>${verdict}</p></div><div class="ins-kpis">${tiles.join('')}</div></section>`;
}

/** What did not make the priorities: the strongest area, openings, brilliant moves and where the other findings are. */
export function renderHighlights(r: InsightsReport, s: RenderState): string {
  const rows: string[] = [];
  const strength = r.games_analysed >= 5 ? r.coach_brief?.top_strength : null;
  if (strength) rows.push(glanceRow('strong', tr('insights.strongestArea'), strength, 'overview', 'skills'));
  const openings = r.trends.openings.filter((o) => o.variation == null && o.games >= 5);
  if (openings.length >= 2) {
    const best = [...openings].sort((a, b) => b.score - a.score || b.games - a.games)[0]!;
    const worst = [...openings].sort((a, b) => a.score - b.score || b.games - a.games)[0]!;
    const text = (o: OpeningRow) => tr('insights.openingScore', { name: o.name, value: o.color === 'w' ? tr('insights.asWhite') : tr('insights.asBlack'), value2: pctText(o.score), value3: plural(o.games, tr('insights.game'), tr('insights.games')) });
    rows.push(glanceRow('info', tr('insights.bestOpening'), text(best), 'openings', 'openings'));
    // An opening that is already a priority above is not repeated.
    const listed = priorities(r).some((f) => f.claim_id.startsWith(`openings:result:${worst.color}:`) && f.headline.includes(worst.name));
    if (worst !== best && worst.score < 0.5 && !listed) rows.push(glanceRow('weak', tr('insights.toughestOpening'), text(worst), 'openings', 'openings'));
  }
  const brilliants = r.brilliants.filter((m) => m.class === 'brilliant').length;
  if (brilliants > 0 && s.kind === 'ready') rows.push(glanceRow('strong', tr('insights.highlights'), tr('insights.toReplay', { value: plural(brilliants, tr('insights.brilliantMove'), tr('insights.brilliantPlural')) }), 'tactics', 'brilliants'));
  for (const view of INSIGHTS_VIEWS) {
    const claims = viewClaims(r, view);
    if (claims.length === 0) continue;
    const count = (status: Claim['status']) => claims.filter((c) => c.status === status).length;
    rows.push(glanceRow('info', viewLabel(view), tr('insights.moreFindingsBy', { value: tn('insights.moreFindings', claims.length), established: count('established'), emerging: count('emerging') }), view, 'findings'));
  }
  if (rows.length === 0) return '';
  return `<section class="ins-sec" aria-labelledby="insGlanceH"><div class="ins-sec-head"><h2 id="insGlanceH">${tr('insights.worthALook')}</h2><p>${tr('insights.worthALookHelp')}</p></div><ul class="ins-glance-list">${rows.join('')}</ul></section>`;
}

/* ------------------------------------------------------------- skill profile and cohort */

function cohortMetricCard(m: CohortMetricComparison): string {
  const fmtVal = (v: number | null): string => {
    if (v == null) return '\u2013';
    return m.unit === 'percent' ? formatPercentValue(v, 1) : formatDecimal(v, 2);
  };
  const deltaText = (): string => {
    if (m.delta == null || m.status === 'insufficient_data') return tr('insights.samplePending');
    const abs = m.unit === 'percent' ? tr('insights.pointsUnit', { value: fmt1(Math.abs(m.delta)) }) : formatDecimal(Math.abs(m.delta), 2);
    if (m.status === 'on_par') return tr('insights.onPar');
    const good = m.status === 'above';
    const dir = m.delta > 0 ? '+' : '\u2212';
    return `${dir}${abs} (${good ? tr('insights.stronger') : tr('insights.trailing')})`;
  };
  return `<div class="dna-peer-tile" data-status="${m.status}">
    <span class="ins-tile-label">${esc(m.label)}</span>
    <div class="dna-peer-nums"><b>${fmtVal(m.player_value)}</b><small>${tr('insights.versusPeer', { value: fmtVal(m.cohort_value) })}</small></div>
    <span class="dna-peer-delta" data-status="${m.status}">${esc(deltaText())}</span>
  </div>`;
}

/** The view with the games and moves behind one skill area. */
const AXIS_TARGET: Record<SkillAxis['id'], [InsightsViewName, string]> = {
  openings: ['openings', 'openings'],
  tactics: ['tactics', 'motifs'],
  blunder_control: ['tactics', 'moves'],
  conversion: ['time', 'conversion'],
  clock: ['time', 'time'],
};

function skillAxisBar(a: SkillAxis): string {
  const pct = a.score != null ? Math.max(0, Math.min(100, a.score)) : 0;
  const peer = a.cohort_score != null ? Math.max(0, Math.min(100, a.cohort_score)) : null;
  const val = a.score != null ? `<b>${Math.round(a.score)}</b><small>/100${a.estimated_elo != null ? ` · ~${a.estimated_elo}` : ''}</small>` : `<b class="ins-faint">–</b><small>${tr('insights.noSample')}</small>`;
  const prov = a.provisional ? `<span class="dna-prov" title="${tr('insights.skillProvisional', { sample_unit: esc(a.sample_unit), sample_n: a.sample_n })}">${tr('insights.provisional')}</span>` : '';
  return `<li class="dna-axis" data-axis="${a.id}" data-provisional="${a.provisional}">
    <div class="dna-axis-top"><span class="dna-axis-name"><a class="ins-link" ${viewHref(...(AXIS_TARGET[a.id] ?? ['overview']))} aria-label="${esc(tr('insights.areaLink', { label: axisLabel(a) }))}">${esc(axisLabel(a))}</a>${prov}</span><span class="dna-axis-score">${val}</span></div>
    <span class="dna-track" aria-hidden="true">${a.score != null ? `<i class="dna-fill" style="width:${pct.toFixed(1)}%"></i>` : ''}${peer != null ? `<i class="dna-peer-mark" style="left:${peer.toFixed(1)}%" title="${tr('insights.peerMark', { value: Math.round(peer) })}"></i>` : ''}</span>
    <small class="dna-axis-detail">${esc(a.detail)} · ${formatNumber(a.sample_n)} ${esc(a.sample_unit)}</small>
  </li>`;
}

export function renderSkillProfile(r: InsightsReport): string {
  const sp = r.skill_profile;
  const cohort = r.cohort;
  if (!sp && !cohort) return '';

  let profileCard = '';
  if (sp) {
    const badge = sp.provisional
      ? `<span class="ins-status" data-status="emerging" title="${tr('insights.skillThreshold', { established_threshold: sp.established_threshold, games_analysed: sp.games_analysed, established_threshold2: sp.established_threshold })}">${tr('insights.skillProgress', { games_analysed: sp.games_analysed, established_threshold: sp.established_threshold })}</span>`
      : `<span class="ins-status" data-status="established" title="${tr('insights.skillSample', { games_analysed: sp.games_analysed })}">${tr('insights.skillConfirmed', { games_analysed: formatNumber(sp.games_analysed) })}</span>`;
    const radar = drawSkillRadar(sp.axes.map((a) => ({ ...a, label: axisLabel(a) })), cohort?.band_label);
    const legend = `<div class="dna-legend"><span><i class="dna-lg-you"></i>${tr('settings.you')}</span>${cohort ? `<span><i class="dna-lg-peer"></i>${tr('insights.peerTypical', { band_label: esc(cohort.band_label) })}</span>` : ''}</div>`;
    const peerBlock = cohort
      ? `<div class="dna-peers">
          <div class="dna-peers-head"><h3>${tr('insights.peerComparison', { band_label: esc(cohort.band_label) })}</h3><small>${cohort.rating_estimated ? tr('insights.peerAccuracy') : tr('insights.peerRating', { value: cohort.player_rating ?? '' })}</small></div>
          <div class="dna-peer-grid">${cohort.metrics.map(cohortMetricCard).join('')}</div>
        </div>`
      : '';
    profileCard = `<section class="ins-card ins-dna" data-provisional="${sp.provisional}" aria-labelledby="insSkillsH">
      <div class="ins-dna-head">
        <div><h2 id="insSkillsH">${tr('insights.skillProfile')}</h2><p>${tr('insights.skillHelp')}</p></div>
        <div class="ins-dna-overall"><span class="dna-score-big"><b>${Math.round(sp.overall_score)}</b><small>/100</small></span><span class="dna-elo-est">${tr('insights.estimatedElo', { overall_elo: sp.overall_elo })}</span>${badge}</div>
      </div>
      <div class="ins-dna-grid">
        <div class="ins-dna-radar">${radar}${legend}</div>
        <ul class="dna-axes" role="list">${sp.axes.map(skillAxisBar).join('')}</ul>
      </div>
      ${peerBlock}
    </section>`;
  } else if (cohort) {
    profileCard = `<section class="ins-card ins-dna" data-provisional="true" aria-labelledby="insSkillsH">
      <div class="ins-dna-head"><div><h2 id="insSkillsH">${tr('insights.peerComparison', { band_label: esc(cohort.band_label) })}</h2><p>${tr('insights.skillMinimum')}</p></div></div>
      <div class="dna-peer-grid">${cohort.metrics.map(cohortMetricCard).join('')}</div>
    </section>`;
  }

  return profileCard;
}

/* ----------------------------------------------------- archive-wide tactics motif index */

const MOTIF_OUTCOME_LABEL: Record<MotifExample['outcome'], string> = {
  get found() { return tr('insights.motifFound'); },
  get missed() { return tr('insights.motifMissed'); },
  get allowed() { return tr('insights.motifAllowed'); },
};

function motifExampleLink(e: MotifExample, r: InsightsReport, now: number): string {
  const brief = r.games[e.game_id];
  const color = brief?.color ?? (e.ply % 2 === 1 ? 'w' : 'b');
  const move = moveLabel({ ply: e.ply, san: e.san || '?', color });
  const href = formatRoute({ name: 'review', gameId: e.game_id, ply: e.ply });
  const who = brief ? briefLabel(brief, e.game_id) : e.game_id;
  const when = e.started_at != null ? formatPlayed(e.started_at, now) : brief?.started_at != null ? formatPlayed(brief.started_at, now) : '';
  return `<a class="motif-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" data-outcome="${e.outcome}" aria-label="${esc(tr('insights.motifReview', { move, value: MOTIF_OUTCOME_LABEL[e.outcome], who }))}">
    <span class="motif-tag" data-outcome="${e.outcome}">${MOTIF_OUTCOME_LABEL[e.outcome]}</span>
    <b>${esc(move)}</b>
    <span class="motif-ex-game">${esc(who)}${when ? ` · ${esc(when)}` : ''}</span>
  </a>`;
}

function motifCard(m: TacticsMotifRow, open: boolean, r: InsightsReport, now: number): string {
  const findPct = m.find_rate != null ? Math.round(m.find_rate * 100) : null;
  const shown = open ? m.examples : m.examples.slice(0, 3);
  const more = m.examples.length > 3;
  return `<article class="ins-card motif-card" data-motif="${esc(m.id)}">
    <header class="motif-head">
      <div class="motif-title"><h3>${esc(motifLabel(m))}</h3><small>${plural(m.total, tr('insights.occurrence'), tr('insights.occurrences'))}</small></div>
      ${findPct != null ? `<span class="motif-rate" title="${tr('insights.findRateHelp')}"><b>${formatPercentValue(findPct)}</b><small>${tr('insights.foundRate')}</small></span>` : ''}
    </header>
    <div class="motif-counts" role="group" aria-label="${tr('insights.motifCounts', { label: esc(motifLabel(m)) })}">
      <span class="motif-pill" data-outcome="found"><b>${formatNumber(m.found)}</b> ${tr('insights.motifFound')}</span>
      <span class="motif-pill" data-outcome="missed"><b>${formatNumber(m.missed)}</b> ${tr('insights.motifMissed')}</span>
      <span class="motif-pill" data-outcome="allowed"><b>${formatNumber(m.allowed)}</b> ${tr('insights.motifAllowed')}</span>
    </div>
    ${findPct != null ? `<div class="motif-bar" aria-hidden="true"><i style="width:${findPct}%"></i></div>` : ''}
    ${shown.length > 0 ? `<div class="motif-examples">${shown.map((e) => motifExampleLink(e, r, now)).join('')}</div>` : ''}
    ${more ? `<button class="chip-btn motif-more" data-action="toggle-motif" data-key="${esc(m.id)}" aria-expanded="${open}">${open ? tr('insights.showFewer') : tr('insights.allExamples', { length: m.examples.length })}</button>` : ''}
  </article>`;
}

export function renderTacticsMotifs(r: InsightsReport, s: RenderState): string {
  const rows = r.tactics_motifs ?? [];
  const head = `<div class="ins-sec-head"><h2 id="insTacticsH">${tr('insights.motifsTitle')}</h2><p>${tr('insights.motifsHelp')}</p></div>`;
  if (rows.length === 0) {
    return `<section class="ins-sec" aria-labelledby="insTacticsH" data-section="tactics">${head}<p class="ins-empty">${tr('insights.motifsEmpty')}</p></section>`;
  }
  return `<section class="ins-sec" aria-labelledby="insTacticsH" data-section="tactics">${head}<div class="motif-grid">${rows.map((m) => motifCard(m, s.expanded.has(`motif:${m.id}`), r, s.now)).join('')}</div></section>`;
}

/* ----------------------------------------------------- conversion ladders & game bands */

function ladderBoardLink(e: LadderExample, r: InsightsReport, now: number): string {
  const brief = r.games[e.game_id];
  const move = moveLabel({ ply: e.ply, san: e.san || '?', color: e.color });
  const href = formatRoute({ name: 'review', gameId: e.game_id, ply: e.ply });
  const who = brief ? briefLabel(brief, e.game_id) : e.game_id;
  const when = e.started_at != null ? formatPlayed(e.started_at, now) : '';
  const evalText = `${e.eval_pawns >= 0 ? '+' : '\u2212'}${Math.abs(e.eval_pawns).toFixed(1)}`;
  const board = e.fen_after
    ? `<span class="ins-ladder-board" data-fen-after="${esc(e.fen_after)}" data-color="${e.color}" aria-hidden="true"></span>`
    : '';
  return `<a class="lad-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" data-o="${e.outcome}" aria-label="${esc(tr('insights.ladderReview', { move, evalText, who }))}">
    ${board}
    <span class="lad-ex-body">
      <span class="lad-ex-top"><i class="gchip-dot" data-o="${e.outcome}" aria-hidden="true"></i><b>${esc(move)}</b><span class="lad-eval">${esc(evalText)}</span></span>
      <span class="lad-ex-game">${esc(who)}</span>
      ${when ? `<small class="lad-ex-date">${esc(when)}</small>` : ''}
    </span>
  </a>`;
}

function ladderRungRow(rung: ConversionLadderRung, ahead: boolean, open: boolean, r: InsightsReport, now: number): string {
  const key = `${rung.pawns}`;
  const primary = ahead ? rung.win_rate : rung.save_rate;
  const primaryLabel = ahead ? tr('insights.winRate') : tr('insights.saveRate');
  const pct = rung.games > 0 ? Math.round(primary * 100) : 0;
  const examples = open ? rung.examples : [];
  return `<li class="lad-rung" data-pawns="${rung.pawns}" data-open="${open}">
    <div class="lad-rung-top">
      <div class="lad-rung-lbl"><b>${esc(ladderLabel(rung.pawns))}</b><small>${tn('count.games', rung.games)}${rung.games > 0 ? ` · ${rung.wins}W-${rung.draws}D-${rung.losses}L` : ''}</small></div>
      <div class="lad-rung-val"><b>${rung.games > 0 ? formatPercentValue(pct) : '\u2013'}</b><small>${primaryLabel}</small></div>
    </div>
    <div class="lad-track" aria-hidden="true"><i class="lad-fill" data-side="${ahead ? 'ahead' : 'behind'}" style="width:${pct}%"></i></div>
    ${rung.examples.length > 0 ? `<button class="chip-btn lad-toggle" data-action="toggle-ladder" data-key="${esc(key)}" aria-expanded="${open}">${open ? tr('insights.hideBoards') : tr('insights.ladderBoards', { length: rung.examples.length })}</button>` : ''}
    ${examples.length > 0 ? `<div class="lad-boards">${examples.map((e) => ladderBoardLink(e, r, now)).join('')}</div>` : ''}
  </li>`;
}

export function renderConversionLadder(r: InsightsReport, s: RenderState): string {
  const ladder = r.conversion_ladder;
  const hasAny = ladder != null && (ladder.ahead.some((x) => x.games > 0) || ladder.behind.some((x) => x.games > 0));
  const head = `<div class="ins-sec-head"><h2 id="insLadderH">${tr('insights.ladder')}</h2><p>${tr('insights.ladderHelp')}</p></div>`;
  if (!ladder || !hasAny) {
    return `<section class="ins-sec" aria-labelledby="insLadderH" data-section="ladders">${head}<p class="ins-empty">${tr('insights.ladderEmpty')}</p></section>`;
  }
  const aheadHtml = `<section class="ins-card" aria-label="${tr('insights.converting')}"><div class="ins-card-head"><div><h3>${tr('insights.winning')}</h3><p>${tr('insights.winningHelp')}</p></div></div><ul class="lad-list" role="list">${ladder.ahead.map((x) => ladderRungRow(x, true, s.expanded.has(`ladder:${x.pawns}`), r, s.now)).join('')}</ul></section>`;
  const behindHtml = `<section class="ins-card" aria-label="${tr('insights.saving')}"><div class="ins-card-head"><div><h3>${tr('insights.saving')}</h3><p>${tr('insights.savingHelp')}</p></div></div><ul class="lad-list" role="list">${ladder.behind.map((x) => ladderRungRow(x, false, s.expanded.has(`ladder:${x.pawns}`), r, s.now)).join('')}</ul></section>`;
  return `<section class="ins-sec" aria-labelledby="insLadderH" data-section="ladders">${head}<div class="ins-two">${aheadHtml}${behindHtml}</div></section>`;
}

function gameBandCard(b: GameQualityBand, open: boolean, r: InsightsReport, now: number): string {
  const pct = Math.round(b.share * 100);
  const shown = open ? b.example_ids : b.example_ids.slice(0, 2);
  const more = b.example_ids.length > 2;
  return `<article class="ins-card qband-card" data-band="${b.id}">
    <header class="qband-head"><h3>${esc(bandLabel(b))}</h3><span class="qband-pct"><b>${formatPercentValue(pct)}</b><small>${tn('count.games', b.games)}</small></span></header>
    <p class="qband-desc">${esc(insightsLabel('bandText', b.id, b.description))}</p>
    ${b.games > 0 ? `<div class="qband-rec">${recordBar(b.wins, b.draws, b.losses)}<small class="rec-text">${b.wins}W-${b.draws}D-${b.losses}L</small></div>` : `<p class="ins-faint">${tr('insights.bandEmpty')}</p>`}
    ${shown.length > 0 ? `<div class="qband-games">${gameChips(shown, r, now, 5)}</div>` : ''}
    ${more ? `<button class="chip-btn qband-more" data-action="toggle-band" data-key="${esc(b.id)}" aria-expanded="${open}">${open ? tr('insights.showFewer') : tr('insights.bandGames', { length: b.example_ids.length })}</button>` : ''}
  </article>`;
}

export function renderGameBands(r: InsightsReport, s: RenderState): string {
  const bands = r.game_bands ?? [];
  const head = `<div class="ins-sec-head"><h2 id="insBandsH">${tr('insights.bands')}</h2><p>${tr('insights.bandsHelp')}</p></div>`;
  if (bands.length === 0) {
    return `<section class="ins-sec" aria-labelledby="insBandsH" data-section="quality">${head}<p class="ins-empty">${tr('insights.bandsPending')}</p></section>`;
  }
  const bar = `<div class="qband-bar" role="img" aria-label="${esc(bands.map((b) => `${bandLabel(b)}: ${pctText(b.share)}`).join(', '))}">${bands
    .filter((b) => b.games > 0)
    .map((b) => `<i class="qband-seg" data-band="${b.id}" style="width:${(b.share * 100).toFixed(2)}%" title="${esc(tr('insights.bandTooltip', { label: bandLabel(b), games: b.games, value: Math.round(b.share * 100) }))}"></i>`)
    .join('')}</div>`;
  return `<section class="ins-sec" aria-labelledby="insBandsH" data-section="quality">${head}${bar}<div class="qband-grid">${bands.map((b) => gameBandCard(b, s.expanded.has(`band:${b.id}`), r, s.now)).join('')}</div></section>`;
}

/* ------------------------------------------------------------------------- page */

/** A section of the report as the sidebar lists it. */
export interface InsightsSection {
  id: string;
  label: string;
  /** A small count beside the label (findings, brilliant moves, ...). */
  count?: number;
  html: string;
}

/** The sections of the open view, in page order. Empty sections are left out. */
export function insightsSections(s: RenderState): InsightsSection[] {
  const r = s.report as InsightsReport;
  const ready = s.kind === 'ready';
  const view = s.view ?? 'overview';
  const out: InsightsSection[] = [];
  const add = (id: string, label: string, html: string, count?: number) => {
    if (html) out.push({ id, label, html, ...(count ? { count } : {}) });
  };
  const findings = () => add('findings', tr('insights.findingsInView'), renderFindings(r, s), viewClaims(r, view).length);
  const pending = () => add('pending', viewLabel(view), renderNothingAnalysed(s));
  switch (view) {
    case 'overview':
      add('priorities', tr('insights.priorities'), ready ? renderPriorities(r, s) + renderGate(r) : renderNothingAnalysed(s));
      add('better', tr('insights.gettingBetter'), renderBetter(r, s));
      add('highlights', tr('insights.worthALook'), renderHighlights(r, s));
      add('skills', tr('insights.skillProfile'), renderSkillProfile(r));
      if (ready) add('method', tr('insights.howFindingsWork'), renderMethod(r, s, `<p>${tr('insights.betterMethod')}</p>`));
      break;
    case 'openings':
      findings();
      add('openings', tr('insights.resultsByOpening'), renderOpenings(r, s));
      if (ready) add('positions', tr('insights.recurringPositions'), renderRecurringPositions(r), r.recurring_positions?.length ?? 0);
      break;
    case 'tactics':
      if (!ready) {
        pending();
        break;
      }
      findings();
      add('moves', tr('insights.movesAndErrors'), `<section class="ins-sec" aria-labelledby="insMovesH"><div class="ins-sec-head"><h2 id="insMovesH">${tr('insights.movesAndErrors')}</h2><p>${tr('insights.whereTheEvaluationIsLost')}</p></div><div class="ins-two">${renderPhases(r, s)}${renderCauses(r, s)}</div></section>`);
      add('motifs', tr('insights.motifs'), renderTacticsMotifs(r, s), r.tactics_motifs?.length ?? 0);
      add('principles', tr('summary.principles'), renderPrinciples(r, s));
      add('quality', tr('insights.quality'), renderGameBands(r, s));
      add('classifications', tr('insights.moveClassifications'), renderMoveClassifications(r, s.classLabels));
      add('brilliants', tr('insights.brilliantMoves'), renderBrilliants(r, s), r.brilliants.filter((m) => m.class === 'brilliant').length);
      break;
    case 'time':
      if (!ready) {
        pending();
        break;
      }
      findings();
      add('time', tr('summary.time'), renderTime(r, s));
      add('conversion', tr('insights.conversion'), renderConversion(r));
      add('ladders', tr('insights.ladder'), renderConversionLadder(r, s));
      break;
    case 'progress':
      add('progress', tr('insights.progress'), renderProgress(r, s));
      findings();
      add('splits', tr('insights.colourSpeedHour'), renderSplits(r, s));
      break;
  }
  return out;
}

/** The list of a long view's sections. Short views need none. */
export function renderInsightsNav(sections: InsightsSection[], current: string | null): string {
  return `<nav class="ins-nav" aria-label="${tr('insights.insightsSections')}"><span class="ins-nav-title" aria-hidden="true">${tr('insights.onThisPage')}</span>${sections
    .map(
      (sec) =>
        `<a href="#ins-s-${sec.id}" data-ins-jump="${sec.id}"${sec.id === current ? ' class="is-current" aria-current="true"' : ''}><span>${esc(sec.label)}</span>${sec.count ? `<small>${formatNumber(sec.count)}</small>` : ''}</a>`,
    )
    .join('')}</nav>`;
}

/** The whole scrolling body for a given state. */
export function renderBody(s: RenderState): string {
  if (s.kind === 'loading' || s.kind === 'error' || s.kind === 'empty-archive' || s.kind === 'no-match') return renderState(s);
  const r = s.report as InsightsReport;
  const sections = insightsSections(s);
  const current = s.section && sections.some((x) => x.id === s.section) ? s.section : (sections[0]?.id ?? null);
  const main = sections.map((sec) => `<div class="ins-anchor" id="ins-s-${sec.id}" data-ins-section="${sec.id}">${sec.html}</div>`).join('');
  const sm = r.summary;
  const span = sm.first_game_at != null && sm.last_game_at != null ? `${formatPlayed(sm.first_game_at, s.now)} – ${formatPlayed(sm.last_game_at, s.now)}. ` : '';
  const foot = `<footer class="ins-foot">${esc(span)}${tr('insights.generatedFromEverythingIsComputed', { value: esc(formatPlayed(r.generated_at, s.now)), value2: plural(r.games_considered, tr('insights.game'), tr('insights.games')), value3: r.games_unattributed > 0 ? tr('insights.withoutExactlyOneOwnerSide', { value: plural(r.games_unattributed, tr('insights.game'), tr('insights.games')) }) : '' })}</footer>`;
  const listed = (s.view ?? 'overview') !== 'overview' && sections.length > 3;
  return `${renderRefreshError(s)}<div class="ins-layout"${listed ? '' : ' data-plain'}>${listed ? renderInsightsNav(sections, current) : ''}<div class="ins-main">${main}${foot}</div></div>`;
}
