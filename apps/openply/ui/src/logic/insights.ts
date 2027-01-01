/** Summary-screen derivations (spec 2.1 rows 4-10) computed from Game + GameAnalysis. */
import { formatDecimal, t, type MessageKey } from '../i18n';
import {
  MOVE_CLASSES,
  isKeyClass,
  type Color,
  type ErrorCause,
  type Game,
  type GameAnalysis,
  type MoveClass,
  type Phase,
  type PlyAnalysis,
  type SideAccuracy,
} from '../data/types';
import { formatScore, toWhitePov } from './evalmath';

export type ClassCounts = Record<MoveClass, number>;

export function emptyCounts(): ClassCounts {
  return Object.fromEntries(MOVE_CLASSES.map((c) => [c, 0])) as ClassCounts;
}

export function classCounts(analysis: GameAnalysis): { w: ClassCounts; b: ClassCounts } {
  const out = { w: emptyCounts(), b: emptyCounts() };
  for (const p of analysis.plies) out[p.color][p.class] += 1;
  return out;
}

/** Plies of a class (optionally by colour), in game order. */
export function pliesOfClass(analysis: GameAnalysis, cls: MoveClass, color?: Color): number[] {
  return analysis.plies.filter((p) => p.class === cls && (!color || p.color === color)).map((p) => p.ply);
}

export function moveLabel(p: { ply: number; san: string; color: Color }): string {
  const n = Math.ceil(p.ply / 2);
  return p.color === 'w' ? `${n}. ${p.san}` : `${n}\u2026 ${p.san}`;
}

export interface KeyMoment {
  ply: number;
  cls: MoveClass;
  san: string;
  label: string;
  gist: string;
  color: Color;
}

type Gist = MessageKey extends infer K ? K extends `summary.gist.${infer G}` ? G : never : never;

/** Five words or fewer, specific to the move: the size of the swing where there is one. */
export function gistFor(p: PlyAnalysis): string {
  const swing =
    p.score_before.kind === 'cp' && p.score_after.kind === 'cp'
      ? Math.abs(p.score_before.value - p.score_after.value) / 100
      : null;
  const pawns = swing != null ? { pawns: formatDecimal(swing, 1) } : null;
  const variants: Partial<Record<MoveClass, Gist[]>> = {
    brilliant: ['sacrifice', 'gaveMaterial', 'beautiful'],
    great: ['onlyMove', 'resource', 'needed'],
    mistake: pawns ? ['evalFell', 'gaveUp', 'slipAway'] : ['advantageSlip'],
    miss: pawns ? ['missedChance', 'skippedWin', 'missedPunishment'] : ['missedPunishment'],
    blunder: pawns ? ['dropped', 'swing', 'threwAway'] : ['decisiveSwing'],
  };
  if (p.score_after.kind === 'mate' && p.score_after.value < 0 && (p.class === 'blunder' || p.class === 'mistake')) {
    return t('summary.allowedMate');
  }
  const list = variants[p.class] ?? ['critical'];
  return t(`summary.gist.${list[p.ply % list.length] ?? 'critical'}`, pawns ?? {});
}

export function keyMoments(analysis: GameAnalysis): KeyMoment[] {
  return analysis.plies
    .filter((p) => isKeyClass(p.class))
    .map((p) => ({ ply: p.ply, cls: p.class, san: p.san, label: moveLabel(p), gist: gistFor(p), color: p.color }));
}

/** Map an accuracy percent to the class icon shown for a phase grade. */
export function gradeFromAccuracy(acc: number | null): MoveClass | null {
  if (acc == null) return null;
  if (acc >= 92) return 'best';
  if (acc >= 82) return 'excellent';
  if (acc >= 70) return 'good';
  if (acc >= 55) return 'inaccuracy';
  if (acc >= 40) return 'mistake';
  return 'blunder';
}

export function phaseOfSide(acc: SideAccuracy, phase: Phase): number | null {
  return phase === 'opening' ? acc.opening : phase === 'middlegame' ? acc.middlegame : acc.endgame;
}

export interface OpeningReport {
  name: string | null;
  eco: string | null;
  /** Book depth in full moves. */
  bookMoves: number;
  bookPlies: number;
  firstDeviation: { ply: number; label: string; by: Color } | null;
  firstMistake: { ply: number; label: string; by: Color } | null;
  evalWhenLeaving: string | null;
}

export function openingReport(game: Game, analysis: GameAnalysis): OpeningReport {
  const bookPlies = game.opening?.book_plies ?? 0;
  const dev = analysis.plies.find((p) => p.ply > bookPlies && p.class !== 'forced');
  const mistake = analysis.plies.find(
    (p) => p.class === 'inaccuracy' || p.class === 'mistake' || p.class === 'miss' || p.class === 'blunder',
  );
  const leaving = bookPlies > 0 ? analysis.plies[bookPlies - 1] : undefined;
  return {
    name: game.opening?.name ?? null,
    eco: game.opening?.eco ?? null,
    bookMoves: Math.ceil(bookPlies / 2),
    bookPlies,
    firstDeviation: dev ? { ply: dev.ply, label: moveLabel(dev), by: dev.color } : null,
    firstMistake: mistake ? { ply: mistake.ply, label: moveLabel(mistake), by: mistake.color } : null,
    evalWhenLeaving: leaving ? formatScore(toWhitePov(leaving.score_after, leaving.color)) : null,
  };
}

export interface Conversion {
  /** Times the side reached a clearly winning position (>= 75% win chance after its own move). */
  reached: number;
  /** Times it fell from winning to roughly equal or worse within its next move. */
  thrown: number;
  result: 'won' | 'lost' | 'drawn' | 'unknown';
}

export function conversion(game: Game, analysis: GameAnalysis, color: Color): Conversion {
  let reached = 0;
  let thrown = 0;
  let inWinning = false;
  for (const p of analysis.plies) {
    if (p.color !== color) continue;
    const winning = p.ep_after >= 0.75;
    if (winning && !inWinning) reached += 1;
    if (!winning && inWinning && p.ep_before >= 0.75 && p.ep_after < 0.5) thrown += 1;
    inWinning = winning;
  }
  const r = game.result;
  const result =
    r === '1/2-1/2'
      ? 'drawn'
      : r === '*'
        ? 'unknown'
        : (r === '1-0') === (color === 'w')
          ? 'won'
          : 'lost';
  return { reached, thrown, result };
}

export interface ErrorGroup {
  cause: ErrorCause;
  moves: PlyAnalysis[];
}

/** Every blunder, mistake and miss of one side by cause: the most frequent cause first, errors
 *  without a clear cause last. */
export function errorCauses(analysis: GameAnalysis, color: Color): ErrorGroup[] {
  const groups = new Map<ErrorCause, PlyAnalysis[]>();
  for (const p of analysis.plies) {
    if (p.color !== color || (p.class !== 'blunder' && p.class !== 'mistake' && p.class !== 'miss')) continue;
    const cause = p.error_cause ?? p.blunder_cause ?? 'other';
    groups.set(cause, [...(groups.get(cause) ?? []), p]);
  }
  return [...groups]
    .map(([cause, moves]) => ({ cause, moves }))
    .sort((a, b) => Number(a.cause === 'other') - Number(b.cause === 'other') || b.moves.length - a.moves.length);
}

export function tactics(analysis: GameAnalysis, color: Color): { found: PlyAnalysis[]; missed: PlyAnalysis[] } {
  return {
    found: analysis.plies.filter((p) => p.color === color && (p.class === 'brilliant' || p.class === 'great')),
    missed: analysis.plies.filter((p) => p.color === color && p.class === 'miss'),
  };
}
