import { isKeyClass, type Color, type GameAnalysis, type KeyMoveFor, type MoveClass } from '../data/types';

export interface NavFilter {
  cls: MoveClass;
  color: Color | null;
}

/** Plies the "Next key move" button visits: the filter if one is active, else the key classes. */
export function navTargets(
  analysis: GameAnalysis,
  filter: NavFilter | null,
  keyFor: KeyMoveFor,
  userColor: Color | null,
): number[] {
  return analysis.plies
    .filter((p) => {
      if (filter) return p.class === filter.cls && (!filter.color || p.color === filter.color);
      if (!isKeyClass(p.class)) return false;
      if (keyFor === 'both' || !userColor) return true;
      return keyFor === 'me' ? p.color === userColor : p.color !== userColor;
    })
    .map((p) => p.ply);
}

/** First target after `ply` (wraps to null when there is none). */
export function nextTarget(targets: number[], ply: number): number | null {
  return targets.find((t) => t > ply) ?? null;
}

export function prevTarget(targets: number[], ply: number): number | null {
  for (let i = targets.length - 1; i >= 0; i--) {
    const t = targets[i] as number;
    if (t < ply) return t;
  }
  return null;
}

export function clampPly(ply: number, total: number): number {
  return Math.max(0, Math.min(total, ply));
}
