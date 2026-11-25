import type { PrincipleExample, PrincipleInsight, PrincipleTrend } from './insightsTypes';
import { PRINCIPLE_IDS, PRINCIPLE_LABELS, type PrincipleResult } from './types';

/**
 * Browser-preview aggregation of the eight principles over the preview archive. The numbers come
 * from the Rust engine's own results for the three fixture games (`fixtures/principles/*.json`);
 * only the summing, the halves and the lifecycle are repeated here, with the same cut-offs as
 * `openply_insights::principles`, so the screen can be designed without the desktop shell.
 */

const MIN_N = 20;
const MIN_HALF = 10;
const MIN_TREND_DELTA = 0.08;
const WEAKNESS_RATE = 0.2;
const STRENGTH_RATE = 0.05;
const STALE_AFTER_MS = 90 * 86_400_000;
const MAX_EXAMPLES = 3;

export interface PrincipleGameFact {
  id: string;
  t: number;
  /** The owner's eight results for this game. */
  principles: PrincipleResult[];
}

const rate = (violations: number, observations: number): number | null => (observations > 0 ? violations / observations : null);
const rank = (severity: 'lesson' | 'serious'): number => (severity === 'serious' ? 0 : 1);

/** `games` newest first. Empty when no game carries principle data. */
export function aggregatePreviewPrinciples(games: PrincipleGameFact[], referenceMs: number | null): PrincipleInsight[] {
  if (games.length === 0) return [];
  return PRINCIPLE_IDS.map((id) => {
    // Label, phase and rule are the engine's own words, carried in every result.
    const meta = games.flatMap((g) => g.principles).find((r) => r.id === id);
    const seen = games.flatMap((g) => {
      const p = g.principles.find((r) => r.id === id);
      return p && p.observations > 0 ? [{ g, p }] : [];
    });
    const sum = (list: typeof seen) => ({
      obs: list.reduce((n, x) => n + x.p.observations, 0),
      vio: list.reduce((n, x) => n + x.p.violations.length, 0),
    });
    const total = sum(seen);
    const split = Math.ceil(seen.length / 2);
    const recent = sum(seen.slice(0, split));
    const previous = sum(seen.slice(split));
    const violationRate = rate(total.vio, total.obs);
    const recentRate = rate(recent.vio, recent.obs);
    const previousRate = rate(previous.vio, previous.obs);
    const enough = total.obs >= MIN_N;
    const kind = violationRate != null && enough && violationRate >= WEAKNESS_RATE ? 'weakness' : violationRate != null && enough && violationRate <= STRENGTH_RATE ? 'strength' : 'observation';
    let trend: PrincipleTrend | null = null;
    if (recentRate != null && previousRate != null && recent.obs >= MIN_HALF && previous.obs >= MIN_HALF) {
      trend = previousRate - recentRate >= MIN_TREND_DELTA ? 'improving' : recentRate - previousRate >= MIN_TREND_DELTA ? 'worsening' : 'steady';
    }
    const newest = seen.reduce<number | null>((m, x) => (m == null || x.g.t > m ? x.g.t : m), null);
    const resolved = previous.obs >= MIN_N && previousRate != null && previousRate >= WEAKNESS_RATE && recent.obs >= MIN_HALF && recentRate != null && recentRate <= WEAKNESS_RATE / 2;
    const status = resolved
      ? 'resolved'
      : seen.length > 0 && newest != null && referenceMs != null && referenceMs - newest > STALE_AFTER_MS
        ? 'stale'
        : enough
          ? 'established'
          : 'emerging';
    const picks = seen
      .flatMap(({ g, p }) => {
        const best = [...p.violations].sort((a, b) => rank(a.severity) - rank(b.severity) || b.ep_loss - a.ep_loss || a.ply - b.ply)[0];
        return best ? [{ g, v: best }] : [];
      })
      .sort((a, b) => rank(a.v.severity) - rank(b.v.severity) || b.v.ep_loss - a.v.ep_loss || b.g.t - a.g.t || a.g.id.localeCompare(b.g.id));
    const examples: PrincipleExample[] = picks.slice(0, MAX_EXAMPLES).map(({ g, v }) => ({
      game_id: g.id,
      ply: v.ply,
      san: v.san,
      title: v.title,
      explanation: v.explanation,
      started_at: g.t,
    }));
    return {
      id,
      label: PRINCIPLE_LABELS[id],
      phase: meta?.phase ?? 'middlegame',
      rule: meta?.rule ?? '',
      games: seen.length,
      observations: total.obs,
      violations: total.vio,
      games_with_violations: seen.filter((x) => x.p.violations.length > 0).length,
      violation_rate: violationRate,
      recent_rate: recentRate,
      previous_rate: previousRate,
      recent_observations: recent.obs,
      previous_observations: previous.obs,
      kind,
      trend,
      status,
      examples,
    };
  });
}
