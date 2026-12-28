import type { BrilliantMove, InsightsReport } from '../data/insightsTypes';
import { periodLabel, PRINCIPLE_MIN_HALF, type InsightsFilters } from './insightsModel';
import { normaliseFen } from './analysisTree';
import { spansToText } from '../data/coachGen';
import type { ArrowStyle, Color, MoveClass, ReviewBundle, ReviewSettings } from '../data/types';
import { DEFAULT_CLASS_LABELS } from '../data/types';
import { resolveClassTokens } from '../ui/format';
import { toArrowStyle } from './boardAnnotations';
import { describeTimeControl } from './clock';
import { formatScore, toWhitePov } from './evalmath';
import { formatMediumDate, t as tr } from '../i18n';
import { insightsLabel } from '../i18n/findings';
import { principleName } from '../i18n/principles';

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
  arrowStyle: ArrowStyle;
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
  return formatMediumDate(ms);
}

/** Null before the first move or when the move has no coach note (nothing to say on the card). */
export function shareCardModel(
  bundle: ReviewBundle,
  ply: number,
  settings: Pick<ReviewSettings, 'class_labels' | 'arrow_style'>,
): ShareCardModel | null {
  const p = bundle.analysis.plies[ply - 1];
  const note = bundle.coach.find((n) => n.ply === ply);
  const move = bundle.game.moves[ply - 1];
  if (!p || !note || !move) return null;
  const g = bundle.game;
  const label = settings.class_labels[p.class]?.trim() || DEFAULT_CLASS_LABELS[p.class];
  const text = (spans: Parameters<typeof spansToText>[0]) => spans.map((s) => (s.kind === 'text' ? resolveClassTokens(s.text, p.class, settings) : spansToText([s]))).join('').trim();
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
    arrowStyle: toArrowStyle(settings.arrow_style),
    cls: p.class,
    headline,
    body,
    moveLine: `${number} ${p.san} · ${evalText}`,
    players: `${who(g.white)} vs ${who(g.black)}${tc ? ` · ${tc}` : ''}`,
    footer: ['OpenPly', g.platform !== 'unknown' ? g.platform : '', fmtDate(g.started_at)].filter(Boolean).join(' · '),
    fileName: `${base.toLowerCase() || 'openply-move'}.png`,
  };
}

export interface RecapCardModel {
  title: string;
  scope: string;
  games: number;
  record: [number, number, number];
  peak: number | null;
  current: number | null;
  accuracy: number | null;
  opening: string | null;
  strongest: string | null;
  weakest: string | null;
  improvement: string | null;
  brilliants: number;
  highlight: Pick<ShareCardModel, 'fen' | 'orientation' | 'lastMove'> & { label: string } | null;
  fileName: string;
}

function highlightRank(move: BrilliantMove, report: InsightsReport): number {
  // Insights has no per-brilliant engine ranking. Prefer mate, then check,
  // then the most accurate game. Equal scores keep the newest example.
  return (move.san.includes('#') ? 400 : move.san.includes('+') ? 200 : 0)
    + (report.games[move.game_id]?.accuracy ?? 0);
}

export function recapCardModel(report: InsightsReport, period: InsightsFilters['period']): RecapCardModel {
  const { summary, trends, filter } = report;
  const brilliants = report.brilliants.filter(m => m.class === 'brilliant');
  const move = brilliants.filter(m => /^[a-h][1-8][a-h][1-8][qrbn]?$/.test(m.uci) && normaliseFen(m.fen_after))
    .sort((a, b) => highlightRank(b, report) - highlightRank(a, report))[0];
  // Rank families by the lower confidence bound so a single win doesn't
  // displace a consistently successful weapon with a larger sample.
  const weapon = trends.openings.filter(o => !o.variation && o.games > 0 && o.name && o.name !== 'Unknown')
    .sort((a, b) => b.score_low - a.score_low || b.games - a.games)[0];
  const phases = trends.phases.flatMap(p => p.accuracy == null || !p.games ? [] : [{
    label: tr(`summary.${p.phase}`), value: p.accuracy,
  }]);
  const strengths = phases.length >= 2 ? phases : report.principles.flatMap(p =>
    p.violation_rate == null || p.observations < report.min_established_n ? [] :
      [{ label: principleName(p.id, p.label), value: (1 - p.violation_rate) * 100 }]);
  strengths.sort((a, b) => b.value - a.value);
  const describe = (item: typeof strengths[number]) => `${item.label} · ${item.value.toFixed(1)}%`;
  const compare = strengths.length >= 2 && strengths[0].value !== strengths.at(-1)!.value;
  const gains = report.principles.flatMap(p =>
    p.recent_rate == null || p.previous_rate == null || Math.min(p.recent_observations, p.previous_observations) < PRINCIPLE_MIN_HALF
      ? [] : [{ label: principleName(p.id, p.label), gain: 100 * (p.previous_rate - p.recent_rate) }]);
  if (summary.recent_accuracy != null && summary.previous_accuracy != null) {
    gains.push({ label: tr('shareImage.accuracy'), gain: summary.recent_accuracy - summary.previous_accuracy });
  }
  const improved = gains.sort((a, b) => b.gain - a.gain)[0];
  const speedText = filter.speed ? insightsLabel('speed', filter.speed, filter.speed) : '';
  const scope = [speedText, filter.color === 'w' ? tr('shareImage.asWhite') : filter.color === 'b' ? tr('shareImage.asBlack') : ''].filter(Boolean).join(' · ');
  return {
    title: periodLabel(period),
    scope,
    games: report.games_considered,
    record: [summary.wins, summary.draws, summary.losses],
    peak: summary.peak_rating ?? null,
    current: summary.current_rating ?? null,
    accuracy: summary.mean_accuracy,
    opening: weapon ? tr('shareImage.openingAs', { name: weapon.name, pct: Math.round(weapon.score * 100), side: weapon.color === 'w' ? tr('summary.white') : tr('summary.black') }) : null,
    strongest: compare ? describe(strengths[0]) : null,
    weakest: compare ? describe(strengths.at(-1)!) : null,
    improvement: improved && improved.gain >= 0.05 ? tr('shareImage.improvement', { label: improved.label, gain: improved.gain.toFixed(1) }) : null,
    brilliants: brilliants.length,
    highlight: move ? {
      label: `${Math.ceil(move.ply / 2)}${move.color === 'w' ? '.' : '…'} ${move.san}!!`,
      fen: move.fen_after, orientation: move.color, lastMove: { from: move.uci.slice(0, 2), to: move.uci.slice(2, 4) },
    } : null,
    fileName: `openply-recap-${period}.png`,
  };
}
