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
  claimCounts,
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
import { formatPlayed, speedLabel } from '../logic/library';
import { moveLabel } from '../logic/insights';
import { formatRoute } from '../logic/router';
import { classLabel } from './format';
import { drawSkillRadar, intervalBar, speedColor } from './insightsCharts';
import { escapeHtml as esc, classBadge, icons } from './icons';
import { formatDecimal, formatNumber, formatPercent, t, tn } from '../i18n';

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
  kind: InsightsViewKind;
  error: string | null;
  refreshing: boolean;
  filters: InsightsFilters;
  openingSort: OpeningSort;
  openingFilter?: OpeningFilter;
  claimFilter: ClaimFilter;
  expanded: ReadonlySet<string>;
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

const fmt1 = (n: number): string => n.toFixed(1);
const pctText = (x: number): string => `${Math.round(x * 100)}%`;
const plural = (n: number, one: string, many: string): string => `${formatNumber(n)} ${n === 1 ? one : many}`;

/* ------------------------------------------------------------------ header bits */

const SPEED_OPTIONS: [string, string][] = [
  ['', 'Any speed'],
  ['bullet', 'Bullet'],
  ['blitz', 'Blitz'],
  ['rapid', 'Rapid'],
  ['classical', 'Classical'],
  ['daily', 'Daily'],
];
const COLOUR_OPTIONS: [string, string][] = [
  ['', 'Either colour'],
  ['w', 'As White'],
  ['b', 'As Black'],
];

function select(key: string, label: string, options: [string, string][], value: string): string {
  return `<label class="sel"><span class="sr-only">${label}</span><select data-ins-filter="${key}" aria-label="${label}">${options
    .map(([v, l]) => `<option value="${v}"${v === value ? ' selected' : ''}>${esc(l)}</option>`)
    .join('')}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`;
}

export function renderFilters(f: InsightsFilters): string {
  return [
    select('speed', 'Speed', SPEED_OPTIONS, f.speed),
    select('colour', 'Colour', COLOUR_OPTIONS, f.colour),
    select('period', 'Period', [
      ...PERIODS.map((p) => [p.key, p.label] as [string, string]),
      ...calendarPeriods(new Date()).map(key => [key, periodLabel(key)] as [string, string]),
    ], f.period),
  ].join('');
}

const accuracyMethodLabel = (method: AccuracyMethod): string => (method === 'lichess' ? 'Lichess formula' : 'chess.com-style estimate');

export function renderAccuracyMethod(method: AccuracyMethod, saving = false): string {
  const button = (value: AccuracyMethod, label: string, title = ''): string =>
    `<button data-action="accuracy-method" data-method="${value}" aria-pressed="${method === value}"${saving ? ' disabled' : ''}${title ? ` title="${esc(title)}"` : ''}>${label}</button>`;
  return `<span class="ins-accuracy-label">Accuracy</span><div class="seg seg-sm" role="group" aria-label="Insights accuracy method">${button('lichess', 'Lichess')}${button('chess_com_style', 'chess.com-style', 'Expected-points approximation; chess.com does not publish its formula')}</div><span class="sr-only">Showing ${accuracyMethodLabel(method)}</span>`;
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
    action = `<span class="ins-run" role="status">Analysing ${formatNumber(done)} of ${formatNumber(a.total)}</span><button class="chip-btn" data-action="stop-analyse">Stop</button>`;
  } else if (r.unanalysed_ids.length > 0 && s.kind !== 'nothing-analysed') {
    // With nothing analysed the hero card below carries the one button.
    const why = s.engineReady ? '' : ' title="No chess engine found yet; the games queue until one is available"';
    action = `<button class="chip-btn" data-primary data-action="analyse-rest"${why}>${icons.cpu(14)}<span>Analyse ${formatNumber(r.unanalysed_ids.length)} more</span></button>`;
  }
  const partial = r.games_partial > 0 ? ` <span class="ins-faint">${plural(r.games_partial, 'game has only a fast pass', 'games have only a fast pass')}</span>` : '';
  const depths = r.analysis_depths?.length
    ? `<ul class="ins-depths" aria-label="Stored analysis depths">${r.analysis_depths.map(({ depth, games }) => `<li>${depth > 0 ? `Depth ${depth}` : 'Unknown depth'} <b>${formatNumber(games)}</b></li>`).join('')}</ul>` : '';
  return `<div class="ins-analysed"><div class="ins-an-text"><b>${formatNumber(share.analysed)}</b> of <b>${formatNumber(share.total)}</b> games analysed${partial}${depths}</div><div class="ins-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${share.percent}" aria-label="Games analysed"><i style="width:${share.percent}%"></i></div><div class="ins-an-action">${action}</div></div>`;
}

/* ----------------------------------------------------------------------- states */

export function renderState(s: RenderState): string {
  switch (s.kind) {
    case 'loading':
      return `<div class="ins-state" role="status" aria-live="polite"><div class="ins-skel" aria-hidden="true"><i></i><i></i><i></i></div><p class="ins-state-title">Reading your archive</p><p class="ins-state-body">Counting games, openings and clock use.</p></div>`;
    case 'error':
      return `<div class="ins-state" role="alert"><span class="ins-state-icon is-warn">${icons.warn(26)}</span><p class="ins-state-title">Insights could not be computed</p><p class="ins-state-body">${esc(s.error ?? 'Unknown error')}</p><div class="btn-row"><button class="btn-primary" data-action="reload">Try again</button></div></div>`;
    case 'empty-archive':
      return `<div class="ins-state"><span class="ins-state-icon">${icons.importIcon(26)}</span><p class="ins-state-title">No games to learn from yet</p><p class="ins-state-body">Insights are built from your own games. Import your chess.com or Lichess history, or a PGN file, and OpenPly will show where you win and lose points.</p><div class="btn-row"><button class="btn-primary" data-action="go-import">Import games</button></div></div>`;
    case 'no-match':
      return `<div class="ins-state"><span class="ins-state-icon">${icons.filter(26)}</span><p class="ins-state-title">No games match these filters</p><p class="ins-state-body">${s.report ? `${plural(s.report.archive_total, 'game is', 'games are')} in the archive, none with this speed, colour and period.` : ''}</p><div class="btn-row"><button class="chip-btn" data-action="reset-filters">Clear filters</button></div></div>`;
    case 'nothing-analysed':
      return '';
    case 'ready':
      return '';
  }
}

/** Shown above the content when games exist but none has been analysed. */
export function renderNothingAnalysed(s: RenderState): string {
  const r = s.report;
  if (!r) return '';
  const missing = r.unanalysed_ids.length;
  const engine = s.engineReady
    ? 'The engine is ready.'
    : 'No chess engine is set up yet; the games wait in the queue until one is. You can choose one in Settings.';
  return `<section class="ins-card ins-hero" aria-labelledby="insNothing"><span class="ins-state-icon">${icons.cpu(26)}</span><div><h2 id="insNothing">Your games are not analysed yet</h2><p>${plural(r.games_considered, 'game is', 'games are')} here, and Insights is mostly about moves: where the evaluation fell, under what clock and why. Results by opening and colour work now; the rest needs the engine to go through your games once. ${esc(engine)}</p><div class="btn-row"><button class="btn-primary" data-action="analyse-rest">Analyse ${formatNumber(missing)} ${missing === 1 ? 'game' : 'games'}</button></div></div></section>`;
}

/** Shown when some games are analysed but not enough for a claim to be established. */
export function renderGate(r: InsightsReport, analyseBtn: boolean): string {
  const need = gamesUntilGate(r);
  if (need <= 0) return '';
  const missing = r.games_considered - r.games_analysed;
  const can = analyseBtn && missing > 0;
  return `<div class="ins-gate" role="note"><span class="ins-gate-icon">${icons.info(18)}</span><p><b>${plural(r.games_analysed, 'game', 'games')} analysed.</b> A finding needs at least ${r.min_established_n} observations in ${r.min_established_n} games before OpenPly calls it established, so ${plural(need, 'more game', 'more games')} ${need === 1 ? 'is' : 'are'} needed. Smaller samples are shown as emerging, with how many more they need.${can ? '' : ''}</p></div>`;
}

/* ------------------------------------------------------------------ game chips */

const OUTCOME_CLASS: Record<string, string> = { win: 'win', loss: 'loss', draw: 'draw' };

export function gameChip(id: string, brief: GameBrief | undefined, now: number): string {
  const href = formatRoute({ name: 'review', gameId: id });
  const o = brief?.outcome ? OUTCOME_CLASS[brief.outcome] : 'unknown';
  const when = brief?.started_at != null ? formatPlayed(brief.started_at, now) : '';
  const meta = [when, brief?.speed ? speedLabel(brief.speed) : '', brief?.accuracy != null ? `${fmt1(brief.accuracy)}%` : '']
    .filter(Boolean)
    .join(' \u00b7 ');
  const label = briefLabel(brief, id);
  return `<a class="gchip" href="${esc(href)}" data-game="${esc(id)}" aria-label="Open in Review: ${esc(label)}${meta ? `, ${esc(meta)}` : ''}"><i class="gchip-dot" data-o="${o}" aria-hidden="true"></i><span class="gchip-main"><span class="gchip-name">${esc(label)}</span>${meta ? `<small>${esc(meta)}</small>` : ''}</span><span class="gchip-go" aria-hidden="true">${icons.chevronRight(14)}</span></a>`;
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
  const bits = [formatN(c), interval, c.q_value != null ? `q = ${c.q_value < 0.001 ? '<0.001' : c.q_value.toFixed(3)}` : null].filter(Boolean);
  return bits.join(' \u00b7 ');
}

function focusCard(f: FocusItem, claim: Claim | undefined, r: InsightsReport, now: number): string {
  const impact = formatImpact(f.rating_points);
  const emerging = claim?.status === 'emerging';
  return `<article class="ins-focus" data-rank="${f.rank}" data-status="${claim?.status ?? ''}">
    <header class="ins-focus-head"><span class="ins-rank" aria-hidden="true">${f.rank}</span><div class="ins-focus-title"><h3>${esc(f.headline)}</h3><div class="ins-tags">${impact ? `<span class="ins-impact" title="A rough estimate: the expected score this gap costs per game, converted with the Elo curve">${esc(impact)}</span>` : ''}${emerging ? `<span class="ins-status" data-status="emerging" title="${esc(STATUS_HINT.emerging)}">Emerging</span>` : ''}</div></div></header>
    <p class="ins-focus-why">${esc(f.reason)}</p>
    ${f.action ? `<div class="ins-do"><b>What to do</b><p>${esc(f.action)}</p></div>` : ''}
    ${claim ? `<div class="ins-evidence">${claim.baseline != null || claim.basis === 'tested' ? intervalBar(claim.effect, claim.ci_low, claim.ci_high) : ''}<span>${esc(evidenceLine(claim))}</span></div>` : ''}
    <div class="ins-focus-games"><span class="ins-label">Example games</span>${gameChips(f.example_ids, r, now, 3)}</div>
    <button class="chip-btn ins-focus-more" data-action="goto-claim" data-id="${esc(f.claim_id)}">See all ${claim ? formatNumber(claim.game_ids.length) : ''} games behind it</button>
    ${claim?.kind === 'weakness' ? `<button class="chip-btn" data-action="train-claim" data-id="${esc(claim.id)}">Train this</button>` : ''}
  </article>`;
}

export function renderFocus(r: InsightsReport, s: RenderState): string {
  const byId = new Map(r.claims.map((c) => [c.id, c] as const));
  let body: string;
  if (r.focus.length === 0) {
    const need = gamesUntilGate(r);
    body = `<p class="ins-empty">${
      r.games_analysed === 0
        ? 'Nothing to rank yet. The list appears once games are analysed.'
        : need > 0
          ? `Nothing stands out yet. With ${plural(r.games_analysed, 'analysed game', 'analysed games')}, ${need} more would let a pattern be established.`
          : 'Nothing stands out in these games. That is a result: no opening, phase, clock habit or error type is costing you points beyond what chance explains.'
    }</p>`;
  } else {
    body = `<div class="ins-focus-grid">${r.focus.map((f) => focusCard(f, byId.get(f.claim_id), r, s.now)).join('')}</div>`;
  }
  return `<section class="ins-sec" aria-labelledby="insFocusH"><div class="ins-sec-head"><h2 id="insFocusH">Focus next</h2><p>Weaknesses ranked by the rating they are likely costing you. Open the example games, then fix one at a time.</p></div>${body}</section>`;
}

/* ------------------------------------------------------------------- principles */

function principleExample(e: PrincipleInsight['examples'][number], r: InsightsReport, now: number): string {
  const brief = r.games[e.game_id];
  const color = brief?.color ?? (e.ply % 2 === 1 ? 'w' : 'b');
  const label = moveLabel({ ply: e.ply, san: e.san, color });
  const href = formatRoute({ name: 'review', gameId: e.game_id, ply: e.ply });
  const when = brief?.started_at != null ? formatPlayed(brief.started_at, now) : e.started_at != null ? formatPlayed(e.started_at, now) : '';
  const game = [brief ? briefLabel(brief, e.game_id) : '', when].filter(Boolean).join(' \u00b7 ');
  return `<a class="prx-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" aria-label="${esc(`Open ${label} in Review: ${e.title}`)}">
    <span class="prx-ex-top"><b class="prx-ex-move">${esc(label)}</b><span class="prx-ex-title">${esc(e.title)}</span></span>
    <span class="prx-ex-why">${esc(e.explanation)}</span>
    ${game ? `<span class="prx-ex-game">${esc(game)}</span>` : ''}
  </a>`;
}

function principleHalves(p: PrincipleInsight): string {
  if (!hasHalves(p)) return '';
  const half = (title: string, rate: number | null, n: number): string =>
    `<div class="prx-half"><span>${title}</span><b>${formatRate(rate)}</b><small>${plural(n, 'checked move', 'checked moves')}</small></div>`;
  const note =
    p.trend == null
      ? `<p class="prx-note">A trend needs at least ${PRINCIPLE_MIN_HALF} checked moves in each half, so none is shown yet.</p>`
      : '';
  return `<div class="prx-halves" role="group" aria-label="Newer and older games">${half('Newer games', p.recent_rate, p.recent_observations)}${half('Older games', p.previous_rate, p.previous_observations)}</div>${note}`;
}

function principleCard(p: PrincipleInsight, r: InsightsReport, now: number): string {
  const min = r.min_established_n;
  const empty = p.observations === 0;
  const need = principleNeeds(p, min);
  const kind = p.kind !== 'observation' ? `<span class="ins-kind" data-kind="${p.kind}">${kindLabel(p.kind)}</span>` : '';
  const status = empty ? '' : `<span class="ins-status" data-status="${p.status}" title="${esc(PRINCIPLE_STATUS_HINT[p.status])}">${STATUS_LABEL[p.status]}</span>`;
  const trend = p.trend ? `<span class="ins-trend" data-trend="${p.trend}" title="Newer half of your games against the older half">${TREND_LABEL[p.trend]}</span>` : '';
  const rate = empty
    ? `<div class="prx-rate is-none"><b>\u2013</b><span>No checked moves yet</span></div>`
    : `<div class="prx-rate"><b>${formatRate(p.violation_rate)}</b><span>${formatNumber(p.violations)} of ${plural(p.observations, 'checked move', 'checked moves')} broke it</span></div>`;
  const sample = empty
    ? `<div class="prx-sample"><small>This rule has not applied in your analysed games yet.</small></div>`
    : `<div class="prx-sample"><span><b>Sample</b> ${plural(p.observations, 'checked move', 'checked moves')} in ${plural(p.games, 'game', 'games')}${p.violations > 0 ? `; broken in ${plural(p.games_with_violations, 'game', 'games')}` : ''}</span>${need > 0 ? `<div class="prx-meter" role="progressbar" aria-valuemin="0" aria-valuemax="${min}" aria-valuenow="${Math.min(min, p.observations)}" aria-label="Checked moves, ${min} needed"><i style="width:${Math.round(principleProgress(p, min) * 100)}%"></i></div><small>${plural(need, 'more checked move', 'more checked moves')} needed before this can count as a pattern.</small>` : ''}</div>`;
  const examples =
    p.examples.length > 0
      ? `<div class="prx-examples"><span class="ins-label">Examples from your games</span>${p.examples.map((e) => principleExample(e, r, now)).join('')}</div>`
      : p.violations === 0 && !empty
        ? `<p class="prx-note">No move broke this rule in these games.</p>`
        : '';
  return `<article class="prx" data-principle="${p.id}" data-kind="${p.kind}" data-status="${p.status}" data-empty="${empty}">
    <header><div class="prx-top"><h3>${esc(p.label)}</h3><div class="ins-tags">${kind}${status}${trend}</div></div><p class="prx-rule">${esc(p.rule)}</p></header>
    <div class="prx-stat">${rate}</div>
    ${sample}
    ${principleHalves(p)}
    ${examples}
  </article>`;
}

/** The eight principles over the owner's analysed games: counts, samples, halves, real examples. */
export function renderPrinciples(r: InsightsReport, s: RenderState): string {
  const head = `<div class="ins-sec-head"><h2 id="insPrH">Principles</h2><p>Eight practical rules, checked on your own moves in ${plural(r.games_analysed, 'analysed game', 'analysed games')}. Each card counts the moves where a rule applied and how often you broke it, with real examples to open. A move only counts as broken when the engine graded it an inaccuracy or worse and the board shows the pattern.</p></div>`;
  if (r.principles.length === 0) {
    const text =
      r.games_analysed === 0
        ? 'Principles appear once games are analysed. Each analysed game adds the moves where a rule applied.'
        : 'No principle data in the analysed games yet. Analysing a game again refreshes it.';
    return `<section class="ins-sec" aria-labelledby="insPrH" data-section="principles">${head}<p class="ins-empty">${esc(text)}</p></section>`;
  }
  const phases = [
    ['opening', 'Opening', 'The first eight moves: development, the centre and the king.'],
    ['middlegame', 'Middlegame', 'The rest of the game: piece play, trades, rooks and pawns.'],
  ] as const;
  const groups = phases
    .map(([phase, title, sub]) => {
      const rows = principlesOfPhase(r.principles, phase);
      if (rows.length === 0) return '';
      return `<div class="ins-pr-group" data-phase="${phase}"><h3 class="ins-pr-group-h">${title}<small>${sub}</small></h3><div class="ins-pr-grid">${rows.map((p) => principleCard(p, r, s.now)).join('')}</div></div>`;
    })
    .join('');
  const foot = `<p class="ins-pr-foot">These are counts of your own moves, not a comparison with other players. A rule is called a weakness when at least ${Math.round(PRINCIPLE_WEAKNESS_RATE * 100)}% of 20 or more checked moves broke it, and a strength at ${Math.round(PRINCIPLE_STRENGTH_RATE * 100)}% or less. Newer and older games are the two halves of the games where the rule applied.</p>`;
  return `<section class="ins-sec" aria-labelledby="insPrH" data-section="principles">${head}${groups}${foot}</section>`;
}

/* --------------------------------------------------------------------- progress */

function tabs(series: Series[], active: string, action: string): string {
  if (series.length < 2) return '';
  return `<div class="ins-tabs" role="tablist">${series
    .map(
      (sr) =>
        `<button role="tab" class="ins-tab" data-action="${action}" data-speed="${esc(sr.speed)}" aria-selected="${sr.speed === active}"><i style="background:${speedColor(sr.speed)}"></i>${esc(speedLabel(sr.speed) || sr.speed)}<small>${sr.points.length}</small></button>`,
    )
    .join('')}</div>`;
}

function chartCard(id: string, title: string, sub: string, series: Series[], active: string, tabAction: string, emptyText: string): string {
  const has = series.some((x) => x.points.length >= 3);
  return `<section class="ins-card ins-chart-card" aria-labelledby="${id}H"><div class="ins-card-head"><div><h3 id="${id}H">${title}</h3><p>${sub}</p></div>${tabs(series, active, tabAction)}</div>${
    has
      ? `<div class="ins-chart" data-chart="${id}"><div class="ins-chart-host"></div><button type="button" class="ins-tip" hidden aria-label="Open this game in Review"></button></div><div class="ins-legend"><span><i class="lg-dot"></i>one game</span><span><i class="lg-line"></i>average of the last 15</span><span class="ins-chart-hint">Hover to inspect · click to pin</span></div>`
      : `<p class="ins-empty">${emptyText}</p>`
  }</section>`;
}

export function renderProgress(r: InsightsReport, s: RenderState): string {
  const summary = r.summary;
  let delta = '';
  if (summary.recent_accuracy != null && summary.previous_accuracy != null) {
    const d = summary.recent_accuracy - summary.previous_accuracy;
    delta = ` Your last 20 analysed games average ${fmt1(summary.recent_accuracy)}%, ${Math.abs(d) < 0.05 ? 'level with' : d > 0 ? `${fmt1(d)} points above` : `${fmt1(-d)} points below`} the 20 before.`;
  }
  return `<section class="ins-sec" aria-labelledby="insProgH"><div class="ins-sec-head"><h2 id="insProgH">Progress</h2><p>How your accuracy and rating move over time, per time control.${delta}</p></div><div class="ins-two">${chartCard(
    'accuracy',
    'Accuracy',
    `Per analysed game, with a running average. ${accuracyMethodLabel(s.accuracyMethod)}.`,
    r.trends.accuracy,
    s.speedTab,
    'accuracy-tab',
    'An accuracy trend needs at least 3 analysed games with dates in one time control.',
  )}${chartCard(
    'rating',
    'Rating',
    'Your rating at the start of each game, from the platform.',
    r.trends.rating,
    s.ratingTab,
    'rating-tab',
    'A rating line needs at least 3 dated games with ratings in one time control.',
  )}</div></section>`;
}

/* --------------------------------------------------------------------- openings */

function recordBar(w: number, d: number, l: number): string {
  const n = Math.max(1, w + d + l);
  const p = (x: number): string => ((x / n) * 100).toFixed(1);
  return `<span class="rec" role="img" aria-label="${w} wins, ${d} draws, ${l} losses"><i class="rec-w" style="width:${p(w)}%"></i><i class="rec-d" style="width:${p(d)}%"></i><i class="rec-l" style="width:${p(l)}%"></i></span>`;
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
    const context = t('openings.compare', { score: formatPercent(comparison.score, 1), games: tn('count.games', comparison.games) });
    benchmark = `<p class="ins-benchmark">${esc(context)} ${t('openings.gap')}: <b>${gap > 0 ? '+' : ''}${formatDecimal(gap, 1)}</b></p>`;
  }
  const variationDetails = open && variations.length > 0 ? `<div class="ins-variations"><span class="ins-label">Variations</span>${variations.map((v) => `<div class="ins-variation" data-variation="${esc(v.variation ?? '')}"><div class="ins-variation-stats"><span class="oc-name">${esc(v.variation ?? v.name)}</span>${v.eco ? `<small class="oc-eco">${esc(v.eco)}</small>` : ''}<b>${v.games} ${v.games === 1 ? 'game' : 'games'}</b><span class="rec-text">${v.wins}-${v.draws}-${v.losses}</span><span class="sc"><b>${pctText(v.score)}</b>${scoreBar(v.score, v.score_low, v.score_high)}</span></div><div class="ins-chips">${gameChips(v.example_ids, r, now, 3)}<button class="chip-btn" data-action="train-opening" data-key="${esc(`${v.color}:${v.name}`)}">Train this</button></div></div>`).join('')}</div>` : '';
  const examples = open ? `<tr class="ins-row-more"><td colspan="5">${benchmark}${variationDetails}<div class="ins-games"><span class="ins-label">Games in this opening, worst results first</span><div class="ins-chips">${gameChips(o.example_ids, r, now, 5)}</div></div></td></tr>` : '';
  const acc = o.opening_accuracy != null ? `${fmt1(o.opening_accuracy)}%` : '\u2013';
  return `<tr class="ins-row" data-key="${esc(key)}" data-open="${open}"><th scope="row"><button class="ins-row-btn" data-action="toggle-opening" data-key="${esc(key)}" aria-expanded="${open}"><span class="oc-dot" data-c="${o.color}" title="${o.color === 'w' ? 'As White' : 'As Black'}"></span><span class="oc-name">${esc(o.name)}${match ? `<small class="ins-match">${esc(match.variation ?? match.name)} ${esc(match.eco ?? '')}</small>` : ''}</span>${o.eco ? `<small class="oc-eco">${esc(o.eco)}</small>` : ''}</button></th><td class="num" data-l="Games">${o.games}</td><td data-l="Record">${recordBar(o.wins, o.draws, o.losses)}<small class="rec-text">${o.wins}-${o.draws}-${o.losses}</small></td><td data-l="Score"><span class="sc"><b>${pctText(o.score)}</b>${scoreBar(o.score, o.score_low, o.score_high)}</span></td><td class="num" data-l="Opening accuracy">${acc}<small class="ins-faint"> ${o.analysed > 0 ? `n=${o.analysed}` : ''}</small> <button class="chip-btn" data-action="train-opening" data-key="${esc(key)}">Train this</button></td></tr>${examples}`;
}

export function renderOpeningResults(r: InsightsReport, s: RenderState): string {
  const { results, total } = openingResults(r.trends.openings, s.openingSort, s.filters.colour, s.openingFilter);
  const th = (key: string, label: string, align = ''): string => {
    const on = s.openingSort.key === key;
    return `<th scope="col" class="${align}" aria-sort="${on ? (s.openingSort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}"><button class="ins-sort" data-action="sort-openings" data-key="${key}">${label}<span class="ins-sort-ind" aria-hidden="true">${on ? (s.openingSort.dir === 'asc' ? icons.chevronUp(12) : icons.chevronDown(12)) : ''}</span></button></th>`;
  };
  let body: string;
  if (results.length === 0) {
    body = `<p class="ins-empty">${total ? t('openings.none') : 'No named opening positions were found in these games.'}</p>`;
  } else {
    body = `<div class="ins-table-wrap"><table class="ins-table"><thead><tr>${th('name', 'Opening')}${th('games', 'Games', 'num')}<th scope="col">Record</th>${th('score', 'Score')}${th('accuracy', 'Opening accuracy', 'num')}</tr></thead><tbody>${results
      .map((result) => {
        const key = `${result.row.color}:${result.row.name}`;
        return openingRow(result, key, s.expanded.has(`op:${key}`), r, s.now);
      })
      .join('')}</tbody></table></div>`;
  }
  return `<div class="ins-opening-count" role="status">${t('openings.count', { shown: results.length, total })}</div>${body}`;
}

export function renderOpenings(r: InsightsReport, s: RenderState): string {
  const { query, minimum } = s.openingFilter ?? ALL_OPENINGS;
  const options = [1, 5, 10, 20, 50].map((n) =>
    `<option value="${n}"${n === minimum ? ' selected' : ''}>${n === 1 ? t('openings.any') : t('openings.atLeast', { count: n })}</option>`).join('');
  return `<section class="ins-sec" aria-labelledby="insOpenH">
    <div class="ins-sec-head"><h2 id="insOpenH">Results by opening</h2><p>${t('openings.help')}</p></div>
    <div class="ins-card ins-card-flush">
      <div class="ins-opening-tools">
        <input type="search" id="insOpeningSearch" aria-label="${esc(t('openings.search'))}" placeholder="${esc(t('openings.search'))}" value="${esc(query)}">
        <label class="sel"><select id="insOpeningMin" aria-label="${esc(t('openings.minimum'))}">${options}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>
        <button class="chip-btn" data-action="reset-openings">${t('openings.clear')}</button>
      </div>
      <div id="insOpeningResults">${renderOpeningResults(r, s)}</div>
    </div>
  </section>`;
}

/* ----------------------------------------------------------- phases and errors */

const PHASE_LABEL: Record<string, string> = { opening: 'Opening', middlegame: 'Middlegame', endgame: 'Endgame' };

function phaseRow(p: PhaseRow, mean: number | null): string {
  if (p.accuracy == null) {
    return `<li class="ph-row"><span class="ph-name">${PHASE_LABEL[p.phase]}</span><span class="ins-faint">not enough analysed games</span></li>`;
  }
  const pos = (v: number): number => Math.max(0, Math.min(100, ((v - 50) / 50) * 100));
  const range = p.acc_low != null && p.acc_high != null ? `<i class="ph-ci" style="left:${pos(p.acc_low).toFixed(1)}%;width:${Math.max(1, pos(p.acc_high) - pos(p.acc_low)).toFixed(1)}%"></i>` : '';
  const mark = mean != null ? `<i class="ph-mean" style="left:${pos(mean).toFixed(1)}%" title="Your average ${fmt1(mean)}%"></i>` : '';
  return `<li class="ph-row"><span class="ph-name">${PHASE_LABEL[p.phase]}</span><span class="ph-track" aria-hidden="true"><i class="ph-fill" style="width:${pos(p.accuracy).toFixed(1)}%"></i>${range}${mark}</span><span class="ph-val"><b>${fmt1(p.accuracy)}%</b><small>${p.games} games${p.errors_per_100 != null ? ` \u00b7 ${fmt1(p.errors_per_100)} errors per 100 moves` : ''}</small></span></li>`;
}

export function renderPhases(r: InsightsReport, method: AccuracyMethod = 'lichess'): string {
  const mean = r.summary.mean_accuracy;
  const rows = r.trends.phases;
  const any = rows.some((p) => p.accuracy != null);
  return `<section class="ins-card" aria-labelledby="insPhaseH"><div class="ins-card-head"><div><h3 id="insPhaseH">Accuracy by phase</h3><p>${accuracyMethodLabel(method)}. Mean accuracy of your moves in each phase; the marker is your average over whole games. The bar scale starts at 50%.</p></div></div>${any ? `<ul class="ph-list">${rows.map((p) => phaseRow(p, mean)).join('')}</ul>` : '<p class="ins-empty">Needs analysed games.</p>'}</section>`;
}

export function renderCauses(r: InsightsReport): string {
  const rows = r.trends.causes;
  const total = rows.reduce((a, c) => a + c.count, 0);
  const body =
    rows.length === 0
      ? '<p class="ins-empty">No blunders with a recorded cause in these games.</p>'
      : `<ul class="cause-list">${rows
          .map(
            (c) =>
              `<li><span class="cause-name">${esc(c.label)}</span><span class="cause-track" aria-hidden="true"><i style="width:${(c.share * 100).toFixed(1)}%"></i></span><span class="cause-val"><b>${pctText(c.share)}</b><small>${c.count}</small></span></li>`,
          )
          .join('')}</ul><p class="ins-note">${plural(total, 'blunder', 'blunders')} with a cause, from your analysed games.</p>`;
  return `<section class="ins-card" aria-labelledby="insCauseH"><div class="ins-card-head"><div><h3 id="insCauseH">Why the blunders happen</h3><p>The cause the grader tagged on each blunder.</p></div></div>${body}</section>`;
}

function pressureCol(p: PressureRow, max: number): string {
  const h = (v: number): string => `${Math.min(100, (v / max) * 100).toFixed(1)}%`;
  return `<li class="pr-col" data-p="${p.pressure}"><span class="pr-plot" aria-hidden="true"><i class="pr-bar" style="height:${h(p.error_rate)}"></i><i class="pr-ci" style="bottom:${h(p.error_low)};height:${Math.max(2, ((p.error_high - p.error_low) / max) * 100).toFixed(1)}%"></i></span><b>${pctText(p.error_rate)}</b><span class="pr-label">${esc(p.label)}</span><small>${formatNumber(p.moves)} moves</small></li>`;
}

export function renderPressure(r: InsightsReport): string {
  const rows = r.trends.pressure;
  const max = Math.max(0.05, ...rows.map((p) => p.error_high));
  const body =
    rows.length === 0
      ? '<p class="ins-empty">Needs analysed games that have clock times.</p>'
      : `<ol class="pr-list" aria-label="Error rate by clock pressure">${rows.map((p) => pressureCol(p, max)).join('')}</ol><p class="ins-note">Share of decision moves that were a mistake, miss or blunder. The thin bar is the 95% interval.</p>`;
  return `<section class="ins-card" aria-labelledby="insPressH"><div class="ins-card-head"><div><h3 id="insPressH">Errors against the clock</h3><p>Do you play worse when time runs down?</p></div></div>${body}</section>`;
}

/* ------------------------------------------------------------------------ time */

function tile(label: string, value: string, sub: string, tone = ''): string {
  return `<div class="ins-tile"${tone ? ` data-tone="${tone}"` : ''}><span class="ins-tile-label">${label}</span><b>${value}</b><small>${sub}</small></div>`;
}

export function renderTime(r: InsightsReport): string {
  const t = r.trends.time;
  const c = r.trends.conversion;
  const tiles: string[] = [];
  if (t.games_with_clock > 0) {
    for (const row of t.median_think_by_phase) {
      tiles.push(tile(`${PHASE_LABEL[row.phase]} think time`, `${row.median_seconds < 10 ? row.median_seconds.toFixed(1) : Math.round(row.median_seconds)} s`, `median per move, ${formatNumber(row.moves)} moves`));
    }
    if (t.book_time_share != null) tiles.push(tile('Clock on book moves', pctText(t.book_time_share), `of the time you used, in ${t.games_with_clock} games`));
    tiles.push(tile('Scrambles', String(t.scramble_games), `games with 3+ moves in the last seconds`));
  }
  if (t.losses > 0) {
    tiles.push(tile('Lost on time', `${t.losses_on_time} of ${t.losses}`, t.flagged_from_equal > 0 ? `${t.flagged_from_equal} when the position was at least equal` : 'losses ended on the clock', t.losses_on_time > 0 && t.losses_on_time / t.losses >= 0.2 ? 'warn' : ''));
  }
  const timeBody = tiles.length === 0 ? '<p class="ins-empty">Clock times are not stored for these games, or none has been analysed.</p>' : `<div class="ins-tiles">${tiles.join('')}</div>`;

  const conv: string[] = [];
  const pointText = (v: number): string => (Number.isInteger(v) ? String(v) : v.toFixed(1));
  const pct1 = (v: number): string => `${(v * 100).toFixed(1)}%`;
  const comparison = (label: string, games: number, actual: number, expected: number | null, verb: string): string => {
    const value = `${pointText(actual)} / ${games} points`;
    if (expected == null) return tile(label, value, `${verb} ${pct1(actual / games)}`);
    const delta = actual - expected;
    const deltaText = `${delta > 0 ? '+' : ''}${delta.toFixed(1)} points`;
    return tile(label, value, `${verb} ${pct1(actual / games)} · engine curve expects ${pointText(expected)} / ${games} (${pct1(expected / games)}) · ${deltaText}`);
  };
  if (c.winning_games > 0) {
    conv.push(comparison(`From winning positions (${c.winning_games} games)`, c.winning_games, c.winning_score, c.winning_expected_points, 'You scored'));
  }
  if (c.losing_games > 0) {
    conv.push(comparison(`From losing positions (${c.losing_games} games)`, c.losing_games, c.losing_saved_points, c.losing_expected_points, 'You saved'));
  }
  const convBody = conv.length === 0 ? '<p class="ins-empty">No game reached a clearly winning or losing position for two moves in a row yet.</p>' : `<div class="ins-tiles">${conv.join('')}</div>`;
  return `<section class="ins-sec" aria-labelledby="insTimeH"><div class="ins-sec-head"><h2 id="insTimeH">Time and conversion</h2><p>How you spend the clock, and what you do with winning and losing positions.</p></div><div class="ins-two"><section class="ins-card" aria-label="Time"><div class="ins-card-head"><div><h3>Clock</h3><p>Think times and time trouble.</p></div></div>${timeBody}</section><section class="ins-card" aria-label="Conversion"><div class="ins-card-head"><div><h3>Conversion</h3><p>Winning means 75% or more expected points for two of your moves in a row; losing is 25% or less.</p></div></div>${convBody}</section></div></section>`;
}

export function renderRecurringPositions(r: InsightsReport): string {
  if (!r.recurring_positions) return '';
  const rows = r.recurring_positions.map((position) => {
    const color = position.fen.split(' ')[1] === 'b' ? 'b' : 'w';
    const choices = position.choices.map((choice) => {
      const examples = choice.examples.map((example) => {
        const href = formatRoute({ name: 'review', gameId: example.game_id, ply: example.ply });
        return `<a href="${esc(href)}" data-game="${esc(example.game_id)}" data-ply="${example.ply}">${esc(example.opponent)} · ply ${example.ply}</a>`;
      }).join('');
      return `<tr><th scope="row">${esc(choice.san || choice.uci)}</th><td>${choice.games}</td><td>${(choice.mean_ep_loss * 100).toFixed(1)} pp</td><td><div class="ins-position-links">${examples}</div></td></tr>`;
    }).join('');
    return `<article class="ins-card ins-recurring">
      <div><span class="ins-recurring-board" aria-hidden="true" data-fen-after="${esc(position.fen)}" data-color="${color}"></span>
        <p>${plural(position.games, 'game', 'games')} · ${color === 'b' ? 'Black' : 'White'} to move</p><button class="chip-btn" data-action="train-position" data-fen="${esc(position.fen)}">Train this</button></div>
      <div class="ins-recurring-table"><table aria-label="Moves from this position"><thead><tr><th>Move</th><th>Games</th><th>Mean loss</th><th>Review examples</th></tr></thead><tbody>${choices}</tbody></table></div>
    </article>`;
  }).join('');
  return `<section class="ins-sec" aria-labelledby="insRecurringH"><div class="ins-sec-head">
    <h2 id="insRecurringH">Recurring positions</h2><p>Compare choices you made from the same position in different analysed games. Mean loss is in expected score percentage points.</p>
    </div><div class="ins-recurring-list">${rows || '<p class="ins-empty">No positions with different choices in your analysed games match these filters.</p>'}</div></section>`;
}

/* ------------------------------------------------------------------------ Brilliant moves */

function brilliantCard(m: BrilliantMove, r: InsightsReport, now: number): string {
  const brief = r.games[m.game_id];
  const label = moveLabel({ ply: m.ply, san: m.san, color: m.color });
  const href = formatRoute({ name: 'review', gameId: m.game_id, ply: m.ply });
  const game = briefLabel(brief, m.game_id);
  const when = m.started_at != null ? formatPlayed(m.started_at, now) : brief?.started_at != null ? formatPlayed(brief.started_at, now) : 'Date unknown';
  return `<a class="ins-brilliant" data-class="brilliant" href="${esc(href)}" data-game="${esc(m.game_id)}" data-ply="${m.ply}" aria-label="Open ${esc(label)}, Brilliant, in Review: ${esc(game)}">
    <span class="ins-brilliant-board" data-fen-after="${esc(m.fen_after)}" data-uci="${esc(m.uci)}" data-color="${m.color}" aria-hidden="true"></span>
    <span class="ins-brilliant-copy"><span class="ins-brilliant-top">${classBadge('brilliant', 24)}<span><b>${esc(label)}</b><small>Brilliant</small></span></span><span class="ins-brilliant-game">${esc(game)}</span><span class="ins-brilliant-date">${esc(when)}</span></span><span class="ins-brilliant-go" aria-hidden="true">${icons.chevronRight(16)}</span>
  </a>`;
}

export function renderBrilliants(r: InsightsReport, s: RenderState): string {
  const brilliants = r.brilliants.filter((m) => m.class === 'brilliant');
  const counts = `<div class="ins-brilliant-counts" aria-label="Brilliant moves in the selected period"><span data-class="brilliant">${plural(brilliants.length, 'Brilliant', 'Brilliants')}</span></div>`;
  const head = `<div class="ins-sec-head ins-brilliant-head"><div><h2 id="insBrilliantH">Brilliant moves</h2><p>Your Brilliant moves in the selected period. Open one to revisit the exact position in Review.</p></div>${counts}</div>`;
  if (brilliants.length === 0) {
    const text = r.games_analysed === 0 ? 'Brilliant moves appear once your games are analysed.' : 'No Brilliant moves in this period. They are rare, so a quiet stretch is normal; your other good moves are still in Review.';
    return `<section class="ins-sec" aria-labelledby="insBrilliantH" data-section="brilliants">${head}<p class="ins-empty">${text}</p></section>`;
  }
  const open = s.expanded.has('brilliants:all');
  const visible = open ? brilliants : brilliants.slice(0, 12);
  const more = brilliants.length > visible.length || open;
  return `<section class="ins-sec" aria-labelledby="insBrilliantH" data-section="brilliants">${head}<div class="ins-brilliant-grid">${visible.map((m) => brilliantCard(m, r, s.now)).join('')}</div>${more ? `<button class="chip-btn ins-brilliant-more" data-action="toggle-brilliants" data-key="brilliants" aria-expanded="${open}">${open ? 'Show fewer' : `Show all ${brilliants.length} moves`}</button>` : ''}</section>`;
}

/* ------------------------------------------------------------------------ splits */

function splitGroup(title: string, rows: SplitRow[]): string {
  if (rows.length < 2) return '';
  return `<div class="sp-group"><h4>${title}</h4><ul class="sp-list">${rows
    .map(
      (x) =>
        `<li><span class="sp-name">${esc(x.label)}</span><span class="sp-n">${x.games}</span><span class="sc"><b>${pctText(x.score)}</b>${scoreBar(x.score, x.score_low, x.score_high)}</span>${x.accuracy != null ? `<span class="sp-acc">${fmt1(x.accuracy)}%</span>` : '<span class="sp-acc ins-faint">\u2013</span>'}</li>`,
    )
    .join('')}</ul></div>`;
}

const HOUR_ORDER = ['night', 'morning', 'afternoon', 'evening'];
const HOUR_NAME: Record<string, string> = { night: 'Night 00-06', morning: 'Morning 06-12', afternoon: 'Afternoon 12-18', evening: 'Evening 18-24' };

export function renderSplits(r: InsightsReport): string {
  const by = (d: string): SplitRow[] => r.trends.splits.filter((x) => x.dimension === d);
  const hours = by('hour')
    .map((x) => ({ ...x, label: HOUR_NAME[x.key] ?? x.label }))
    .sort((a, b) => HOUR_ORDER.indexOf(a.key) - HOUR_ORDER.indexOf(b.key));
  const speeds = by('speed').map((x) => ({ ...x, label: speedLabel(x.key) || x.label }));
  const platforms = by('platform');
  const groups = [splitGroup('Colour', by('color')), splitGroup('Time control', speeds), splitGroup('Hour of day', hours), splitGroup('Platform', platforms)].filter(Boolean);
  const body =
    groups.length === 0
      ? '<p class="ins-empty">Splits appear once there are games in at least two colours, speeds or times of day.</p>'
      : `<div class="sp-grid"><div class="sp-head" aria-hidden="true"><span></span><span>Games</span><span>Score</span><span>Accuracy</span></div>${groups.join('')}</div>`;
  return `<section class="ins-sec" aria-labelledby="insSplitH"><div class="ins-sec-head"><h2 id="insSplitH">Colour, speed and hour</h2><p>Your score in each slice of your games.</p></div><div class="ins-card">${body}</div></section>`;
}

/* ---------------------------------------------------------------------- findings */

function claimCard(c: Claim, r: InsightsReport, s: RenderState): string {
  const open = s.expanded.has(`cl:${c.id}`);
  const interval = formatInterval(c);
  const need = needsMoreText(c);
  const impact = formatImpact(c.impact?.rating_points);
  const ids = open ? c.game_ids.slice(0, 200) : c.example_ids;
  const more = c.game_ids.length > c.example_ids.length;
  return `<article class="ins-claim" id="claim-${esc(c.id.replace(/[^a-z0-9]+/gi, '-'))}" data-claim="${esc(c.id)}" data-kind="${c.kind}" data-status="${c.status}">
    <header><div class="ins-tags"><span class="ins-fam">${esc(familyLabel(c.family))}</span><span class="ins-kind" data-kind="${c.kind}">${kindLabel(c.kind)}</span><span class="ins-status" data-status="${c.status}" title="${esc(STATUS_HINT[c.status])}">${STATUS_LABEL[c.status]}</span>${impact ? `<span class="ins-impact">${esc(impact)}</span>` : ''}</div><h3>${esc(c.title)}</h3></header>
    <p class="ins-claim-body">${esc(c.body)}</p>
    ${c.action ? `<div class="ins-do"><b>What to do</b><p>${esc(c.action)}</p></div>` : ''}
    ${c.kind === 'weakness' ? `<button class="chip-btn" data-action="train-claim" data-id="${esc(c.id)}">Train this</button>` : ''}
    <div class="ins-evidence">${c.basis === 'tested' ? intervalBar(c.effect, c.ci_low, c.ci_high) : ''}<span class="ins-ev-main"><b>${esc(formatEffect(c))}</b>${c.basis === 'tested' && c.baseline != null ? ' against the rest' : ''}</span><span class="ins-ev-meta">${esc(formatN(c))}${interval ? ` \u00b7 ${esc(interval)}` : ''}${c.basis === 'descriptive' ? ' \u00b7 counted, not tested' : ''}</span></div>
    ${need ? `<p class="ins-need">${esc(need)}.</p>` : ''}
    <div class="ins-games"><span class="ins-label">${open ? `${Math.min(200, c.game_ids.length)} of ${formatNumber(c.game_ids.length)} games` : 'Example games'}</span><div class="ins-chips">${gameChips(ids, r, s.now, 200)}</div>${more ? `<button class="chip-btn" data-action="toggle-games" data-id="${esc(c.id)}" aria-expanded="${open}">${open ? 'Show fewer' : `Show all ${formatNumber(c.game_ids.length)} games`}</button>` : ''}</div>
  </article>`;
}

const GROUPS: { status: Claim['status']; title: string; hint: string }[] = [
  { status: 'established', title: 'Established', hint: 'At least 20 observations and a surviving false-discovery screen.' },
  { status: 'emerging', title: 'Emerging', hint: 'Not enough games yet. Treat as a lead, not a verdict.' },
  { status: 'resolved', title: 'Resolved', hint: 'True of your older games, gone in the recent ones.' },
  { status: 'stale', title: 'Stale', hint: 'Not seen in your last three months of games.' },
];

export function renderFindings(r: InsightsReport, s: RenderState): string {
  const counts = claimCounts(r.claims);
  const chips: [ClaimFilter, string][] = [
    ['all', 'All'],
    ['weakness', 'Weaknesses'],
    ['strength', 'Strengths'],
    ['resolved', 'Resolved'],
  ];
  const filterBar = `<div class="ins-filter" role="group" aria-label="Filter findings">${chips
    .map(([k, l]) => `<button class="tgl" data-action="claim-filter" data-filter="${k}" aria-pressed="${s.claimFilter === k}">${l}<small>${counts[k]}</small></button>`)
    .join('')}</div>`;
  const visible = r.claims.filter((c) => matchesClaimFilter(c, s.claimFilter));
  const sections = GROUPS.map((g) => {
    const list = visible.filter((c) => c.status === g.status);
    if (list.length === 0) return '';
    return `<div class="ins-group" data-status="${g.status}"><h3 class="ins-group-h">${g.title}<small>${list.length}</small></h3><p class="ins-group-hint">${g.hint}</p><div class="ins-claims">${list.map((c) => claimCard(c, r, s)).join('')}</div></div>`;
  }).join('');
  const body =
    r.claims.length === 0
      ? `<p class="ins-empty">No findings yet. ${r.games_analysed < r.min_established_n ? 'They appear as more games are analysed.' : 'Nothing in these games differs from the rest of your play by more than chance would.'}</p>`
      : sections || '<p class="ins-empty">No findings in this group.</p>';
  return `<section class="ins-sec" aria-labelledby="insFindH"><div class="ins-sec-head"><h2 id="insFindH">All findings</h2><p>Every claim lists the games it is built from. An established claim has at least ${r.min_established_n} observations in ${r.min_established_n} games and survived screening for chance findings (false discovery rate 5%).</p></div>${r.claims.length > 0 ? filterBar : ''}${body}</section>`;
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
    return `<li><span aria-hidden="true">${classBadge(cls, 20)}</span><span>${esc(label)}</span><b>${share < 0.001 ? '&lt;0.1%' : formatPercent(share, 1)}</b></li>`;
  });

  return `<section class="ins-sec" aria-labelledby="insClassH">
    <div class="ins-sec-head"><h2 id="insClassH">Move classifications</h2><p>${plural(total, 'classified move', 'classified moves')} from your analysed games in this selection.</p></div>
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
  const v = digits ? n.toFixed(digits) : String(Math.round(n));
  return n > 0 ? `+${v}` : n < 0 ? `\u2212${v.replace('-', '')}` : v;
}

/** One line in the overview's "At a glance" list; clicking it jumps to the section that explains it. */
function glanceRow(tone: 'weak' | 'strong' | 'info', label: string, text: string, jump: string, claim?: string): string {
  const icon = tone === 'weak' ? icons.warn(16) : tone === 'strong' ? icons.star(16) : icons.info(16);
  return `<li><button class="ins-glance" ${claim ? `data-action="goto-claim" data-id="${esc(claim)}"` : `data-ins-jump="${jump}"`} data-tone="${tone}"><span class="ins-glance-icon" aria-hidden="true">${icon}</span><span class="ins-glance-text"><small>${esc(label)}</small><b>${esc(text)}</b></span><span class="ins-glance-go" aria-hidden="true">${icons.chevronRight(14)}</span></button></li>`;
}

/**
 * The top of the page: the record, accuracy, rating and analysis coverage as four tiles, and the
 * few things most worth reading below, each a link to its section.
 */
export function renderOverview(r: InsightsReport, s: RenderState): string {
  const sm = r.summary;
  const games = sm.wins + sm.draws + sm.losses;
  const tiles: string[] = [];

  const score = sm.score ?? (games > 0 ? (sm.wins + sm.draws / 2) / games : null);
  tiles.push(
    `<div class="ins-tile ins-kpi"><span class="ins-tile-label">Record</span><b>${score != null ? pctText(score) : '\u2013'}<span class="ins-kpi-unit">score</span></b>${games > 0 ? recordBar(sm.wins, sm.draws, sm.losses) : ''}<small>${sm.wins} won \u00b7 ${sm.draws} drawn \u00b7 ${sm.losses} lost</small></div>`,
  );

  let accSub = s.kind === 'ready' ? accuracyMethodLabel(s.accuracyMethod) : 'Needs analysed games';
  let accTone = '';
  if (sm.recent_accuracy != null && sm.previous_accuracy != null) {
    const d = sm.recent_accuracy - sm.previous_accuracy;
    accTone = Math.abs(d) < 0.05 ? '' : d > 0 ? 'up' : 'down';
    accSub = Math.abs(d) < 0.05 ? 'Last 20 games level with the 20 before' : `Last 20 games ${signed(d, 1)} vs the 20 before`;
  }
  tiles.push(
    `<div class="ins-tile ins-kpi"${accTone ? ` data-trend="${accTone}"` : ''}><span class="ins-tile-label">Accuracy</span><b>${sm.mean_accuracy != null ? `${fmt1(sm.mean_accuracy)}<span class="ins-kpi-unit">%</span>` : '\u2013'}</b><small>${accTone ? `<span class="ins-kpi-trend" aria-hidden="true">${accTone === 'up' ? '\u25b2' : '\u25bc'}</span>` : ''}${esc(accSub)}</small></div>`,
  );

  const rs = mainSeries(r.trends.rating);
  if (rs && rs.points.length > 0) {
    const last = rs.points[rs.points.length - 1]!.value;
    const first = rs.points[0]!.value;
    const d = last - first;
    const trend = rs.points.length < 2 || d === 0 ? '' : d > 0 ? 'up' : 'down';
    const label = speedLabel(rs.speed) || rs.speed;
    tiles.push(
      `<div class="ins-tile ins-kpi"${trend ? ` data-trend="${trend}"` : ''}><span class="ins-tile-label">${esc(label)} rating</span><b>${Math.round(last)}</b><small>${trend ? `<span class="ins-kpi-trend" aria-hidden="true">${trend === 'up' ? '\u25b2' : '\u25bc'}</span>${signed(d)} over ${plural(rs.points.length, 'game', 'games')}` : `Over ${plural(rs.points.length, 'game', 'games')}`}</small></div>`,
    );
  } else {
    tiles.push(`<div class="ins-tile ins-kpi"><span class="ins-tile-label">Rating</span><b>\u2013</b><small>No rated games with dates in this selection</small></div>`);
  }

  const share = analysedShare(r);
  tiles.push(
    `<div class="ins-tile ins-kpi"><span class="ins-tile-label">Analysed</span><b>${share.percent}<span class="ins-kpi-unit">%</span></b><span class="ins-kpi-bar" aria-hidden="true"><i style="width:${share.percent}%"></i></span><small>${formatNumber(share.analysed)} of ${plural(share.total, 'game', 'games')}</small></div>`,
  );

  const glance: string[] = [];
  const top = r.focus[0];
  if (top) {
    const impact = formatImpact(top.rating_points);
    const pts = impact ? ` \u00b7 ${impact}` : '';
    glance.push(glanceRow('weak', 'Top priority', `${top.headline}${pts}`, 'focus'));
  }
  const strength = r.claims.find((c) => c.kind === 'strength' && c.status === 'established') ?? r.claims.find((c) => c.kind === 'strength' && c.status === 'emerging');
  if (strength) glance.push(glanceRow('strong', 'Strength', strength.title, 'findings', strength.id));
  const openings = r.trends.openings.filter((o) => o.variation == null && o.games >= 5);
  if (openings.length >= 2) {
    const best = [...openings].sort((a, b) => b.score - a.score || b.games - a.games)[0]!;
    const worst = [...openings].sort((a, b) => a.score - b.score || b.games - a.games)[0]!;
    const side = (o: OpeningRow) => (o.color === 'w' ? 'as White' : 'as Black');
    glance.push(glanceRow('info', 'Best opening', `${best.name} ${side(best)}: ${pctText(best.score)} in ${plural(best.games, 'game', 'games')}`, 'openings'));
    if (worst !== best && worst.score < 0.5) glance.push(glanceRow('weak', 'Toughest opening', `${worst.name} ${side(worst)}: ${pctText(worst.score)} in ${plural(worst.games, 'game', 'games')}`, 'openings'));
  }
  const brilliants = r.brilliants.length;
  if (brilliants > 0 && s.kind === 'ready') glance.push(glanceRow('strong', 'Highlights', `${plural(brilliants, 'brilliant move', 'brilliant moves')} to replay`, 'brilliants'));

  const span = sm.first_game_at != null && sm.last_game_at != null ? `${formatPlayed(sm.first_game_at, s.now)} \u2013 ${formatPlayed(sm.last_game_at, s.now)}` : '';
  const sub = `${plural(r.games_considered, 'game', 'games')}${span ? `, ${esc(span)}` : ''}.`;
  return `<section class="ins-sec ins-overview" aria-labelledby="insOverH"><div class="ins-sec-head"><h2 id="insOverH">Overview</h2><p>${sub} The headline numbers for this selection; the list links to the section that explains each one.</p></div><div class="ins-kpis">${tiles.join('')}</div>${glance.length ? `<ul class="ins-glance-list" aria-label="At a glance">${glance.join('')}</ul>` : ''}</section>`;
}

/* ------------------------------------------------ skill profile, cohort & coach brief */

function cohortMetricCard(m: CohortMetricComparison): string {
  const fmtVal = (v: number | null): string => {
    if (v == null) return '\u2013';
    return m.unit === 'percent' ? `${fmt1(v)}%` : v.toFixed(2);
  };
  const deltaText = (): string => {
    if (m.delta == null || m.status === 'insufficient_data') return 'No data yet';
    const abs = m.unit === 'percent' ? `${Math.abs(m.delta).toFixed(1)} pts` : Math.abs(m.delta).toFixed(2);
    if (m.status === 'on_par') return 'On par with peers';
    const good = m.status === 'above';
    const dir = m.delta > 0 ? '+' : '\u2212';
    return `${dir}${abs} (${good ? 'stronger' : 'trailing'})`;
  };
  return `<div class="dna-peer-tile" data-status="${m.status}">
    <span class="ins-tile-label">${esc(m.label)}</span>
    <div class="dna-peer-nums"><b>${fmtVal(m.player_value)}</b><small>vs ${fmtVal(m.cohort_value)}</small></div>
    <span class="dna-peer-delta" data-status="${m.status}">${esc(deltaText())}</span>
  </div>`;
}

function skillAxisBar(a: SkillAxis): string {
  const pct = a.score != null ? Math.max(0, Math.min(100, a.score)) : 0;
  const peer = a.cohort_score != null ? Math.max(0, Math.min(100, a.cohort_score)) : null;
  const val = a.score != null ? `<b>${Math.round(a.score)}</b><small>/100${a.estimated_elo != null ? ` \u00b7 ~${a.estimated_elo}` : ''}</small>` : `<b class="ins-faint">\u2013</b><small>No data</small>`;
  const prov = a.provisional ? `<span class="dna-prov" title="Fewer than 20 ${esc(a.sample_unit)} so far (${a.sample_n})">Provisional</span>` : '';
  return `<li class="dna-axis" data-axis="${a.id}" data-provisional="${a.provisional}">
    <div class="dna-axis-top"><span class="dna-axis-name">${esc(a.label)}${prov}</span><span class="dna-axis-score">${val}</span></div>
    <span class="dna-track" aria-hidden="true">${a.score != null ? `<i class="dna-fill" style="width:${pct.toFixed(1)}%"></i>` : ''}${peer != null ? `<i class="dna-peer-mark" style="left:${peer.toFixed(1)}%" title="Peer cohort typical (${Math.round(peer)}/100)"></i>` : ''}</span>
    <small class="dna-axis-detail">${esc(a.detail)} \u00b7 ${formatNumber(a.sample_n)} ${esc(a.sample_unit)}</small>
  </li>`;
}

export function renderCoachBrief(r: InsightsReport): string {
  const b = r.coach_brief;
  if (!b) return '';
  const pills: string[] = [];
  if (b.top_strength) pills.push(`<span class="cb-pill" data-tone="strong"><small>Top strength</small><b>${esc(b.top_strength)}</b></span>`);
  if (b.top_bottleneck) pills.push(`<span class="cb-pill" data-tone="weak"><small>Top bottleneck</small><b>${esc(b.top_bottleneck)}</b></span>`);
  if (b.next_focus) pills.push(`<span class="cb-pill" data-tone="focus"><small>Next focus</small><b>${esc(b.next_focus)}</b></span>`);
  return `<article class="ins-card ins-brief" data-provisional="${b.provisional}" aria-labelledby="insBriefH">
    <div class="ins-brief-head">
      <div class="ins-brief-title"><h3 id="insBriefH">${esc(b.headline)}</h3>${b.provisional ? '<span class="ins-status" data-status="emerging" title="Updates as you analyse toward 20 games">Provisional</span>' : '<span class="ins-status" data-status="established">Established</span>'}</div>
    </div>
    <p class="ins-brief-body">${esc(b.narrative)}</p>
    ${pills.length ? `<div class="cb-pills">${pills.join('')}</div>` : ''}
  </article>`;
}

export function renderSkillProfile(r: InsightsReport): string {
  const sp = r.skill_profile;
  const cohort = r.cohort;
  const brief = renderCoachBrief(r);
  if (!sp && !cohort && !brief) return '';

  let profileCard = '';
  if (sp) {
    const badge = sp.provisional
      ? `<span class="ins-status" data-status="emerging" title="Provisional until ${sp.established_threshold} analysed games (${sp.games_analysed}/${sp.established_threshold})">Provisional \u00b7 ${sp.games_analysed}/${sp.established_threshold} games</span>`
      : `<span class="ins-status" data-status="established" title="Based on ${sp.games_analysed} analysed games">Established \u00b7 ${formatNumber(sp.games_analysed)} games</span>`;
    const radar = drawSkillRadar(sp.axes, cohort?.band_label);
    const legend = `<div class="dna-legend"><span><i class="dna-lg-you"></i>You</span>${cohort ? `<span><i class="dna-lg-peer"></i>Typical ${esc(cohort.band_label)}s</span>` : ''}</div>`;
    const peerBlock = cohort
      ? `<div class="dna-peers">
          <div class="dna-peers-head"><h4>You vs typical ${esc(cohort.band_label)}s</h4><small>${cohort.rating_estimated ? 'Peer band inferred from your accuracy (static curve, zero telemetry)' : `Peer band from your ${cohort.player_rating ?? ''} rating (static curve, zero telemetry)`}</small></div>
          <div class="dna-peer-grid">${cohort.metrics.map(cohortMetricCard).join('')}</div>
        </div>`
      : '';
    profileCard = `<section class="ins-card ins-dna" data-provisional="${sp.provisional}" aria-labelledby="insDnaH">
      <div class="ins-dna-head">
        <div><h3 id="insDnaH">5-Axis Skill Profile</h3><p>0\u2013100 Chess DNA anchored to static rating-band reference curves. Estimated skill Elo is a calibration guide, not an official rating.</p></div>
        <div class="ins-dna-overall"><span class="dna-score-big"><b>${Math.round(sp.overall_score)}</b><small>/100</small></span><span class="dna-elo-est">~${sp.overall_elo} est.</span>${badge}</div>
      </div>
      <div class="ins-dna-grid">
        <div class="ins-dna-radar">${radar}${legend}</div>
        <ul class="dna-axes" role="list">${sp.axes.map(skillAxisBar).join('')}</ul>
      </div>
      ${peerBlock}
    </section>`;
  } else if (cohort) {
    profileCard = `<section class="ins-card ins-dna" data-provisional="true" aria-labelledby="insDnaH">
      <div class="ins-dna-head"><div><h3 id="insDnaH">You vs typical ${esc(cohort.band_label)}s</h3><p>Analyse at least 5 games to unlock the full 5-axis Skill Profile.</p></div></div>
      <div class="dna-peer-grid">${cohort.metrics.map(cohortMetricCard).join('')}</div>
    </section>`;
  }

  return `<div class="ins-supercoach">${brief}${profileCard}</div>`;
}

/* ----------------------------------------------------- archive-wide tactics motif index */

const MOTIF_OUTCOME_LABEL: Record<MotifExample['outcome'], string> = {
  found: 'Found',
  missed: 'Missed',
  allowed: 'Allowed',
};

function motifExampleLink(e: MotifExample, r: InsightsReport, now: number): string {
  const brief = r.games[e.game_id];
  const color = brief?.color ?? (e.ply % 2 === 1 ? 'w' : 'b');
  const move = moveLabel({ ply: e.ply, san: e.san || '?', color });
  const href = formatRoute({ name: 'review', gameId: e.game_id, ply: e.ply });
  const who = brief ? briefLabel(brief, e.game_id) : e.game_id;
  const when = e.started_at != null ? formatPlayed(e.started_at, now) : brief?.started_at != null ? formatPlayed(brief.started_at, now) : '';
  return `<a class="motif-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" data-outcome="${e.outcome}" aria-label="${esc(`Open ${move} (${MOTIF_OUTCOME_LABEL[e.outcome]}) in Review: ${who}`)}">
    <span class="motif-tag" data-outcome="${e.outcome}">${MOTIF_OUTCOME_LABEL[e.outcome]}</span>
    <b>${esc(move)}</b>
    <span class="motif-ex-game">${esc(who)}${when ? ` \u00b7 ${esc(when)}` : ''}</span>
  </a>`;
}

function motifCard(m: TacticsMotifRow, open: boolean, r: InsightsReport, now: number): string {
  const findPct = m.find_rate != null ? Math.round(m.find_rate * 100) : null;
  const shown = open ? m.examples : m.examples.slice(0, 3);
  const more = m.examples.length > 3;
  return `<article class="ins-card motif-card" data-motif="${esc(m.id)}">
    <header class="motif-head">
      <div class="motif-title"><h3>${esc(m.label)}</h3><small>${plural(m.total, 'occurrence', 'occurrences')}</small></div>
      ${findPct != null ? `<span class="motif-rate" title="Found out of your own tactical opportunities (found + missed)"><b>${findPct}%</b><small>found</small></span>` : ''}
    </header>
    <div class="motif-counts" role="group" aria-label="${esc(m.label)} counts">
      <span class="motif-pill" data-outcome="found"><b>${formatNumber(m.found)}</b> Found</span>
      <span class="motif-pill" data-outcome="missed"><b>${formatNumber(m.missed)}</b> Missed</span>
      <span class="motif-pill" data-outcome="allowed"><b>${formatNumber(m.allowed)}</b> Allowed</span>
    </div>
    ${findPct != null ? `<div class="motif-bar" aria-hidden="true"><i style="width:${findPct}%"></i></div>` : ''}
    ${shown.length > 0 ? `<div class="motif-examples">${shown.map((e) => motifExampleLink(e, r, now)).join('')}</div>` : ''}
    ${more ? `<button class="chip-btn motif-more" data-action="toggle-motif" data-key="${esc(m.id)}" aria-expanded="${open}">${open ? 'Show fewer' : `Show all ${m.examples.length} examples`}</button>` : ''}
  </article>`;
}

export function renderTacticsMotifs(r: InsightsReport, s: RenderState): string {
  const rows = r.tactics_motifs ?? [];
  const head = `<div class="ins-sec-head"><h2 id="insTacticsH">Tactics motif collection</h2><p>Archive-wide tactical motifs across your analysed games: how often you found, missed, or allowed each pattern, with direct board links.</p></div>`;
  if (rows.length === 0) {
    return `<section class="ins-sec" aria-labelledby="insTacticsH" data-section="tactics">${head}<p class="ins-empty">No tactical motifs tagged in these analysed games yet.</p></section>`;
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
  return `<a class="lad-ex" href="${esc(href)}" data-game="${esc(e.game_id)}" data-ply="${e.ply}" data-o="${e.outcome}" aria-label="${esc(`Open ${move} (${evalText}) in Review: ${who}`)}">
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
  const primaryLabel = ahead ? 'win rate' : 'save rate';
  const pct = rung.games > 0 ? Math.round(primary * 100) : 0;
  const examples = open ? rung.examples : [];
  return `<li class="lad-rung" data-pawns="${rung.pawns}" data-open="${open}">
    <div class="lad-rung-top">
      <div class="lad-rung-lbl"><b>${esc(rung.label)}</b><small>${plural(rung.games, 'game', 'games')}${rung.games > 0 ? ` \u00b7 ${rung.wins}W-${rung.draws}D-${rung.losses}L` : ''}</small></div>
      <div class="lad-rung-val"><b>${rung.games > 0 ? `${pct}%` : '\u2013'}</b><small>${primaryLabel}</small></div>
    </div>
    <div class="lad-track" aria-hidden="true"><i class="lad-fill" data-side="${ahead ? 'ahead' : 'behind'}" style="width:${pct}%"></i></div>
    ${rung.examples.length > 0 ? `<button class="chip-btn lad-toggle" data-action="toggle-ladder" data-key="${esc(key)}" aria-expanded="${open}">${open ? 'Hide boards' : `Boards behind these numbers (${rung.examples.length})`}</button>` : ''}
    ${examples.length > 0 ? `<div class="lad-boards">${examples.map((e) => ladderBoardLink(e, r, now)).join('')}</div>` : ''}
  </li>`;
}

export function renderConversionLadder(r: InsightsReport, s: RenderState): string {
  const ladder = r.conversion_ladder;
  const hasAny = ladder != null && (ladder.ahead.some((x) => x.games > 0) || ladder.behind.some((x) => x.games > 0));
  const head = `<div class="ins-sec-head"><h2 id="insLadderH">Conversion ladder</h2><p>How cleanly you convert +3, +5, and +8 pawn advantages into wins, and how often you save \u22123, \u22125, and \u22128 deficits. Open any rung to inspect the exact boards.</p></div>`;
  if (!ladder || !hasAny) {
    return `<section class="ins-sec" aria-labelledby="insLadderH" data-section="ladders">${head}<p class="ins-empty">No analysed games have crossed \u00b13 pawns yet in this selection.</p></section>`;
  }
  const aheadHtml = `<section class="ins-card" aria-label="Converting advantages"><div class="ins-card-head"><div><h3>Winning from ahead</h3><p>Games where you reached +3, +5, or +8 pawns.</p></div></div><ul class="lad-list" role="list">${ladder.ahead.map((x) => ladderRungRow(x, true, s.expanded.has(`ladder:${x.pawns}`), r, s.now)).join('')}</ul></section>`;
  const behindHtml = `<section class="ins-card" aria-label="Saving from behind"><div class="ins-card-head"><div><h3>Saving from behind</h3><p>Games where you trailed by \u22123, \u22125, or \u22128 pawns (wins + draws saved).</p></div></div><ul class="lad-list" role="list">${ladder.behind.map((x) => ladderRungRow(x, false, s.expanded.has(`ladder:${x.pawns}`), r, s.now)).join('')}</ul></section>`;
  return `<section class="ins-sec" aria-labelledby="insLadderH" data-section="ladders">${head}<div class="ins-two">${aheadHtml}${behindHtml}</div></section>`;
}

function gameBandCard(b: GameQualityBand, open: boolean, r: InsightsReport, now: number): string {
  const pct = Math.round(b.share * 100);
  const shown = open ? b.example_ids : b.example_ids.slice(0, 2);
  const more = b.example_ids.length > 2;
  return `<article class="ins-card qband-card" data-band="${b.id}">
    <header class="qband-head"><h3>${esc(b.label)}</h3><span class="qband-pct"><b>${pct}%</b><small>${plural(b.games, 'game', 'games')}</small></span></header>
    <p class="qband-desc">${esc(b.description)}</p>
    ${b.games > 0 ? `<div class="qband-rec">${recordBar(b.wins, b.draws, b.losses)}<small class="rec-text">${b.wins}W-${b.draws}D-${b.losses}L</small></div>` : '<p class="ins-faint">None in this selection</p>'}
    ${shown.length > 0 ? `<div class="qband-games">${gameChips(shown, r, now, 5)}</div>` : ''}
    ${more ? `<button class="chip-btn qband-more" data-action="toggle-band" data-key="${esc(b.id)}" aria-expanded="${open}">${open ? 'Show fewer' : `Show ${b.example_ids.length} games`}</button>` : ''}
  </article>`;
}

export function renderGameBands(r: InsightsReport, s: RenderState): string {
  const bands = r.game_bands ?? [];
  const head = `<div class="ins-sec-head"><h2 id="insBandsH">Game quality bands</h2><p>Every analysed game grouped into Spotless, Clean, Had a blunder, or Thrown by one move.</p></div>`;
  if (bands.length === 0) {
    return `<section class="ins-sec" aria-labelledby="insBandsH" data-section="quality">${head}<p class="ins-empty">Game quality bands appear once games are analysed.</p></section>`;
  }
  const bar = `<div class="qband-bar" role="img" aria-label="${esc(bands.map((b) => `${b.label}: ${Math.round(b.share * 100)}%`).join(', '))}">${bands
    .filter((b) => b.games > 0)
    .map((b) => `<i class="qband-seg" data-band="${b.id}" style="width:${(b.share * 100).toFixed(2)}%" title="${esc(`${b.label}: ${b.games} games (${Math.round(b.share * 100)}%)`)}"></i>`)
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

/** The sections of the report for this state, in page order. Empty sections are left out. */
export function insightsSections(s: RenderState): InsightsSection[] {
  const r = s.report as InsightsReport;
  const ready = s.kind === 'ready';
  const out: InsightsSection[] = [];
  const add = (id: string, label: string, html: string, count?: number) => {
    if (html) out.push({ id, label, html, ...(count ? { count } : {}) });
  };
  add(
    'overview',
    'Overview',
    (s.kind === 'nothing-analysed' ? renderNothingAnalysed(s) : renderGate(r, true) + renderSkillProfile(r)) + renderOverview(r, s),
  );
  add('focus', 'Focus next', renderFocus(r, s), r.focus.length);
  add('principles', 'Principles', renderPrinciples(r, s));
  if (ready) {
    add('tactics', 'Tactics motifs', renderTacticsMotifs(r, s), r.tactics_motifs?.length ?? 0);
    add('ladders', 'Conversion ladder', renderConversionLadder(r, s));
    add('quality', 'Game quality', renderGameBands(r, s));
  }
  if (ready) add('progress', 'Progress', renderProgress(r, s));
  if (ready) add('brilliants', 'Brilliant moves', renderBrilliants(r, s), r.brilliants.length);
  add('openings', 'Openings', renderOpenings(r, s));
  if (ready) add('positions', 'Recurring positions', renderRecurringPositions(r), r.recurring_positions?.length ?? 0);
  add('classifications', 'Move classifications', renderMoveClassifications(r, s.classLabels));
  if (ready) {
    add('moves', 'Moves and errors', `<section class="ins-sec" aria-labelledby="insMovesH"><div class="ins-sec-head"><h2 id="insMovesH">Moves and errors</h2><p>Where the evaluation is lost: by phase, by cause, and by the state of the clock.</p></div><div class="ins-three">${renderPhases(r, s.accuracyMethod)}${renderCauses(r)}${renderPressure(r)}</div></section>`);
    add('time', 'Time and conversion', renderTime(r));
  }
  add('splits', 'Colour, speed, hour', renderSplits(r));
  add('findings', 'All findings', renderFindings(r, s), r.claims.length);
  return out;
}

export function renderInsightsNav(sections: InsightsSection[], current: string | null): string {
  return `<nav class="ins-nav" aria-label="Insights sections"><span class="ins-nav-title" aria-hidden="true">On this page</span>${sections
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
  const foot = `<footer class="ins-foot">Generated ${esc(formatPlayed(r.generated_at, s.now))} from ${plural(r.games_considered, 'game', 'games')}${r.games_unattributed > 0 ? `; ${plural(r.games_unattributed, 'game', 'games')} without exactly one owner side are left out` : ''}. Everything is computed on this computer.</footer>`;
  return `<div class="ins-layout">${renderInsightsNav(sections, current)}<div class="ins-main">${main}${foot}</div></div>`;
}
