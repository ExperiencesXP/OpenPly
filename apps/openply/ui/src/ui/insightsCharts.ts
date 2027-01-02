import type { Series } from '../data/insightsTypes';
import { formatDayMonth, formatMediumDate, formatMonth, t as tr } from '../i18n';

/**
 * SVG line charts for the Insights screen. Pure: `drawLineChart` returns markup plus the pixel
 * position of every point so the view can answer hover and keyboard focus without re-measuring.
 * Colours are CSS variables, so both themes work and nothing here owns a raw colour.
 */

export interface ChartPoint {
  x: number;
  y: number;
  gameId: string;
  t: number;
  value: number;
  rolling: number;
  series: string;
}

export interface ChartDraw {
  svg: string;
  points: ChartPoint[];
  plot: { left: number; top: number; right: number; bottom: number };
}

export interface ChartOptions {
  width: number;
  height: number;
  /** Format a y value for the axis, e.g. `(v) => v.toFixed(0)`. */
  fmtY: (v: number) => string;
  /** Floor and ceiling of the y axis are widened to the data when it does not fit. */
  yMin?: number;
  yMax?: number;
  /** Axis label for assistive technology. */
  label: string;
  /** Series that is drawn emphasised; the others are drawn muted. Empty emphasises them all. */
  active?: string;
}

const SPEED_COLOR: Record<string, string> = {
  ultrabullet: 'var(--c-miss)',
  bullet: 'var(--arrow-orange)',
  blitz: 'var(--primary)',
  rapid: 'var(--arrow-blue)',
  classical: 'var(--c-book)',
  daily: 'var(--c-forced)',
  correspondence: 'var(--c-forced)',
  other: 'var(--c-forced)',
};

/** What a line is chosen by: its speed, and its platform where the speed has one line for each. */
export const seriesKey = (s: Pick<Series, 'speed' | 'platform'>): string => (s.platform ? `${s.speed}:${s.platform}` : s.speed);
export const speedColor = (speed: string): string => SPEED_COLOR[speed] ?? 'var(--c-forced)';

/**
 * The speed a chart highlights after a load. `null` means nothing was chosen yet and an unknown
 * speed is gone from the report; both open the speed with the most points. An empty string is the
 * reader's choice to highlight none, so it is kept.
 */
export function pickHighlight(series: Series[], current: string | null): string {
  if (current === '' || (current != null && series.some((s) => seriesKey(s) === current))) return current;
  return [...series].sort((a, b) => b.points.length - a.points.length).map(seriesKey)[0] ?? '';
}

/** Choosing the highlighted line again clears the highlight. */
export const toggleHighlight = (current: string | null, speed: string): string => (current === speed ? '' : speed);

/** Round-number ticks covering `[min, max]`, at most `count` of them. */
export function niceTicks(min: number, max: number, count: number): number[] {
  if (!(max > min)) return [min];
  const span = max - min;
  const raw = span / Math.max(1, count - 1);
  const pow = Math.pow(10, Math.floor(Math.log10(raw)));
  const frac = raw / pow;
  const step = (frac <= 1.5 ? 1 : frac <= 3 ? 2 : frac <= 7 ? 5 : 10) * pow;
  const first = Math.ceil(min / step) * step;
  const out: number[] = [];
  for (let v = first; v <= max + step * 1e-9; v += step) out.push(Number(v.toFixed(10)));
  return out;
}

/** Axis labels along the time axis: month names, with the year on January or at the left edge. */
export function timeTicks(t0: number, t1: number, maxTicks: number): { t: number; label: string }[] {
  if (!(t1 > t0)) return [{ t: t0, label: shortDate(t0) }];
  const spanDays = (t1 - t0) / 86_400_000;
  const out: { t: number; label: string }[] = [];
  if (spanDays <= 45) {
    const step = Math.max(1, Math.ceil(spanDays / Math.max(2, maxTicks - 1)));
    const d = new Date(t0);
    d.setHours(0, 0, 0, 0);
    for (let t = d.setDate(d.getDate() + 1); t < t1; t = d.setDate(d.getDate() + step)) {
      out.push({ t, label: formatDayMonth(t) });
    }
  } else {
    const monthsSpan = spanDays / 30.4;
    const every = Math.max(1, Math.ceil(monthsSpan / Math.max(2, maxTicks - 1)));
    const start = new Date(t0);
    let y = start.getFullYear();
    let m = start.getMonth() + 1;
    for (;;) {
      if (m > 11) {
        m -= 12;
        y += 1;
      }
      const t = new Date(y, m, 1).getTime();
      if (t >= t1) break;
      if (t > t0 && (m % every === 0 || every === 1)) {
        out.push({ t, label: m === 0 ? String(y) : formatMonth(t) });
      }
      m += 1;
      if (y > 3000) break;
    }
  }
  return out.slice(0, maxTicks);
}

function shortDate(t: number): string {
  return formatMediumDate(t);
}

const esc = (s: string): string => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c] as string);

export function drawLineChart(series: Series[], o: ChartOptions): ChartDraw {
  const padL = 40;
  const padR = 12;
  const padT = 10;
  const padB = 24;
  const w = Math.max(160, Math.round(o.width));
  const h = Math.max(120, Math.round(o.height));
  const plot = { left: padL, top: padT, right: w - padR, bottom: h - padB };
  const all = series.flatMap((s) => s.points);
  if (all.length === 0) {
    return { svg: `<svg class="ins-svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${tr('insights.noData', { label: esc(o.label) })}"></svg>`, points: [], plot };
  }
  let t0 = Infinity;
  let t1 = -Infinity;
  let lo = Infinity;
  let hi = -Infinity;
  for (const p of all) {
    t0 = Math.min(t0, p.t);
    t1 = Math.max(t1, p.t);
    lo = Math.min(lo, p.value, p.rolling);
    hi = Math.max(hi, p.value, p.rolling);
  }
  if (o.yMin != null) lo = Math.min(lo, o.yMin);
  if (o.yMax != null) hi = Math.max(hi, o.yMax);
  const padY = Math.max((hi - lo) * 0.06, 0.5);
  const yTicks = niceTicks(lo - padY, hi + padY, 5);
  const yLo = Math.min(lo - padY, yTicks[0] ?? lo);
  const yHi = Math.max(hi + padY, yTicks[yTicks.length - 1] ?? hi);
  const xAt = (t: number): number => (t1 > t0 ? plot.left + ((t - t0) / (t1 - t0)) * (plot.right - plot.left) : (plot.left + plot.right) / 2);
  const yAt = (v: number): number => plot.bottom - ((v - yLo) / (yHi - yLo || 1)) * (plot.bottom - plot.top);

  let out = `<svg class="ins-svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${esc(o.label)}">`;
  for (const v of yTicks) {
    const y = yAt(v).toFixed(1);
    out += `<line class="ch-grid" x1="${plot.left}" x2="${plot.right}" y1="${y}" y2="${y}"/><text class="ch-tick" x="${plot.left - 6}" y="${y}" text-anchor="end" dominant-baseline="middle">${esc(o.fmtY(v))}</text>`;
  }
  for (const tk of timeTicks(t0, t1, Math.max(2, Math.floor((plot.right - plot.left) / 84)))) {
    const x = xAt(tk.t).toFixed(1);
    out += `<line class="ch-grid ch-grid-x" x1="${x}" x2="${x}" y1="${plot.top}" y2="${plot.bottom}"/><text class="ch-tick" x="${x}" y="${plot.bottom + 15}" text-anchor="middle">${esc(tk.label)}</text>`;
  }

  const points: ChartPoint[] = [];
  const ordered = [...series].sort((a, b) => Number(seriesKey(a) === o.active) - Number(seriesKey(b) === o.active));
  for (const s of ordered) {
    // Lines of one speed share its colour: those after the first are dashed.
    const dash = s.platform && series.find((x) => x.speed === s.speed) !== s ? ' stroke-dasharray="6 4"' : '';
    const emphasised = !o.active || seriesKey(s) === o.active;
    const color = speedColor(s.speed);
    const dots = s.points.length > 700 ? 0 : 1;
    let line = '';
    let dotMarkup = '';
    s.points.forEach((p, i) => {
      const x = xAt(p.t);
      line += `${i === 0 ? 'M' : 'L'}${x.toFixed(1)} ${yAt(p.rolling).toFixed(1)}`;
      if (dots && emphasised) dotMarkup += `<circle class="ch-dot" cx="${x.toFixed(1)}" cy="${yAt(p.value).toFixed(1)}" r="2.2" fill="${color}"/>`;
      if (emphasised) points.push({ x, y: yAt(p.rolling), gameId: p.game_id, t: p.t, value: p.value, rolling: p.rolling, series: seriesKey(s) });
    });
    out += `<g class="ch-series${emphasised ? '' : ' is-muted'}" data-series="${esc(seriesKey(s))}">${dotMarkup}<path class="ch-line" d="${line}" stroke="${color}"${dash}/></g>`;
  }
  out += `<g class="ch-cursor" hidden><line class="ch-cursor-line" y1="${plot.top}" y2="${plot.bottom}"/><circle class="ch-cursor-dot" r="4.5"/></g></svg>`;
  points.sort((a, b) => a.x - b.x);
  return { svg: out, points, plot };
}

/** The point nearest to `x` (binary search over the x-sorted points). */
export function nearestPoint(points: ChartPoint[], x: number): ChartPoint | null {
  if (points.length === 0) return null;
  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((points[mid] as ChartPoint).x < x) lo = mid + 1;
    else hi = mid;
  }
  const a = points[lo] as ChartPoint;
  const b = points[Math.max(0, lo - 1)] as ChartPoint;
  return Math.abs(a.x - x) < Math.abs(b.x - x) ? a : b;
}

/** Interval bar as HTML: the point estimate and its interval on a symmetric axis around zero. */
export function intervalBar(effect: number, low: number, high: number): string {
  const reach = Math.max(Math.abs(low), Math.abs(high), Math.abs(effect), 1e-9) * 1.12;
  const pos = (v: number): number => ((v + reach) / (2 * reach)) * 100;
  const l = Math.min(pos(low), pos(high));
  const r = Math.max(pos(low), pos(high));
  return `<span class="ci" aria-hidden="true"><i class="ci-zero" style="left:50%"></i><i class="ci-range" style="left:${l.toFixed(1)}%;width:${Math.max(r - l, 1).toFixed(1)}%"></i><i class="ci-dot" style="left:${pos(effect).toFixed(1)}%"></i></span>`;
}

export interface RadarAxisInput {
  label: string;
  score: number | null;
  cohort_score?: number | null;
}

/**
 * Pure 5-axis SVG radar chart for the Skill Profile (Chess DNA).
 * Draws concentric rings at 25/50/75/100, an optional dashed peer-cohort reference polygon,
 * and the player's polygon with axis vertex markers. Uses CSS tokens exclusively.
 */
export function drawSkillRadar(axes: RadarAxisInput[], cohortLabel?: string | null): string {
  const n = axes.length;
  if (n < 3) return '';
  const width = 340;
  const height = 260;
  const cx = width / 2;
  const cy = height / 2 + 8;
  const radius = 78;
  const angleAt = (i: number): number => -Math.PI / 2 + (i * 2 * Math.PI) / n;
  const pointAt = (i: number, pct: number): [number, number] => {
    const a = angleAt(i);
    const r = (Math.max(0, Math.min(100, pct)) / 100) * radius;
    return [cx + r * Math.cos(a), cy + r * Math.sin(a)];
  };
  const poly = (pts: [number, number][]): string => pts.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ');

  const rings = [25, 50, 75, 100]
    .map((lvl) => `<polygon class="dna-ring" points="${poly(axes.map((_, i) => pointAt(i, lvl)))}"/>`)
    .join('');
  const spokes = axes
    .map((_, i) => {
      const [x, y] = pointAt(i, 100);
      return `<line class="dna-spoke" x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}"/>`;
    })
    .join('');

  const hasCohort = axes.some((a) => a.cohort_score != null);
  const cohortPoly = hasCohort
    ? `<polygon class="dna-cohort" points="${poly(axes.map((a, i) => pointAt(i, a.cohort_score ?? 50)))}"/>`
    : '';

  const playerPts = axes.map((a, i) => pointAt(i, a.score ?? 0));
  const playerPoly = `<polygon class="dna-poly" points="${poly(playerPts)}"/>`;
  const dots = axes
    .map((a, i) => {
      if (a.score == null) return '';
      const [x, y] = playerPts[i]!;
      return `<circle class="dna-dot" cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="3.6"/>`;
    })
    .join('');

  const labels = axes
    .map((a, i) => {
      const ang = angleAt(i);
      const labelR = radius + 22;
      const lx = cx + labelR * Math.cos(ang);
      const ly = cy + labelR * Math.sin(ang);
      const cos = Math.cos(ang);
      const anchor = Math.abs(cos) < 0.2 ? 'middle' : cos > 0 ? 'start' : 'end';
      const valText = a.score != null ? `${Math.round(a.score)}` : '\u2013';
      return `<text class="dna-lbl" x="${lx.toFixed(1)}" y="${(ly - 4).toFixed(1)}" text-anchor="${anchor}">${esc(a.label)}</text><text class="dna-val" x="${lx.toFixed(1)}" y="${(ly + 13).toFixed(1)}" text-anchor="${anchor}">${valText}</text>`;
    })
    .join('');

  const aria = tr('insights.radarDescription', { value: axes.map((a) => `${a.label} ${a.score != null ? Math.round(a.score) : tr('insights.unavailable')}`).join(', '), value2: cohortLabel ? tr('insights.radarComparison', { cohortLabel }) : '' });
  return `<svg class="dna-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="${esc(aria)}">${rings}${spokes}${cohortPoly}${playerPoly}${dots}${labels}</svg>`;
}
