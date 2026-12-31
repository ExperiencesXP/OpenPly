import { documentLanguage, t as tr } from '../i18n';
import { isKeyClass, type Game, type MoveClass, type PlyAnalysis } from '../data/types';
import { evenPaceRemaining, formatClock, hasClockData } from '../logic/clock';
import { formatScore, scoreToWinPct, toWhitePov } from '../logic/evalmath';
import { moveLabel } from '../logic/insights';
import { analysisRev } from '../logic/refine';
import { isSpoilerHidden, previewScoreAt, whiteSeries, totalPlies } from '../state/selectors';
import { isSpoilerHidden as isReplayHidden } from '../logic/spoilerFree';
import { hasEngineAnalysis } from '../logic/unanalysed';
import type { AppState } from '../state/store';
import { classLabel } from './format';

interface ChartOpts {
  /** Called while the user clicks or drags across the chart. */
  onPick: (ply: number) => void;
  /** Dots for every key move (default) or none. */
  dots?: boolean;
}

function pickPly(ev: PointerEvent, el: Element, total: number): number {
  const r = el.getBoundingClientRect();
  const x = Math.max(0, Math.min(1, (ev.clientX - r.left) / Math.max(1, r.width)));
  return Math.round(x * total);
}

abstract class Chart {
  protected svgHost: HTMLElement;
  protected tip: HTMLElement;
  protected key = '';
  protected cursor: SVGGElement | null = null;
  protected total = 0;
  protected w = 0;
  protected h = 0;
  private tipFrame: number | null = null;
  private pendingTip: { x: number; ply: number } | null = null;

  constructor(
    protected readonly el: HTMLElement,
    protected readonly opts: ChartOpts,
  ) {
    el.innerHTML = `<div class="chart-svg"></div><div class="chart-tip" role="tooltip" hidden></div>`;
    this.svgHost = el.querySelector('.chart-svg') as HTMLElement;
    this.tip = el.querySelector('.chart-tip') as HTMLElement;
    let dragging = false;
    el.addEventListener('pointerdown', (e) => {
      dragging = true;
      el.setPointerCapture(e.pointerId);
      this.opts.onPick(pickPly(e, this.svgHost, this.total));
    });
    el.addEventListener('pointermove', (e) => {
      const ply = pickPly(e, this.svgHost, this.total);
      if (dragging) this.opts.onPick(ply);
      this.queueTip(e.clientX, ply);
    });
    const end = () => {
      dragging = false;
    };
    el.addEventListener('pointerup', end);
    el.addEventListener('pointercancel', end);
    el.addEventListener('pointerleave', () => {
      if (this.tipFrame != null) cancelAnimationFrame(this.tipFrame);
      this.tipFrame = null;
      this.pendingTip = null;
      this.tip.hidden = true;
    });
    // Measure the actual drawing area after layout. Reading clientWidth/Height while
    // stepping through moves would flush the board and player bar changes mid-render.
    this.ro = new ResizeObserver(([entry]) => {
      this.w = Math.round(entry.contentRect.width);
      this.h = Math.round(entry.contentRect.height);
      if (this.lastState) this.update(this.lastState);
    });
    this.ro.observe(this.svgHost);
  }

  private ro: ResizeObserver;

  destroy(): void {
    if (this.tipFrame != null) cancelAnimationFrame(this.tipFrame);
    this.ro.disconnect();
  }

  protected lastState: AppState | null = null;
  protected describe: (ply: number) => string = () => '';

  private queueTip(x: number, ply: number): void {
    this.pendingTip = { x, ply };
    if (this.tipFrame != null) return;
    this.tipFrame = requestAnimationFrame(() => {
      this.tipFrame = null;
      const next = this.pendingTip;
      this.pendingTip = null;
      if (next) this.showTip(next.x, next.ply);
    });
  }

  protected showTip(clientX: number, ply: number): void {
    const text = this.describe(ply);
    if (!text) {
      this.tip.hidden = true;
      return;
    }
    const r = this.el.getBoundingClientRect();
    this.tip.textContent = text;
    this.tip.hidden = false;
    const x = Math.max(8, Math.min(r.width - this.tip.offsetWidth - 8, clientX - r.left - this.tip.offsetWidth / 2));
    this.tip.style.left = `${x}px`;
  }

  protected x(ply: number): number {
    return this.total === 0 ? 0 : (ply / this.total) * this.w;
  }

  protected moveCursor(ply: number): void {
    if (!this.cursor) return;
    this.cursor.setAttribute('transform', `translate(${this.x(ply).toFixed(1)} 0)`);
  }

  abstract update(s: AppState): void;
}

/** Eval graph: white area under the white-POV curve, class dots, shared cursor, scrubbing. */
export class EvalGraph extends Chart {
  private cloudPreview: AppState['cloudPreview'] | null = null;
  private positionPreviews: AppState['positionPreviews'] | null = null;

  update(s: AppState): void {
    this.lastState = s;
    if (!s.bundle) return;
    const { w, h } = this;
    if (w < 10 || h < 10) return;
    const analysis = s.bundle.analysis;
    this.total = totalPlies(s);
    const spoiler = isSpoilerHidden(s);
    const key = `${documentLanguage()}|${s.gameId}|${analysisRev(analysis)}|${w}|${h}|${s.settings.cloud_evals}|${s.guess?.uci === null}|${spoiler}|${JSON.stringify(s.settings.class_labels)}`;
    const graded = hasEngineAnalysis(s.bundle);
    const cloud = graded ? null : s.cloudPreview;
    const local = graded ? null : s.positionPreviews;
    if (key !== this.key || cloud !== this.cloudPreview || local !== this.positionPreviews) {
      this.key = key;
      this.cloudPreview = cloud;
      this.positionPreviews = local;
      this.build(s, w, h);
    }
    this.moveCursor(this.cursorPly(s));
  }

  private cursorPly(s: AppState): number {
    return s.retry && s.retry.status !== 'solved' ? s.retry.ply - 1 : s.ply;
  }

  private build(s: AppState, w: number, h: number): void {
    const spoiler = isSpoilerHidden(s);
    if (!s.bundle || !hasEngineAnalysis(s.bundle) || s.guess?.uci === null || spoiler) {
      const hidden = s.guess?.uci === null || spoiler;
      const scores = Array.from({ length: this.total + 1 }, (_, ply) => hidden ? null : previewScoreAt(s, ply));
      const points = scores.map((score, ply) => score
        ? { x: this.x(ply), y: 4 + (1 - scoreToWinPct(score.score) / 100) * (h - 8) } : null);
      const path = points.map((point, ply) => point
        ? `${points[ply - 1] ? 'L' : 'M'}${point.x},${point.y}` : '').join(' ');
      const dots = points.map((point) => point
        ? `<circle class="g-preview-dot" cx="${point.x}" cy="${point.y}" r="3"/>` : '').join('');
      const label = spoiler ? tr('summary.spoilerHidden') : hidden ? tr('summary.evaluationHidden') : dots ? tr('summary.positionEvaluations') : tr('summary.noEvaluation');
      this.describe = (ply) => {
        const result = scores[ply];
        return result ? `${result.source} · ${formatScore(result.score)}` : '';
      };
      this.svgHost.innerHTML = `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${label}">
        <rect class="g-bg" width="${w}" height="${h}" rx="6"/>
        ${dots ? `<line class="g-mid" x1="0" x2="${w}" y1="${h / 2}" y2="${h / 2}"/>
          <path class="g-line" d="${path}"/>${dots}`
          : `<text class="c-axis" x="12" y="${Math.max(18, h / 2)}">${label}</text>`}
        ${isReplayHidden(s) ? '' : `<g class="g-cursor"><line x1="0" x2="0" y1="0" y2="${h}"/></g>`}
      </svg>`;
      this.cursor = this.svgHost.querySelector('.g-cursor');
      return;
    }
    const series = whiteSeries(s);
    const plies = s.bundle!.analysis.plies;
    const small = h < 64;
    const pad = small ? 3 : 6;
    const yOf = (pct: number) => pad + (1 - pct / 100) * (h - pad * 2);
    const pts = series.map((v, i) => `${this.x(i).toFixed(1)},${yOf(v).toFixed(1)}`);
    const line = `M${pts.join(' L')}`;
    const area = `${line} L${w},${h} L0,${h} Z`;
    const starts = s.bundle!.analysis.phase_starts.filter((p): p is number => p != null);
    const ticks = starts
      .map((p) => `<line class="g-phase" x1="${this.x(p - 1).toFixed(1)}" x2="${this.x(p - 1).toFixed(1)}" y1="0" y2="${h}"/>`)
      .join('');
    const dots =
      this.opts.dots === false
        ? ''
        : plies
            .filter((p) => isKeyClass(p.class))
            .map((p) => {
              const v = series[p.ply] ?? 50;
              return `<circle class="g-dot" cx="${this.x(p.ply).toFixed(1)}" cy="${yOf(v).toFixed(1)}" r="${small ? 3.4 : 4.6}" fill="var(--c-${p.class})"/>`;
            })
            .join('');
    this.describe = (ply) => {
      if (ply === 0) return tr('summary.startPosition');
      const p = plies[ply - 1];
      if (!p) return '';
      return `${moveLabel(p)} · ${classLabel(s.settings, p.class)} · ${formatScore(toWhitePov(p.score_after, p.color))}`;
    };
    this.svgHost.innerHTML = `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${tr('summary.graphDescription')}">
      <rect class="g-bg" width="${w}" height="${h}" rx="6"/>
      <path class="g-area" d="${area}"/>
      <line class="g-mid" x1="0" x2="${w}" y1="${h / 2}" y2="${h / 2}"/>
      ${ticks}
      <path class="g-halo" d="${line}"/>
      <path class="g-line" d="${line}"/>
      ${dots}
      <g class="g-cursor"><line x1="0" x2="0" y1="0" y2="${h}"/></g>
    </svg>`;
    this.cursor = this.svgHost.querySelector('.g-cursor');
  }
}

/** Clock strip: both clocks over the same move axis, pressure tint and the even-pace line. */
export class ClockStrip extends Chart {
  update(s: AppState): void {
    this.lastState = s;
    if (!s.bundle) return;
    const game = s.bundle.game;
    // It draws the whole game: who ran short of time, when, and how long the game lasted.
    const available = hasClockData(game) && !isReplayHidden(s);
    this.el.classList.toggle('is-empty', !available);
    if (!available) return;
    const { w, h } = this;
    if (w < 10 || h < 10) return;
    this.total = totalPlies(s);
    const key = `${documentLanguage()}|${s.gameId}|${analysisRev(s.bundle.analysis)}|${w}|${h}|${s.layout.mode}`;
    if (key !== this.key) {
      this.key = key;
      this.build(s, game, w, h);
    }
    this.moveCursor(s.retry && s.retry.status !== 'solved' ? s.retry.ply - 1 : s.ply);
  }

  private build(s: AppState, game: Game, w: number, h: number): void {
    const small = h < 40;
    const pad = small ? 3 : 8;
    // The legend has a row of its own above the lines.
    const head = small ? pad : 20;
    const top = game.time_control.initial_ms * 1.02;
    const y = (ms: number) => head + (1 - Math.max(0, Math.min(ms, top)) / top) * (h - pad - head);
    const plies = s.bundle!.analysis.plies;
    const init = game.time_control.initial_ms;
    const side = (parity: 0 | 1) => {
      const pts = [`0,${y(init).toFixed(1)}`];
      for (const m of game.moves) {
        if (m.clock_ms == null || (m.ply % 2 === 1 ? 0 : 1) !== parity) continue;
        pts.push(`${this.x(m.ply).toFixed(1)},${y(m.clock_ms).toFixed(1)}`);
      }
      return `M${pts.join(' L')}`;
    };
    const pace = Array.from({ length: this.total + 1 }, (_, i) => `${this.x(i).toFixed(1)},${y(evenPaceRemaining(game, i)).toFixed(1)}`);
    const y60 = y(60_000);
    const y10 = y(10_000);
    const flags = plies
      .filter((p) => p.pressure === 'scramble' || p.pressure === 'forced')
      .slice(0, 1)
      .map((p) => `<line class="c-onset" x1="${this.x(p.ply)}" x2="${this.x(p.ply)}" y1="0" y2="${h}"/>`)
      .join('');
    this.describe = (ply) => {
      if (ply === 0) return tr('summary.bothClocks', { value: formatClock(init) });
      const m = game.moves[ply - 1];
      const p = plies[ply - 1] as PlyAnalysis | undefined;
      if (!m) return '';
      return p ? tr('summary.moveTimeLeft', { value: moveLabel(p), value2: formatClock(m.clock_ms) }) : tr('summary.timeLeft', { san: m.san, value: formatClock(m.clock_ms) });
    };
    const legend = small
      ? ''
      : `<g class="c-legend"><circle cx="${w - 200}" cy="10" r="3.2" class="c-dot-w"/><text x="${w - 193}" y="14">${tr('summary.white')}</text><circle cx="${w - 128}" cy="10" r="3.2" class="c-dot-b"/><text x="${w - 121}" y="14">${tr('summary.black')}</text><line x1="${w - 68}" x2="${w - 56}" y1="10" y2="10" class="c-pace-key"/><text x="${w - 52}" y="14">${tr('summary.evenPace')}</text></g>`;
    const labels = small
      ? ''
      : `<text class="c-axis" x="6" y="${(pad + 9).toFixed(0)}">${formatClock(init)}</text><text class="c-axis" x="6" y="${h - 4}">0:00</text>`;
    this.svgHost.innerHTML = `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${tr('summary.clockDescription')}">
      <rect class="c-bg" width="${w}" height="${h}" rx="6"/>
      <rect class="c-low" x="0" y="${y60.toFixed(1)}" width="${w}" height="${Math.max(0, h - y60).toFixed(1)}"/>
      <rect class="c-scramble" x="0" y="${y10.toFixed(1)}" width="${w}" height="${Math.max(0, h - y10).toFixed(1)}"/>
      <path class="c-pace" d="M${pace.join(' L')}"/>
      <path class="c-line c-w" d="${side(0)}"/>
      <path class="c-line c-b" d="${side(1)}"/>
      ${flags}${labels}${legend}
      <g class="g-cursor"><line x1="0" x2="0" y1="0" y2="${h}"/></g>
    </svg>`;
    this.cursor = this.svgHost.querySelector('.g-cursor');
  }
}

export type { MoveClass };
