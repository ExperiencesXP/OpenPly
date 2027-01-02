import type { Color, Score } from '../data/types';

/** Lichess winning-chances curve: centipawns (white POV or mover POV) -> win percent 0..100. */
export function cpToWinPct(cp: number): number {
  const c = Math.max(-1000, Math.min(1000, cp));
  return 50 + 50 * (2 / (1 + Math.exp(-0.00368208 * c)) - 1);
}

/**
 * Score -> win percent for the side the score is expressed for, as `win_percent` in
 * `crates/openply-analysis/src/winprob.rs`: a mate counts as 10 pawns, and a mate in 0 is against
 * the side to move.
 */
export function scoreToWinPct(s: Score): number {
  if (s.kind === 'mate') return cpToWinPct(s.value > 0 ? 1000 : -1000);
  return cpToWinPct(s.value);
}

/** Expected points 0..1 for the side the score is expressed for. */
export function scoreToEp(s: Score): number {
  return scoreToWinPct(s) / 100;
}

/** Convert a mover-POV score to white's POV. */
export function toWhitePov(s: Score, mover: Color): Score {
  return mover === 'w' ? s : { kind: s.kind, value: 0 - s.value };
}

/** "+1.4", "−0.3", "0.0", "M3", "−M3" (white POV). U+2212 minus for typography. */
export function formatScore(white: Score): string {
  if (white.kind === 'mate') {
    const m = Math.abs(white.value);
    return white.value < 0 ? `\u2212M${m}` : `M${m}`;
  }
  const pawns = white.value / 100;
  const abs = Math.abs(pawns).toFixed(1);
  if (abs === '0.0') return '0.0';
  return pawns > 0 ? `+${abs}` : `\u2212${abs}`;
}

export interface EvalBarModel {
  /** Share of the bar painted white, 0..100, clamped so both colours stay visible. */
  whiteShare: number;
  /** ARIA meter value: white's win percent rounded and clamped to 0..100. */
  valueNow: number;
  valueMin: 0;
  valueMax: 100;
  valueText: string;
  /** Short label printed on the bar, e.g. "+1.4" or "M3" (unsigned for the leading side). */
  label: string;
  /** Which side the label sits on. */
  leader: 'w' | 'b' | 'even';
}

export function evalBarModel(white: Score): EvalBarModel {
  const pct = whiteWinPct(white);
  const valueNow = Math.max(0, Math.min(100, Math.round(pct)));
  const whiteShare = Math.max(3, Math.min(97, pct));
  let leader: 'w' | 'b' | 'even';
  let label: string;
  let valueText: string;
  if (white.kind === 'mate') {
    const m = Math.abs(white.value);
    leader = white.value > 0 ? 'w' : white.value < 0 ? 'b' : 'even';
    label = `M${m}`;
    valueText =
      leader === 'even'
        ? 'Checkmate delivered'
        : `${leader === 'w' ? 'White' : 'Black'} mates in ${m}`;
  } else {
    const pawns = Math.abs(white.value) / 100;
    leader = Math.abs(white.value) < 5 ? 'even' : white.value > 0 ? 'w' : 'b';
    label = pawns.toFixed(1);
    valueText =
      leader === 'even'
        ? 'Position is equal, 0.0'
        : `${leader === 'w' ? 'White' : 'Black'} is better, ${formatScore(white)}`;
  }
  return { whiteShare, valueNow, valueMin: 0, valueMax: 100, valueText, label, leader };
}

/** White's share of an evaluation bar, 0..100: the win percent, but a mate fills the bar. */
export function whiteWinPct(white: Score): number {
  if (white.kind === 'mate') return white.value > 0 ? 100 : white.value < 0 ? 0 : 50;
  return scoreToWinPct(white);
}
