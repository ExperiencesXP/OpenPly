import type { PlyPosition } from '../data/types';
import { scoreToEp } from './evalmath';

export type RetryVerdict = 'best' | 'good' | 'wrong';

/** An alternative within this many expected points of the best move also solves the drill. */
export const RETRY_ACCEPT_EP = 0.02;

/**
 * Compare an attempt with the engine's answer. The comparison is on the FULL UCI string, so a
 * promotion to a queen (`e7e8q`) is not the same answer as a promotion to a knight (`e7e8n`),
 * and a pawn move to the last rank without a promotion piece never matches.
 */
export function evaluateRetry(
  attemptUci: string,
  bestUci: string | null,
  lines: PlyPosition['lines'],
): RetryVerdict {
  const attempt = attemptUci.toLowerCase();
  if (bestUci && attempt === bestUci.toLowerCase()) return 'best';
  const top = lines[0];
  if (!top) return 'wrong';
  const topEp = scoreToEp(top.score);
  const alt = lines.find((l) => l.uci.toLowerCase() === attempt);
  if (alt && topEp - scoreToEp(alt.score) <= RETRY_ACCEPT_EP) return 'good';
  return 'wrong';
}

/** Square to highlight as the hint after a failed try: where the best move starts. */
export function retryHint(bestUci: string | null): string | null {
  return bestUci && bestUci.length >= 4 ? bestUci.slice(0, 2) : null;
}

/** True when a pawn move needs a promotion piece before it can be compared. */
export function needsPromotion(
  piece: 'p' | 'n' | 'b' | 'r' | 'q' | 'k',
  color: 'w' | 'b',
  to: string,
): boolean {
  return piece === 'p' && ((color === 'w' && to[1] === '8') || (color === 'b' && to[1] === '1'));
}
