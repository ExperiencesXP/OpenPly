import type { PracticeMiniReview, PracticeMistake } from '../data/appTypes';
import type { Color, GameResult, MoveClass, MoveRecord, ReviewBundle, Score } from '../data/types';
import { toWhitePov } from './evalmath';

export interface PlayoutHalfMove {
  san: string;
  uci: string;
  fen: string;
  cls: MoveClass | null;
  ply: number;
}

export interface PlayoutComparisonRow {
  offset: number;
  moveLabel: string;
  original: PlayoutHalfMove | null;
  practice: PlayoutHalfMove | null;
  diverged: boolean;
}

export interface PlayoutComparison {
  fromPly: number;
  startFen: string;
  userColor: Color;
  firstDivergence: number | null;
  originalResult: GameResult;
  practiceResult: GameResult;
  originalEndScore: Score | null;
  practiceEndScore: Score | null;
  practiceAccuracy: number | null;
  practiceMistakes: PracticeMistake[];
  rows: PlayoutComparisonRow[];
}

function turnOf(fen: string): Color {
  return fen.split(' ')[1] === 'b' ? 'b' : 'w';
}

function moveNumOf(fen: string): number {
  const n = Number(fen.split(' ')[5] ?? 1);
  return Number.isFinite(n) && n >= 1 ? Math.floor(n) : 1;
}

function halfMoveLabel(startColor: Color, startMoveNum: number, offset: number): string {
  const isWhite = (startColor === 'w') === (offset % 2 === 0);
  const fullMove = startMoveNum + Math.floor((offset + (startColor === 'w' ? 0 : 1)) / 2);
  return isWhite ? `${fullMove}.` : `${fullMove}...`;
}

/**
 * Compare a completed Stockfish practice play-out starting from `fromPly` against the original
 * game's continuation from the same position.
 */
export function buildPlayoutComparison(
  bundle: ReviewBundle,
  fromPly: number,
  startFen: string,
  userColor: Color,
  practiceMoves: readonly MoveRecord[],
  practiceResult: GameResult,
  miniReview: PracticeMiniReview | null,
): PlayoutComparison {
  const origMoves = bundle.game.moves.slice(fromPly);
  const origAnalyses = bundle.analysis.plies.slice(fromPly);
  const practiceAnalyses = miniReview?.analysis?.plies ?? [];
  const startColor = turnOf(startFen);
  const startMoveNum = moveNumOf(startFen);

  const count = Math.max(origMoves.length, practiceMoves.length);
  const rows: PlayoutComparisonRow[] = [];
  let firstDivergence: number | null = null;
  let alreadyDiverged = false;

  for (let i = 0; i < count; i++) {
    const om = origMoves[i];
    const oa = origAnalyses[i];
    const pm = practiceMoves[i];
    const pa = practiceAnalyses[i];

    const diff = !om || !pm || om.uci !== pm.uci;
    if (diff && firstDivergence === null) firstDivergence = i;
    if (diff) alreadyDiverged = true;

    rows.push({
      offset: i,
      moveLabel: halfMoveLabel(startColor, startMoveNum, i),
      original: om
        ? {
            san: om.san,
            uci: om.uci,
            fen: om.fen_after,
            cls: oa?.class ?? null,
            ply: om.ply,
          }
        : null,
      practice: pm
        ? {
            san: pm.san,
            uci: pm.uci,
            fen: pm.fen_after,
            cls: pa?.class ?? null,
            ply: pm.ply,
          }
        : null,
      diverged: alreadyDiverged,
    });
  }

  const lastOrig = bundle.analysis.plies[bundle.analysis.plies.length - 1];
  const originalEndScore = lastOrig ? toWhitePov(lastOrig.score_after, lastOrig.color) : null;
  const lastPrac = practiceAnalyses[practiceAnalyses.length - 1];
  const practiceEndScore = lastPrac ? toWhitePov(lastPrac.score_after, lastPrac.color) : null;

  return {
    fromPly,
    startFen,
    userColor,
    firstDivergence,
    originalResult: bundle.game.result,
    practiceResult,
    originalEndScore,
    practiceEndScore,
    practiceAccuracy: miniReview?.accuracy ?? null,
    practiceMistakes: miniReview?.mistakes ?? [],
    rows,
  };
}
