import { describe, expect, it } from 'vitest';
import type { Series } from '../data/insightsTypes';
import { drawLineChart, drawSkillRadar, intervalBar, nearestPoint, niceTicks, pickHighlight, timeTicks, toggleHighlight } from './insightsCharts';

const DAY = 86_400_000;
const T0 = Date.UTC(2026, 0, 1);

function series(speed: string, n: number, base = 70): Series {
  return {
    speed,
    points: Array.from({ length: n }, (_, i) => ({ game_id: `${speed}-${i}`, t: T0 + i * 3 * DAY, value: base + (i % 7), rolling: base + 3 })),
  };
}

describe('niceTicks', () => {
  it('returns round numbers inside the range', () => {
    expect(niceTicks(0, 100, 5)).toEqual([0, 20, 40, 60, 80, 100]);
    const t = niceTicks(71.3, 88.9, 5);
    expect(t.every((v) => v >= 71.3 && v <= 88.9)).toBe(true);
    expect(t.length).toBeGreaterThanOrEqual(3);
  });
  it('handles a flat range', () => {
    expect(niceTicks(5, 5, 5)).toEqual([5]);
  });
});

describe('timeTicks', () => {
  it('keeps daily ticks at local midnight across autumn clock changes', () => {
    const ticks = timeTicks(+new Date(2026, 9, 23), +new Date(2026, 10, 4), 16);
    expect(ticks.every(({ t }) => new Date(t).getHours() === 0)).toBe(true);
    expect(new Set(ticks.map(({ label }) => label)).size).toBe(ticks.length);
  });

  it('labels months across a year and the year on January', () => {
    const ticks = timeTicks(T0 + 20 * DAY, T0 + 400 * DAY, 6);
    expect(ticks.length).toBeGreaterThan(1);
    expect(ticks.length).toBeLessThanOrEqual(6);
    expect(ticks.some((t) => /^\d{4}$/.test(t.label))).toBe(true);
  });
  it('labels days over a short span', () => {
    const ticks = timeTicks(T0, T0 + 10 * DAY, 5);
    expect(ticks[0]?.label).toMatch(/^\d+ [A-Z][a-z]{2}$/);
  });
});

describe('drawLineChart', () => {
  it('draws every series and returns x-sorted hit points for the active series', () => {
    const draw = drawLineChart([series('blitz', 30), series('rapid', 10, 80)], {
      width: 600,
      height: 220,
      fmtY: (v) => String(Math.round(v)),
      label: 'Accuracy',
      active: 'blitz',
    });
    expect(draw.svg).toContain('data-series="blitz"');
    expect(draw.svg).toContain('data-series="rapid"');
    expect(draw.svg).toContain('is-muted');
    expect(draw.points).toHaveLength(30);
    for (let i = 1; i < draw.points.length; i++) expect((draw.points[i] as { x: number }).x).toBeGreaterThanOrEqual((draw.points[i - 1] as { x: number }).x);
    for (const p of draw.points) {
      expect(p.x).toBeGreaterThanOrEqual(draw.plot.left - 0.01);
      expect(p.x).toBeLessThanOrEqual(draw.plot.right + 0.01);
      expect(p.y).toBeGreaterThanOrEqual(draw.plot.top - 0.01);
      expect(p.y).toBeLessThanOrEqual(draw.plot.bottom + 0.01);
    }
  });

  it('without an active series, emphasises every line and makes all points inspectable', () => {
    const draw = drawLineChart([series('blitz', 30), series('rapid', 10, 80)], { width: 600, height: 220, fmtY: String, label: 'x', active: '' });
    expect(draw.svg).not.toContain('is-muted');
    expect(draw.points).toHaveLength(40);
    expect(new Set(draw.points.map((p) => p.series))).toEqual(new Set(['blitz', 'rapid']));
  });

  it('uses the frame width it is given, so a resize redraws at the new width', () => {
    const a = drawLineChart([series('blitz', 20)], { width: 360, height: 200, fmtY: String, label: 'x' });
    const b = drawLineChart([series('blitz', 20)], { width: 900, height: 200, fmtY: String, label: 'x' });
    expect(a.svg).toContain('width="360"');
    expect(b.svg).toContain('width="900"');
    expect(b.plot.right - b.plot.left).toBeGreaterThan(a.plot.right - a.plot.left);
  });

  it('an empty series gives an empty, labelled chart', () => {
    const d = drawLineChart([], { width: 300, height: 160, fmtY: String, label: 'Accuracy' });
    expect(d.points).toEqual([]);
    expect(d.svg).toContain('no data');
  });
});

describe('speed highlight', () => {
  const all = [series('bullet', 5), series('blitz', 30), series('rapid', 10)];

  it('opens on the speed with the most points and falls back to it when the chosen one is gone', () => {
    expect(pickHighlight(all, null)).toBe('blitz');
    expect(pickHighlight(all, 'daily')).toBe('blitz');
    expect(pickHighlight(all, 'rapid')).toBe('rapid');
    expect(pickHighlight([], null)).toBe('');
  });

  it('keeps the lines of two platforms in one speed apart', () => {
    const both = [{ ...series('rapid', 30), platform: 'chesscom' as const }, { ...series('rapid', 12, 80), platform: 'lichess' as const }];
    expect(pickHighlight(both, null)).toBe('rapid:chesscom');
    expect(pickHighlight(both, 'rapid:lichess')).toBe('rapid:lichess');
    const draw = drawLineChart(both, { width: 600, height: 220, fmtY: String, label: 'x', active: 'rapid:lichess' });
    expect(new Set(draw.points.map((p) => p.series))).toEqual(new Set(['rapid:lichess']));
    expect(draw.svg.match(/stroke-dasharray/g)).toHaveLength(1);
  });

  it('choosing the highlighted speed again clears it, and a reload keeps it cleared', () => {
    expect(toggleHighlight('blitz', 'rapid')).toBe('rapid');
    const cleared = toggleHighlight('rapid', 'rapid');
    expect(cleared).toBe('');
    expect(pickHighlight(all, cleared)).toBe('');
    expect(toggleHighlight(cleared, 'rapid')).toBe('rapid');
  });
});

describe('nearestPoint', () => {
  const draw = drawLineChart([series('blitz', 40)], { width: 800, height: 200, fmtY: String, label: 'x' });
  it('finds the closest point to a pixel x', () => {
    const target = draw.points[17] as { x: number; gameId: string };
    expect(nearestPoint(draw.points, target.x + 1)?.gameId).toBe(target.gameId);
    expect(nearestPoint(draw.points, -50)?.gameId).toBe((draw.points[0] as { gameId: string }).gameId);
    expect(nearestPoint(draw.points, 5000)?.gameId).toBe((draw.points[39] as { gameId: string }).gameId);
    expect(nearestPoint([], 10)).toBeNull();
  });
});

describe('intervalBar', () => {
  it('centres the zero line and keeps the dot inside the interval', () => {
    const html = intervalBar(-0.2, -0.35, -0.05);
    expect(html).toContain('left:50%');
    const dot = Number(/ci-dot" style="left:([\d.]+)%/.exec(html)?.[1]);
    expect(dot).toBeLessThan(50);
  });
});

describe('drawSkillRadar', () => {
  it('draws 5 axes, peer cohort overlay, and axis dots', () => {
    const svg = drawSkillRadar(
      [
        { label: 'Openings', score: 72, cohort_score: 50 },
        { label: 'Tactics', score: 58, cohort_score: 50 },
        { label: 'Blunder Control', score: 45, cohort_score: 50 },
        { label: 'Conversion', score: 61, cohort_score: 50 },
        { label: 'Clock', score: null, cohort_score: 50 },
      ],
      '1400–1600',
    );
    expect(svg).toContain('class="dna-svg"');
    expect(svg).toContain('class="dna-cohort"');
    expect(svg).toContain('class="dna-poly"');
    expect(svg.match(/class="dna-dot"/g)).toHaveLength(4);
    expect(svg).toContain('Openings');
    expect(svg).toContain('Clock');
    expect(svg).toContain('compared to typical 1400–1600s');
  });
});
