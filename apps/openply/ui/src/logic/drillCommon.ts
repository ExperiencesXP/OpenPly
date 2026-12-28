import { Chess, type Move } from 'chess.js';
import type { Color, Score } from '../data/types';

/** Convert a UCI move string into SAN + resulting FEN using chess.js. */
export function uciToMove(chess: Chess, uci: string): Move | null {
  const clean = uci.trim().toLowerCase();
  if (!/^[a-h][1-8][a-h][1-8][qrbn]?$/.test(clean)) return null;
  const from = clean.slice(0, 2);
  const to = clean.slice(2, 4);
  const promotion = clean[4] as 'q' | 'r' | 'b' | 'n' | undefined;
  try {
    return chess.move({ from, to, promotion });
  } catch {
    return null;
  }
}

/** Static material + terminal evaluation in White's POV for offline fallback. */
export function heuristicWhiteScore(fen: string): Score {
  const chess = new Chess(fen);
  if (chess.isCheckmate()) {
    return chess.turn() === 'w' ? { kind: 'mate', value: -1 } : { kind: 'mate', value: 1 };
  }
  if (chess.isDraw() || chess.isStalemate() || chess.isInsufficientMaterial()) {
    return { kind: 'cp', value: 0 };
  }
  const values: Record<string, number> = { p: 100, n: 320, b: 330, r: 500, q: 900, k: 0 };
  let cp = 0;
  for (const row of chess.board()) {
    for (const sq of row) {
      if (!sq) continue;
      const v = values[sq.type] ?? 0;
      cp += sq.color === 'w' ? v : -v;
    }
  }
  return { kind: 'cp', value: cp };
}

/** Convert a White-POV score to centipawns (clamping mate to +/- 1000 cp for loss math). */
export function scoreToClampedCp(score: Score): number {
  if (score.kind === 'mate') return score.value > 0 ? 1000 : score.value < 0 ? -1000 : 0;
  return Math.max(-1000, Math.min(1000, score.value));
}

/** Mover-POV score from a White-POV score. */
export function fromWhitePov(white: Score, color: Color): Score {
  return color === 'w' ? white : { kind: white.kind, value: -white.value };
}
