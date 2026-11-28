import { playUci } from '../data/chessutil';
import type { Color, MoveClass, ReviewBundle } from '../data/types';

export interface SpoilerChoice {
  ply: number;
  color: Color;
  chosenUci: string;
  chosenSan: string;
  originalUci: string;
  originalSan: string;
  originalClass: MoveClass | null;
  bestUci: string | null;
  bestSan: string | null;
  matchedOriginal: boolean;
  matchedBest: boolean;
}

export interface SpoilerFreeState {
  side: Color | 'both';
  revealed: boolean;
  choices: Record<number, SpoilerChoice>;
}

export interface SpoilerSummary {
  total: number;
  matchedOriginal: number;
  matchedBest: number;
  rows: SpoilerChoice[];
}

export function isSpoilerHidden(state: { spoilerFree: SpoilerFreeState | null }): boolean {
  return Boolean(state.spoilerFree && !state.spoilerFree.revealed);
}

/**
 * Record the user's guessed move for the upcoming `ply` (1-based) in spoiler-free mode without
 * revealing grades or engine evaluations until `revealed` is set.
 */
export function recordSpoilerChoice(
  bundle: ReviewBundle,
  ply: number,
  chosenUci: string,
): SpoilerChoice | null {
  const move = bundle.game.moves[ply - 1];
  const pos = bundle.positions[ply - 1];
  if (!move || !pos) return null;

  const played = playUci(pos.fen_before, chosenUci);
  if (!played) return null;

  const an = bundle.analysis.plies[ply - 1] ?? null;
  const bestLine = pos.lines[0] ?? null;
  const bestUci = an?.best_uci ?? bestLine?.uci ?? null;
  const bestSan = bestLine?.pv_san[0]
    ?? (bestUci ? playUci(pos.fen_before, bestUci)?.move.san ?? bestUci : null);

  return {
    ply,
    color: pos.fen_before.split(' ')[1] === 'b' ? 'b' : 'w',
    chosenUci,
    chosenSan: played.move.san,
    originalUci: move.uci,
    originalSan: move.san,
    originalClass: an?.class ?? null,
    bestUci,
    bestSan,
    matchedOriginal: chosenUci === move.uci,
    matchedBest: bestUci != null && chosenUci === bestUci,
  };
}

export function summarizeSpoilerChoices(choices: Record<number, SpoilerChoice>): SpoilerSummary {
  const rows = Object.values(choices).sort((a, b) => a.ply - b.ply);
  const matchedOriginal = rows.filter((r) => r.matchedOriginal).length;
  const matchedBest = rows.filter((r) => r.matchedBest).length;
  return {
    total: rows.length,
    matchedOriginal,
    matchedBest,
    rows,
  };
}
