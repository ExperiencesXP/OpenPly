import type { PlyAnalysis } from '../data/types';
import { isPositiveClass } from '../data/types';
import { formatDecimal, t } from '../i18n';

/**
 * Whole-game context for one move's think time, which the coach's per-move time clause cannot
 * know: was this the side's longest think, and how did it compare with their usual pace?
 * Book and forced moves are left out of the pace, since they are not thinking moves.
 */
export interface ThinkFact {
  kind: 'longest' | 'top3' | 'rushed';
  text: string;
}

/** Thinks shorter than this are never called "longest": a 3 s game has no real long think. */
const MIN_LONG_MS = 5_000;
/** An error played this many times faster than the side's median think is called rushed. */
const RUSH_FACTOR = 4;
const MIN_THINKING_MOVES = 6;

function seconds(ms: number): string {
  return ms >= 60_000 ? `${Math.floor(ms / 60_000)}:${String(Math.round((ms % 60_000) / 1000)).padStart(2, '0')}` : t('coach.think.seconds', { n: formatDecimal(ms / 1000, ms < 10_000 ? 1 : 0) });
}

function median(xs: number[]): number {
  const s = xs.slice().sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m]! : (s[m - 1]! + s[m]!) / 2;
}

export function thinkFact(plies: PlyAnalysis[], ply: number): ThinkFact | null {
  const p = plies[ply - 1];
  if (!p || p.think_ms == null || p.class === 'book' || p.class === 'forced') return null;
  const side = t(p.color === 'w' ? 'insightsLabel.colour.white' : 'insightsLabel.colour.black');
  const thinks = plies
    .filter((q) => q.color === p.color && q.think_ms != null && q.class !== 'book' && q.class !== 'forced')
    .map((q) => ({ ply: q.ply, ms: q.think_ms! }));
  if (thinks.length < MIN_THINKING_MOVES) return null;

  const sorted = thinks.slice().sort((a, b) => b.ms - a.ms || a.ply - b.ply);
  const rank = sorted.findIndex((t) => t.ply === ply);
  if (p.think_ms >= MIN_LONG_MS && rank === 0) {
    return { kind: 'longest', text: t('coach.think.longest', { side }) };
  }
  if (p.think_ms >= MIN_LONG_MS && rank > 0 && rank < 3 && thinks.length >= 12) {
    return { kind: 'top3', text: t('coach.think.topThree', { side }) };
  }
  const usual = median(thinks.map((t) => t.ms));
  if (!isPositiveClass(p.class) && usual >= 2_000 && p.think_ms * RUSH_FACTOR <= usual) {
    return { kind: 'rushed', text: t('coach.think.rushed', { side, time: seconds(usual) }) };
  }
  return null;
}
