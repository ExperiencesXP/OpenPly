import type { ArchiveExplorer } from '../data/appTypes';
import type { PlyAnalysis, PlyPosition } from '../data/types';
import { scoreToEp } from './evalmath';

/** Tricky is a practical-chances annotation. It never replaces a grade or affects accuracy. */
export interface TrickyMove {
  ply: number;
  refutationSan: string;
  refutationUci: string;
  /** Opponent's expected points with best play, and the cost of the next-best reply. */
  bestEp: number;
  trapGap: number;
  /** A game that stopped here has no reply to judge. */
  found: boolean | null;
}

const GOOD_REPLY_EP = 0.05;
const MIN_TRAP_GAP = 0.10;
const DECIDED_EP = 0.95;
const ELIGIBLE = new Set(['good', 'inaccuracy', 'mistake']);

/** Use display EP throughout. The next position's engine scores are already opponent POV. */
export function trickyMove(p: PlyAnalysis, reply: PlyPosition | null, replyPly: PlyAnalysis | null): TrickyMove | null {
  if (!ELIGIBLE.has(p.class) || !reply || reply.ply !== p.ply + 1 || reply.lines.length < 2) return null;
  // Exclude positions already decided before the try, and hopeless positions after it.
  if (p.ep_before <= 0.05 || p.ep_before >= DECIDED_EP) return null;

  // MultiPV may arrive out of order. Count distinct replies, not alternate continuations.
  const lines = reply.lines.map((line) => ({ line, ep: scoreToEp(line.score) })).sort((a, b) => b.ep - a.ep);
  const { line: top, ep: bestEp } = lines[0]!;
  const second = lines.find(({ line }) => line.uci !== top.uci);
  if (!second || bestEp >= DECIDED_EP) return null;
  const trapGap = bestEp - second.ep;
  // If the runner-up is outside the good band, every lower reply is too.
  if (!Number.isFinite(trapGap) || trapGap <= GOOD_REPLY_EP || trapGap + Number.EPSILON < MIN_TRAP_GAP) return null;
  return {
    ply: p.ply,
    refutationSan: top.pv_san[0] ?? top.uci,
    refutationUci: top.uci,
    bestEp,
    trapGap,
    found: replyPly?.ply === reply.ply ? replyPly.uci === top.uci : null,
  };
}

export function trickyMoves(plies: PlyAnalysis[], positions: PlyPosition[]): Map<number, TrickyMove> {
  const byPly = new Map(positions.map((pos) => [pos.ply, pos]));
  const out = new Map<number, TrickyMove>();
  for (const p of plies) {
    const move = trickyMove(p, byPly.get(p.ply + 1) ?? null, plies[p.ply] ?? null);
    if (move) out.set(p.ply, move);
  }
  return out;
}

// Preserve the original helpers for existing callers.
export { trickyMove as riskyMove, trickyMoves as riskyMoves };

export interface ReplySample {
  source: 'Archive' | 'Lichess';
  missed: number;
  total: number;
}

/** Count replies, not outcomes. Exclude the reviewed game and positions with no next move. */
export function replySamples(data: ArchiveExplorer, gameId: string, refutation: string): ReplySample[] {
  const samples: ReplySample[] = [];
  let total = 0;
  let missed = 0;
  for (const move of data.moves) {
    const n = move.games - Number(move.game_ids.includes(gameId));
    total += n;
    if (move.uci !== refutation) missed += n;
  }
  if (total) samples.push({ source: 'Archive', missed, total });

  const remote = data.cached_lichess;
  if (remote) {
    const games = remote.white + remote.draws + remote.black;
    const best = remote.moves.find((m) => m.uci === refutation);
    const listed = remote.moves.reduce((sum, m) => sum + m.white + m.draws + m.black, 0);
    // Explorer can truncate the list. An omitted reply may have been played.
    if (games > 0 && (best || listed === games)) {
      const found = best ? best.white + best.draws + best.black : 0;
      samples.push({ source: 'Lichess', missed: games - found, total: games });
    }
  }
  return samples;
}
