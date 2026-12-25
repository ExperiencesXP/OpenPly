import type { InsightsReport } from '../data/insightsTypes';
import type { Color, Game, GameAnalysis, GamePrinciples, Phase, PlyAnalysis, Speed } from '../data/types';
import { formatPercent, t, tn } from '../i18n';
import { insightsLabel } from '../i18n/findings';
import { principleName } from '../i18n/principles';
import { causeLabel } from './blunderCauses';
import { formatScore, toWhitePov } from './evalmath';

/**
 * The player's own history next to this game: their recurring patterns on the move in front of
 * them, and how this game compares with their usual level. Everything comes from one insights
 * report (the owner's games at this game's speed), loaded once per review.
 */

/** Fewer games than this and an average is not a usual level yet. */
export const MIN_GAMES_FOR_AVERAGE = 5;
/** A recurring cause, principle or clock pattern needs at least this many occurrences. */
const MIN_PATTERN_COUNT = 3;
const MIN_PRESSURE_MOVES = 20;
/** A blunder cause is a pattern when it is at least this share of the player's serious errors. */
const MIN_CAUSE_SHARE = 0.15;

const ERROR_CLASSES = new Set(['inaccuracy', 'mistake', 'miss', 'blunder']);

export interface HabitLine {
  kind: 'cause' | 'principle' | 'pressure';
  text: string;
}

const pct = (x: number) => formatPercent(Math.round(x * 100) / 100);

export function speedLabel(speed: Speed | null | undefined): string {
  return speed ? insightsLabel('speed', speed, speed) : t('summary.sameTimeControl');
}

/**
 * One sentence tying this error to a pattern in the player's own games, or null. Only for the
 * owner's own error moves, and only when the pattern has enough occurrences to be one. Order:
 * the blunder's cause, then the principle the move broke, then the clock band it was played in.
 */
export function habitLine(
  report: InsightsReport,
  p: PlyAnalysis,
  owner: Color | null,
  principles: GamePrinciples | null,
): HabitLine | null {
  if (!owner || p.color !== owner || !ERROR_CLASSES.has(p.class)) return null;
  const games = report.games_analysed;

  // "Other" is the catch-all bucket, never a pattern worth naming.
  if (p.blunder_cause && p.blunder_cause !== 'other') {
    const row = report.trends.causes.find((c) => c.cause === p.blunder_cause);
    const total = report.trends.causes.reduce((n, c) => n + c.count, 0);
    if (row && row.count >= MIN_PATTERN_COUNT && row.share >= MIN_CAUSE_SHARE && total > 0) {
      return {
        kind: 'cause',
        text: tn('coach.pattern.cause', games, { label: causeLabel(p.blunder_cause, row.label), share: pct(row.share), errors: row.count, total }),
      };
    }
  }

  const broken = principles ? (owner === 'w' ? principles.white : principles.black) : [];
  const violation = broken.flatMap((r) => r.violations).find((v) => v.ply === p.ply);
  if (violation) {
    const insight = report.principles.find((x) => x.id === violation.principle);
    if (insight && insight.violations >= MIN_PATTERN_COUNT && insight.games > 0) {
      const trend =
        insight.trend === 'worsening' ? t('coach.pattern.moreOften') : insight.trend === 'improving' ? t('coach.pattern.lessOften') : '';
      return {
        kind: 'principle',
        text: tn('coach.pattern.principle', insight.games, { label: principleName(insight.id, insight.label), broken: insight.games_with_violations, trend }),
      };
    }
  }

  if (p.pressure === 'low' || p.pressure === 'scramble') {
    const here = report.trends.pressure.find((r) => r.pressure === p.pressure);
    const calm = report.trends.pressure.find((r) => r.pressure === 'comfortable');
    if (here && calm && here.moves >= MIN_PRESSURE_MOVES && calm.moves >= MIN_PRESSURE_MOVES && here.error_rate > calm.error_rate) {
      return {
        kind: 'pressure',
        text: t(`coach.pattern.${p.pressure}`, { share: pct(here.error_rate), calm: pct(calm.error_rate) }),
      };
    }
  }
  return null;
}

export interface LevelComparison {
  speed: string;
  games: number;
  average: number;
  /** This game's accuracy minus the average. */
  delta: number;
  phases: Partial<Record<Phase, { average: number; delta: number }>>;
}

/** This game's accuracy against the owner's average at the same speed, or null when too few games. */
export function levelComparison(
  report: InsightsReport,
  speed: Speed | null | undefined,
  accuracy: number | null,
  phaseAccuracy: Partial<Record<Phase, number | null>>,
): LevelComparison | null {
  const average = report.summary.mean_accuracy;
  if (accuracy == null || average == null || report.games_analysed < MIN_GAMES_FOR_AVERAGE) return null;
  const phases: LevelComparison['phases'] = {};
  for (const row of report.trends.phases) {
    const mine = phaseAccuracy[row.phase];
    if (row.accuracy != null && mine != null && row.games >= MIN_GAMES_FOR_AVERAGE) {
      phases[row.phase] = { average: row.accuracy, delta: mine - row.accuracy };
    }
  }
  return { speed: speedLabel(speed), games: report.games_analysed, average, delta: accuracy - average, phases };
}

/* --------------------------------------------------------- missed wins and swindles */

/** Winning and thrown thresholds shared with `conversion()` in logic/insights.ts. */
export const WINNING_EP = 0.75;
export const THROWN_EP = 0.5;

export interface ConversionMoment {
  ply: number;
  /** The side that let the win go. */
  thrower: Color;
  san: string;
  /** White-POV evaluation text before and after the move. */
  before: string;
  after: string;
  /** Did the thrower still win in the end? */
  recovered: boolean;
}

function winner(game: Game): Color | null {
  return game.result === '1-0' ? 'w' : game.result === '0-1' ? 'b' : null;
}

/**
 * Every move that let a winning position go (from at least `WINNING_EP` to below `THROWN_EP` for
 * the mover). For the mover it is a missed win; for the other side it is a swindle, a save.
 */
export function conversionMoments(game: Game, analysis: GameAnalysis): ConversionMoment[] {
  const won = winner(game);
  return analysis.plies
    .filter((p) => p.ep_before >= WINNING_EP && p.ep_after < THROWN_EP)
    .map((p) => ({
      ply: p.ply,
      thrower: p.color,
      san: p.san,
      before: formatScore(toWhitePov(p.score_before, p.color)),
      after: formatScore(toWhitePov(p.score_after, p.color)),
      recovered: won === p.color,
    }));
}
