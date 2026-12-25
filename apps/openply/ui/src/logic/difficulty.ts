import { Chess, type Square } from 'chess.js';
import type { Color, PlyAnalysis, PlyPosition } from '../data/types';
import { t, tn } from '../i18n';
import { scoreToEp } from './evalmath';

/**
 * How hard the position was: how many moves kept the evaluation, and what made the best one
 * hard to see. Built only from the engine lines already stored for the position (no new search),
 * so it is an honest lower bound: when every stored line is good, there may be more.
 */
export type DifficultyTrait = 'quiet' | 'retreat' | 'sacrifice' | 'underpromotion';
export type DifficultyTone = 'easy' | 'medium' | 'hard';

export interface MoveDifficulty {
  /** Stored engine lines within `GOOD_EP` of the best one. */
  goodMoves: number;
  /** Stored engine lines considered. */
  linesSeen: number;
  /** Every stored line was good: the real count may be higher. */
  atLeast: boolean;
  onlyMove: boolean;
  traits: DifficultyTrait[];
  tone: DifficultyTone;
  /** Short label in the page's language: "Hard to find", "Precise" or "Room to choose". */
  label: string;
  /** One clause, e.g. "the only good move, a quiet retreat". */
  detail: string;
}

/** A move within this many expected points of the best counts as good (the Good band's edge). */
export const GOOD_EP = 0.05;

const PIECE_VALUE: Record<string, number> = { p: 1, n: 3, b: 3, r: 5, q: 9, k: 0 };

function rankOf(square: string): number {
  return Number(square[1]);
}

/** What makes `uci` hard to see in `fen`: no capture or check, a backwards move, a sacrifice. */
export function moveTraits(fen: string, uci: string, sacrifice: boolean): DifficultyTrait[] {
  const traits: DifficultyTrait[] = [];
  let chess: Chess;
  try {
    chess = new Chess(fen);
  } catch {
    return traits;
  }
  const from = uci.slice(0, 2) as Square;
  const to = uci.slice(2, 4) as Square;
  const piece = chess.get(from);
  if (!piece) return traits;
  let move;
  try {
    move = chess.move({ from, to, promotion: uci[4] ?? 'q' });
  } catch {
    return traits;
  }
  const mover: Color = piece.color;
  const capture = !!move.captured;
  const check = chess.inCheck();
  if (!capture && !check && !move.promotion) traits.push('quiet');
  if (piece.type !== 'p' && piece.type !== 'k') {
    const back = mover === 'w' ? rankOf(to) < rankOf(from) : rankOf(to) > rankOf(from);
    if (back) traits.push('retreat');
  }
  const given = PIECE_VALUE[piece.type] ?? 0;
  const taken = move.captured ? (PIECE_VALUE[move.captured] ?? 0) : 0;
  if (sacrifice && given > taken) traits.push('sacrifice');
  if (move.promotion && move.promotion !== 'q') traits.push('underpromotion');
  return traits;
}


function traitPhrase(traits: DifficultyTrait[]): string {
  if (traits.includes('sacrifice')) return t('coach.difficulty.sacrifice');
  if (traits.includes('underpromotion')) return t('coach.difficulty.underpromotion');
  if (traits.includes('quiet') && traits.includes('retreat')) return t('coach.difficulty.quietRetreat');
  if (traits.includes('retreat')) return t('coach.difficulty.retreat');
  if (traits.includes('quiet')) return t('coach.difficulty.quiet');
  return '';
}

/**
 * Difficulty of the position before `p` was played. Null for book and forced moves, and when the
 * stored analysis has fewer than two engine lines (there is nothing to compare).
 */
export function moveDifficulty(p: PlyAnalysis, pos: PlyPosition | null): MoveDifficulty | null {
  if (!pos || p.class === 'book' || p.class === 'forced') return null;
  const lines = pos.lines;
  if (lines.length < 2) return null;
  const best = scoreToEp(lines[0]!.score);
  const goodMoves = lines.filter((l) => best - scoreToEp(l.score) <= GOOD_EP).length;
  const atLeast = goodMoves === lines.length && pos.legal_moves > lines.length;
  const onlyMove = goodMoves === 1;
  // The played move may be a near-best offer on a different branch.
  const first = lines[0]!.uci;
  const sacrifice = first === p.uci
    ? pos.sacrifice || p.class === 'brilliant'
    : first === p.best_uci && p.best_class === 'brilliant';
  const traits = moveTraits(pos.fen_before, first, sacrifice);
  const hidden = traits.some((t) => t === 'quiet' || t === 'retreat' || t === 'sacrifice' || t === 'underpromotion');
  const tone: DifficultyTone = onlyMove && hidden ? 'hard' : onlyMove || goodMoves === 2 ? 'medium' : 'easy';
  const label = t(`coach.difficulty.${tone}`);
  const count = onlyMove
    ? t('coach.difficulty.onlyMove')
    : tn('coach.difficulty.goodMoves', goodMoves, { more: atLeast ? '+' : '' });
  const phrase = traitPhrase(traits);
  const detail = onlyMove && phrase ? `${count}, ${phrase}` : phrase && tone !== 'easy' ? t('coach.difficulty.theBest', { count, phrase }) : count;
  return { goodMoves, linesSeen: lines.length, atLeast, onlyMove, traits, tone, label, detail };
}

