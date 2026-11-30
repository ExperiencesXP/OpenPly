import type { PlyAnalysis, PlyPosition } from '../data/types';
import { scoreToEp } from './evalmath';

/**
 * The optional "Risky" layer (review spec 3.2): a move the engine dislikes that still sets the
 * opponent a real problem. The spec's eventual source is a human reference database; until one
 * exists, OpenPly uses what the stored analysis already knows: after the move, the opponent had
 * exactly one good reply, and every other stored reply gave a clear part of it back.
 *
 * It is a practical-chances marker, never a grade: the class and accuracy are unchanged.
 */
export interface RiskyMove {
  ply: number;
  /** The one reply that kept the opponent's advantage. */
  refutationSan: string;
  refutationUci: string;
  /** Expected points the opponent lost with their next-best stored reply. */
  trapGap: number;
  /** Whether the opponent actually played the refutation. */
  found: boolean;
}

/** A reply within this many expected points of the opponent's best counts as good. */
const GOOD_REPLY_EP = 0.05;
/** The next-best reply must give back at least this much for the move to set a problem. */
const MIN_TRAP_GAP = 0.1;
const DUBIOUS = new Set(['inaccuracy', 'mistake']);

/**
 * `p` is the move; `reply` is the position after it (the opponent's move `p.ply + 1`) and
 * `replyPly` that move's analysis, when the game continued.
 */
export function riskyMove(p: PlyAnalysis, reply: PlyPosition | null, replyPly: PlyAnalysis | null): RiskyMove | null {
  if (!DUBIOUS.has(p.class) || !reply || reply.lines.length < 2) return null;
  const eps = reply.lines.map((l) => scoreToEp(l.score));
  const best = eps[0]!;
  const good = eps.filter((ep) => best - ep <= GOOD_REPLY_EP).length;
  if (good !== 1) return null;
  const trapGap = best - eps[1]!;
  if (trapGap < MIN_TRAP_GAP) return null;
  const top = reply.lines[0]!;
  return {
    ply: p.ply,
    refutationSan: top.pv_san[0] ?? top.uci,
    refutationUci: top.uci,
    trapGap,
    found: !!replyPly && replyPly.uci === top.uci,
  };
}

/** Every risky move in the game, by ply. */
export function riskyMoves(plies: PlyAnalysis[], positions: PlyPosition[]): Map<number, RiskyMove> {
  const byPly = new Map(positions.map((pos) => [pos.ply, pos]));
  const out = new Map<number, RiskyMove>();
  for (const p of plies) {
    const r = riskyMove(p, byPly.get(p.ply + 1) ?? null, plies[p.ply] ?? null);
    if (r) out.set(p.ply, r);
  }
  return out;
}
