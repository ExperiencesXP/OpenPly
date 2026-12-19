/**
 * Clock-restored conversion challenges extracted from thrown winning positions (`+3.0` or higher)
 * and auto-grading for completed attempts.
 */
import { Chess } from 'chess.js';
import type { ConversionChallenge, PracticeMiniReview } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Color, Game, GameAnalysis, GameResult, PlyAnalysis, ReviewBundle, Score } from '../data/types';
import { clocksAtPly } from './clock';
import { formatScore, toWhitePov } from './evalmath';
import { THROWN_EP, WINNING_EP } from './personal';

/** Minimum centipawn advantage (+3.00 pawns) for archive conversion challenges. */
export const MIN_CONVERSION_CP = 300;

/** Default fallback clock (3 minutes) if a source game had no %clk tags. */
export const DEFAULT_FALLBACK_CLOCK_MS = 180_000;

export function scoreBeforeCp(score: Score): number | null {
  if (score.kind === 'mate') return score.value > 0 ? 100_000 : null;
  return score.value >= MIN_CONVERSION_CP ? score.value : null;
}

/** True when a ply threw away a `+3.0` (or forced mate) winning advantage. */
export function isPlusThreeMissedWin(ply: PlyAnalysis): boolean {
  return ply.ep_before >= WINNING_EP && ply.ep_after < THROWN_EP && scoreBeforeCp(ply.score_before) != null;
}

function gameFens(game: Game): string[] {
  let chess = new Chess(game.initial_fen || undefined);
  const fens = [chess.fen()];
  for (const mv of game.moves) {
    const played = playUci(chess.fen(), mv.uci);
    if (!played) break;
    chess = played.chess;
    fens.push(chess.fen());
  }
  return fens;
}

function winner(result: GameResult): Color | null {
  return result === '1-0' ? 'w' : result === '0-1' ? 'b' : null;
}

/**
 * Extract every missed win (`+3.0` or higher thrown away) from an analysed game, restoring the
 * exact remaining White/Black clocks and Fischer increment from that ply's PGN clock data.
 */
export function extractConversionChallenges(
  game: Game,
  analysis: GameAnalysis,
  ownerOnly = true,
): ConversionChallenge[] {
  if (ownerOnly && !game.user_color) return [];
  const fens = gameFens(game);
  const won = winner(game.result);
  const label = `${game.white.name} vs ${game.black.name}`;
  const shortLabel = game.user_color === 'w' ? game.black.name : game.user_color === 'b' ? game.white.name : null;

  const out: ConversionChallenge[] = [];
  for (const p of analysis.plies) {
    if (ownerOnly && game.user_color !== p.color) continue;
    const cpBefore = scoreBeforeCp(p.score_before);
    if (p.ep_before < WINNING_EP || p.ep_after >= THROWN_EP || cpBefore == null) continue;
    const beforeIdx = Math.max(0, p.ply - 1);
    const fen = fens[beforeIdx];
    if (!fen) continue;
    const clocks = clocksAtPly(game, beforeIdx);
    const opponentRating = p.color === 'w'
      ? (game.black.rating ?? game.white.rating ?? null)
      : (game.white.rating ?? game.black.rating ?? null);
    out.push({
      id: `${game.id}:${p.ply}`,
      game_id: game.id,
      ply: p.ply,
      fen,
      user_color: p.color,
      played_san: p.san,
      best_uci: p.best_uci,
      eval_before: formatScore(toWhitePov(p.score_before, p.color)),
      eval_after: formatScore(toWhitePov(p.score_after, p.color)),
      cp_before: cpBefore,
      white_clock_ms: clocks.w,
      black_clock_ms: clocks.b,
      increment_ms: game.time_control.increment_ms,
      time_control_raw: game.time_control.raw,
      opponent_rating: opponentRating,
      label,
      short_label: shortLabel,
      started_at: game.started_at,
      recovered: won === p.color,
      origin: {
        game_id: game.id,
        ply: beforeIdx,
        label,
        short_label: shortLabel,
      },
    });
  }
  return out;
}

/** Build a ConversionChallenge directly from an open ReviewBundle at a specific missed-win ply. */
export function conversionChallengeFromBundle(bundle: ReviewBundle, ply: number): ConversionChallenge | null {
  const analysisPly = bundle.analysis.plies.find((p) => p.ply === ply);
  const pos = bundle.positions[ply - 1];
  if (!analysisPly || !pos) return null;
  const game = bundle.game;
  const beforeIdx = Math.max(0, ply - 1);
  const clocks = clocksAtPly(game, beforeIdx);
  const won = winner(game.result);
  const label = `${game.white.name} vs ${game.black.name}`;
  const shortLabel = game.user_color === 'w' ? game.black.name : game.user_color === 'b' ? game.white.name : null;
  const opponentRating = analysisPly.color === 'w'
    ? (game.black.rating ?? game.white.rating ?? null)
    : (game.white.rating ?? game.black.rating ?? null);
  const cpBefore = analysisPly.score_before.kind === 'mate'
    ? (analysisPly.score_before.value > 0 ? 100_000 : -100_000)
    : analysisPly.score_before.value;
  return {
    id: `${game.id}:${ply}`,
    game_id: game.id,
    ply,
    fen: pos.fen_before,
    user_color: analysisPly.color,
    played_san: analysisPly.san,
    best_uci: analysisPly.best_uci,
    eval_before: formatScore(toWhitePov(analysisPly.score_before, analysisPly.color)),
    eval_after: formatScore(toWhitePov(analysisPly.score_after, analysisPly.color)),
    cp_before: cpBefore,
    white_clock_ms: clocks.w,
    black_clock_ms: clocks.b,
    increment_ms: game.time_control.increment_ms,
    time_control_raw: game.time_control.raw,
    opponent_rating: opponentRating,
    label,
    short_label: shortLabel,
    started_at: game.started_at,
    recovered: won === analysisPly.color,
    origin: {
      game_id: game.id,
      ply: beforeIdx,
      label,
      short_label: shortLabel,
    },
  };
}

export type ConversionOutcome = 'converted' | 'held_advantage' | 'flagged' | 'failed';

export interface ConversionGrade {
  outcome: ConversionOutcome;
  converted: boolean;
  flagged: boolean;
  accuracy: number | null;
  mistakes: number;
  timeRemainingMs: number | null;
  summary: string;
}

export interface GradeConversionInput {
  userColor: Color;
  result: GameResult;
  flaggedColor: Color | null;
  finalUserClockMs: number | null;
  miniReview: PracticeMiniReview;
  userMovesPlayed: number;
}

/** Auto-grade a completed (or early-finished) Clock-Restored Conversion Challenge attempt. */
export function gradeConversionAttempt(input: GradeConversionInput): ConversionGrade {
  const { userColor, result, flaggedColor, finalUserClockMs, miniReview, userMovesPlayed } = input;
  const accuracy = miniReview.accuracy;
  const mistakes = miniReview.mistakes.length;
  const accText = accuracy == null ? '' : ` Accuracy: ${accuracy.toFixed(1)}%.`;

  if (flaggedColor === userColor) {
    return {
      outcome: 'flagged',
      converted: false,
      flagged: true,
      accuracy,
      mistakes,
      timeRemainingMs: 0,
      summary: `Flagged on time before converting.${accText}`,
    };
  }

  const userWon =
    (result === '1-0' && userColor === 'w') ||
    (result === '0-1' && userColor === 'b') ||
    (flaggedColor != null && flaggedColor !== userColor);

  if (userWon) {
    return {
      outcome: 'converted',
      converted: true,
      flagged: false,
      accuracy,
      mistakes,
      timeRemainingMs: finalUserClockMs,
      summary: `Win converted under clock pressure!${accText}`,
    };
  }

  if (result === '1/2-1/2' || result === '1-0' || result === '0-1') {
    return {
      outcome: 'failed',
      converted: false,
      flagged: false,
      accuracy,
      mistakes,
      timeRemainingMs: finalUserClockMs,
      summary: result === '1/2-1/2'
        ? `Position ended in a draw — advantage slipped.${accText}`
        : `Lost the winning position.${accText}`,
    };
  }

  // Early finish: check whether the user kept a decisive winning edge in the graded analysis.
  const plies = miniReview.analysis?.plies ?? [];
  const lastUserPly = [...plies].reverse().find((p) => p.color === userColor);
  const keptWinningEdge =
    userMovesPlayed >= 2 &&
    lastUserPly != null &&
    (lastUserPly.ep_after >= 0.80 || scoreBeforeCp(lastUserPly.score_after) != null);

  if (keptWinningEdge) {
    return {
      outcome: 'held_advantage',
      converted: true,
      flagged: false,
      accuracy,
      mistakes,
      timeRemainingMs: finalUserClockMs,
      summary: `Kept a winning advantage under clock pressure.${accText}`,
    };
  }

  return {
    outcome: 'failed',
    converted: false,
    flagged: false,
    accuracy,
    mistakes,
    timeRemainingMs: finalUserClockMs,
    summary: `Winning edge was not converted yet.${accText}`,
  };
}
