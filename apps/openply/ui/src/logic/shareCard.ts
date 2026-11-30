import { spansToText } from '../data/coachGen';
import type { Color, MoveClass, ReviewBundle, ReviewSettings } from '../data/types';
import { DEFAULT_CLASS_LABELS } from '../data/types';
import { resolveClassTokens } from '../ui/format';
import { describeTimeControl } from './clock';
import { formatScore, toWhitePov } from './evalmath';

/**
 * Everything the "Share as image" card shows for one move, as plain data, so the canvas drawing
 * (ui/shareImage.ts) has no decisions in it and this part can be tested without a browser.
 */
export interface ShareCardModel {
  /** Position after the move, with the move highlighted. */
  fen: string;
  orientation: Color;
  lastMove: { from: string; to: string } | null;
  /** The better move as a green arrow, when the engine preferred another one. */
  bestArrow: { from: string; to: string } | null;
  cls: MoveClass;
  /** "Bg4 is a blunder" */
  headline: string;
  /** The coach's why and better sentences, joined. */
  body: string;
  /** "14… Bg4 · +2.5" */
  moveLine: string;
  /** "subziiro98 (1805) vs thibault (1811) · 10+0 rapid" */
  players: string;
  /** Lower-left credit: "OpenPly · lichess · 27 Nov 2026" */
  footer: string;
  /** A filesystem-safe file name for the PNG. */
  fileName: string;
}

function fmtDate(ms: number | null): string {
  if (ms == null) return '';
  return new Date(ms).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });
}

/** Null before the first move or when the move has no coach note (nothing to say on the card). */
export function shareCardModel(
  bundle: ReviewBundle,
  ply: number,
  settings: Pick<ReviewSettings, 'class_labels'>,
): ShareCardModel | null {
  const p = bundle.analysis.plies[ply - 1];
  const note = bundle.coach.find((n) => n.ply === ply);
  const move = bundle.game.moves[ply - 1];
  if (!p || !note || !move) return null;
  const g = bundle.game;
  const label = settings.class_labels[p.class]?.trim() || DEFAULT_CLASS_LABELS[p.class];
  const text = (spans: Parameters<typeof spansToText>[0]) => resolveClassTokens(spansToText(spans), p.class, settings).trim();
  const headline = text(note.headline) || `${p.san} is ${label.toLowerCase()}`;
  const body = [text(note.why), text(note.better)]
    .filter(Boolean)
    .join(' ');
  const number = `${Math.ceil(ply / 2)}${p.color === 'w' ? '.' : '…'}`;
  const evalText = formatScore(toWhitePov(p.score_after, p.color));
  const who = (pl: typeof g.white) => `${pl.name}${pl.rating ? ` (${pl.rating})` : ''}`;
  const tc = [describeTimeControl(g.time_control) || g.time_control.raw, g.time_control.speed].filter(Boolean).join(' ');
  const best = p.best_uci && p.best_uci !== p.uci ? p.best_uci : null;
  const base = `${g.white.name}-${g.black.name}-${number}${p.san}`.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '');
  return {
    fen: move.fen_after,
    // The coach speaks to the mover ("your score would have been…"), so the board does too.
    orientation: p.color,
    lastMove: { from: p.uci.slice(0, 2), to: p.uci.slice(2, 4) },
    bestArrow: best ? { from: best.slice(0, 2), to: best.slice(2, 4) } : null,
    cls: p.class,
    headline,
    body,
    moveLine: `${number} ${p.san} · ${evalText}`,
    players: `${who(g.white)} vs ${who(g.black)}${tc ? ` · ${tc}` : ''}`,
    footer: ['OpenPly', g.platform !== 'unknown' ? g.platform : '', fmtDate(g.started_at)].filter(Boolean).join(' · '),
    fileName: `${base.toLowerCase() || 'openply-move'}.png`,
  };
}
