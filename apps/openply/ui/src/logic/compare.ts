import { Chess } from 'chess.js';
import { playUci } from '../data/chessutil';
import type { MoveClass, PositionEvaluation, ReviewBundle, Score } from '../data/types';
import { toWhitePov } from './evalmath';
import { clampPly } from './nav';

export interface CandidateLine {
  id: string;
  kind: 'played' | 'engine';
  label: string;
  rank: number | null;
  uci: string;
  san: string;
  /** White-POV score after the candidate move (or line evaluation). */
  score: Score | null;
  cls: MoveClass | null;
  /** Position FENs: fens[0] is the root before the candidate move, fens[i] is after i moves. */
  fens: string[];
  ucis: string[];
  sans: string[];
  /** Independent playback cursor for this candidate line (0..ucis.length). */
  idx: number;
}

export interface CompareState {
  ply: number;
  rootFen: string;
  activeId: string;
  candidates: CandidateLine[];
}

function expandLine(rootFen: string, ucis: string[]): { fens: string[]; ucis: string[]; sans: string[] } {
  const fens = [rootFen];
  const played: string[] = [];
  const sans: string[] = [];
  let chess = new Chess(rootFen);
  for (const uci of ucis) {
    const res = playUci(chess.fen(), uci);
    if (!res) break;
    chess = res.chess;
    fens.push(chess.fen());
    played.push(uci);
    sans.push(res.move.san);
  }
  return { fens, ucis: played, sans };
}

/**
 * Build side-by-side candidate lines (the played move + engine alternatives) from the same root
 * position, each with its own independent playback cursor.
 */
export function buildCompareState(
  bundle: ReviewBundle,
  ply: number,
  preview?: PositionEvaluation | null,
): CompareState | null {
  const hasMoves = bundle.positions.length > 0;
  if (!hasMoves) return null;
  const targetPly = ply >= 1 ? Math.min(ply, bundle.positions.length) : 1;
  const pos = bundle.positions[targetPly - 1];
  if (!pos) return null;

  const rootFen = pos.fen_before;
  const turn = rootFen.split(' ')[1] === 'b' ? 'b' : 'w';
  const analysisPly = bundle.analysis.plies[targetPly - 1] ?? null;
  const candidates: CandidateLine[] = [];

  // 1. Played continuation from the game (when ply >= 1 and a game move exists).
  if (ply >= 1 && analysisPly) {
    const gameUcis = bundle.game.moves.slice(targetPly - 1, targetPly + 7).map((m) => m.uci);
    const expanded = expandLine(rootFen, gameUcis);
    const isBest = analysisPly.best_uci === analysisPly.uci;
    if (expanded.ucis.length > 0) {
      candidates.push({
        id: 'played',
        kind: 'played',
        label: isBest ? 'Played · Best' : 'Played',
        rank: null,
        uci: analysisPly.uci,
        san: analysisPly.san,
        score: toWhitePov(analysisPly.score_after, analysisPly.color),
        cls: analysisPly.class,
        ...expanded,
        idx: 1,
      });
    }
  }

  // 2. Engine alternatives from stored bundle lines or live preview evaluation.
  const rawLines = pos.lines.length > 0
    ? pos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv }))
    : (preview?.lines ?? []).map((l) => ({ uci: l.uci, score: l.score, pv: l.pv }));

  rawLines.forEach((line, index) => {
    const ucis = (line.pv.length > 0 ? line.pv : [line.uci]).slice(0, 8);
    const expanded = expandLine(rootFen, ucis);
    if (expanded.ucis.length === 0) return;
    const isPlayedMove = ply >= 1 && analysisPly?.uci === line.uci;
    // Keep engine #1 even if it matches the played move only when there are no other alternatives or
    // when its PV diverges from the game continuation; otherwise label clearly.
    const sameContinuation =
      isPlayedMove &&
      candidates[0] &&
      expanded.ucis.every((u, i) => candidates[0]!.ucis[i] === u);
    if (sameContinuation) return;
    candidates.push({
      id: `engine-${index + 1}`,
      kind: 'engine',
      label: index === 0 ? 'Engine #1 (Best)' : `Engine #${index + 1}`,
      rank: index + 1,
      uci: line.uci,
      san: expanded.sans[0] ?? line.uci,
      score: toWhitePov(line.score, turn),
      cls: index === 0 ? 'best' : null,
      ...expanded,
      idx: Math.min(1, expanded.ucis.length),
    });
  });

  if (candidates.length === 0) return null;
  return {
    ply: ply >= 1 ? targetPly : 0,
    rootFen,
    activeId: candidates[0]!.id,
    candidates,
  };
}

export function activeCandidate(state: CompareState): CandidateLine {
  return state.candidates.find((c) => c.id === state.activeId) ?? state.candidates[0]!;
}

export function selectCandidate(state: CompareState, id: string): CompareState {
  if (!state.candidates.some((c) => c.id === id)) return state;
  return { ...state, activeId: id };
}

export function stepCandidate(state: CompareState, id: string, delta: number): CompareState {
  const candidates = state.candidates.map((c) => {
    if (c.id !== id) return c;
    return { ...c, idx: clampPly(c.idx + delta, c.ucis.length) };
  });
  return { ...state, activeId: id, candidates };
}

export function jumpCandidate(state: CompareState, id: string, idx: number): CompareState {
  const candidates = state.candidates.map((c) => {
    if (c.id !== id) return c;
    return { ...c, idx: clampPly(idx, c.ucis.length) };
  });
  return { ...state, activeId: id, candidates };
}
