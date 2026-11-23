/** Summary-screen derivations (spec 2.1 rows 4-10) computed from Game + GameAnalysis. */
import {
  MOVE_CLASSES,
  isKeyClass,
  type Color,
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
  label: string;
  gist: string;
  color: Color;
}

/** Five words or fewer, specific to the move: the size of the swing where there is one. */
export function gistFor(p: PlyAnalysis): string {
  const swing =
    p.score_before.kind === 'cp' && p.score_after.kind === 'cp'
      ? Math.abs(p.score_before.value - p.score_after.value) / 100
      : null;
  const pawns = swing != null ? swing.toFixed(1) : null;
  const variants: Record<string, string[]> = {
    brilliant: ['Sacrifice that works', 'Gave material, kept the edge', 'Beautiful and sound'],
    great: ['The only move that held', 'Found the key resource', 'Exactly what was needed'],
    mistake: pawns ? [`Eval fell by ${pawns}`, `Gave up ${pawns} pawns`, `Let ${pawns} slip away`] : ['Let the advantage slip'],
    miss: pawns ? [`Missed a ${pawns} chance`, 'Skipped a winning chance', 'Missed the punishment'] : ['Missed the punishment'],
    blunder: pawns ? [`Dropped ${pawns} in one move`, `A ${pawns}-pawn swing`, `Threw away ${pawns}`] : ['Allowed a decisive swing'],
  };
  if (p.score_after.kind === 'mate' && p.score_after.value < 0 && (p.class === 'blunder' || p.class === 'mistake')) {
    return 'Allowed a forced mate';
  }
  const list = variants[p.class] ?? ['Critical moment'];
  return list[p.ply % list.length] ?? 'Critical moment';
}

export function keyMoments(analysis: GameAnalysis): KeyMoment[] {
  return analysis.plies
    .filter((p) => isKeyClass(p.class))
    .map((p) => ({ ply: p.ply, cls: p.class, label: moveLabel(p), gist: gistFor(p), color: p.color }));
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

export interface Principle {
  id: string;
  label: string;
  /** null = not applicable (e.g. no clock data). */
  w: boolean | null;
  b: boolean | null;
  hint: string;
}

const CENTRE_W = new Set(['d4', 'e4']);
const CENTRE_B = new Set(['d5', 'e5']);

function sideMoves(game: Game, color: Color) {
  return game.moves.filter((m) => (m.ply % 2 === 1) === (color === 'w'));
}

export function principles(game: Game, analysis: GameAnalysis): Principle[] {
  const opening = (c: Color) => sideMoves(game, c).slice(0, 8);
  const castled = (c: Color) => sideMoves(game, c).slice(0, 10).some((m) => /^O-O/.test(m.san));
  const developed = (c: Color) =>
    sideMoves(game, c)
      .slice(0, 8)
      .filter((m) => /^[NB]/.test(m.san)).length >= 2;
  const centre = (c: Color) =>
    sideMoves(game, c)
      .slice(0, 6)
      .some((m) => (c === 'w' ? CENTRE_W : CENTRE_B).has(m.uci.slice(2, 4)) && /^[a-h]/.test(m.san));
  const repeats = (c: Color) => {
    const dests = new Set<string>();
    let rep = 0;
    for (const m of opening(c)) {
      const from = m.uci.slice(0, 2);
      if (dests.has(from) && !/^O-O/.test(m.san) && !m.san.includes('x')) rep += 1;
      dests.add(m.uci.slice(2, 4));
    }
    return rep < 1;
  };
  const earlyQueen = (c: Color) => !sideMoves(game, c).slice(0, 6).some((m) => /^Q/.test(m.san) && !m.san.includes('x'));
  const noHung = (c: Color) => !analysis.plies.some((p) => p.color === c && p.blunder_cause === 'hung_piece');
  const fewBlunders = (c: Color) => analysis.plies.filter((p) => p.color === c && p.class === 'blunder').length === 0;
  const timeOk = (c: Color): boolean | null => {
    if (game.time_control.initial_ms <= 0) return null;
    return !analysis.plies.some(
      (p) => p.color === c && (p.class === 'blunder' || p.class === 'mistake') && (p.think_ms ?? 99999) <= 3000,
    );
  };
  const both = <T,>(f: (c: Color) => T) => ({ w: f('w'), b: f('b') });
  return [
    { id: 'develop', label: 'Develop the minor pieces', hint: 'Two or more knights/bishops out by move 8', ...both(developed) },
    { id: 'centre', label: 'Fight for the centre', hint: 'A pawn on d4/e4 (d5/e5) in the first 6 moves', ...both(centre) },
    { id: 'castle', label: 'Castle early', hint: 'King safe by move 10', ...both(castled) },
    { id: 'repeat', label: 'Don’t move a piece twice', hint: 'No piece moved twice in the first 8 moves', ...both(repeats) },
    { id: 'queen', label: 'Keep the queen at home', hint: 'No early queen sortie', ...both(earlyQueen) },
    { id: 'hang', label: 'Don’t hang pieces', hint: 'No piece given away for nothing', ...both(noHung) },
    { id: 'blunders', label: 'Avoid blunders', hint: 'No move lost more than 0.20 expected points', ...both(fewBlunders) },
    { id: 'time', label: 'Think when it matters', hint: 'No error played in under 3 s', ...both(timeOk) },
  ];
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

export function blunderCauses(analysis: GameAnalysis, color: Color): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of analysis.plies) {
    if (p.color !== color || !p.blunder_cause) continue;
    out[p.blunder_cause] = (out[p.blunder_cause] ?? 0) + 1;
  }
  return out;
}

export function tactics(analysis: GameAnalysis, color: Color): { found: PlyAnalysis[]; missed: PlyAnalysis[] } {
  return {
    found: analysis.plies.filter((p) => p.color === color && (p.class === 'brilliant' || p.class === 'great')),
    missed: analysis.plies.filter((p) => p.color === color && p.class === 'miss'),
  };
}
