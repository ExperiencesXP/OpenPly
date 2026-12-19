import { DEFAULT_PAUSE_TYPES, type Color, type GameAnalysis, type KeyMoveFor, type MoveClass, type PauseType, type PlyPosition } from '../data/types';
import { trickyMoves } from './risky';

export interface NavFilter {
  cls: MoveClass | 'tricky';
  color: Color | null;
}

/** Explicit Summary tours override the configured stops and side until cleared. */
export function navTargets(
  analysis: GameAnalysis,
  filter: NavFilter | null,
  keyFor: KeyMoveFor,
  userColor: Color | null,
  types: readonly PauseType[] = DEFAULT_PAUSE_TYPES,
  positions: PlyPosition[] = [],
): number[] {
  const selected = new Set<MoveClass | PauseType>(filter ? [filter.cls] : types);
  const tricky = selected.has('tricky') ? trickyMoves(analysis.plies, positions) : null;
  const bookEnd = selected.has('book_end') ? analysis.plies.findLast((p) => p.class === 'book') : null;
  return analysis.plies
    .filter((p) => {
      if (!selected.has(p.class) && p !== bookEnd && !tricky?.has(p.ply)) return false;
      if (filter) return !filter.color || p.color === filter.color;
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
