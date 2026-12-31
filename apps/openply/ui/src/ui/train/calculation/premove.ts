import type { DrawShape } from '@lichess-org/chessground/draw';
import type { Key } from '@lichess-org/chessground/types';

export interface QueuedPremove {
  /** 1-based ply order in the planned line. */
  step: number;
  from: string;
  to: string;
  uci: string;
  san: string;
}

/**
 * Chess.com-style rose-crimson premove palette.
 * Chosen to stay distinct from yellow last-move (#f6f669) and radial red check across all five
 * board themes (verified in premove.test.ts).
 */
export const PREMOVE_COLORS = {
  fill: '#dc2850',
  fromAlpha: 0.44,
  toAlpha: 0.62,
  badgeFill: '#8f1833',
  badgeInk: '#ffffff',
} as const;

/**
 * Format the 1-based step numbers that land on the same target square so the badge stays legible
 * even on long lines with repeated recaptures (e.g. "1", "10", "1,2", "3,4,5", "…9,10").
 */
export function formatPremoveSteps(steps: readonly number[]): string {
  if (steps.length === 0) return '';
  const joined = steps.join(',');
  if (joined.length <= 5) return joined;
  const tailTwo = steps.slice(-2).join(',');
  if (tailTwo.length <= 4) return `…${tailTwo}`;
  return `…${steps[steps.length - 1]}`;
}

/** Custom Chessground square classes for every queued premove's origin and target squares. */
export function premoveHighlights(premoves: readonly QueuedPremove[]): Map<Key, string> {
  const froms = new Set<string>();
  const tos = new Set<string>();
  for (const move of premoves) {
    froms.add(move.from);
    tos.add(move.to);
  }
  const map = new Map<Key, string>();
  for (const sq of new Set([...froms, ...tos])) {
    const classes: string[] = [];
    if (tos.has(sq)) classes.push('calc-premove-to');
    if (froms.has(sq)) classes.push('calc-premove-from');
    map.set(sq as Key, classes.join(' '));
  }
  return map;
}

function badgeSvgHtml(square: string, label: string): string {
  const len = label.length;
  const height = 30;
  const width = len <= 1 ? 30 : len === 2 ? 38 : len === 3 ? 48 : len === 4 ? 58 : 66;
  const fontSize = len <= 2 ? 20 : len === 3 ? 18 : len === 4 ? 17 : 16;
  const x = 97 - width;
  const y = 3;
  const cx = x + width / 2;
  const cy = y + height / 2 + 0.5;
  return (
    `<g class="calc-premove-badge" data-square="${square}" data-steps="${label}">` +
    `<rect x="${x}" y="${y}" width="${width}" height="${height}" rx="15" ` +
    `fill="${PREMOVE_COLORS.badgeFill}" stroke="${PREMOVE_COLORS.badgeInk}" stroke-width="3" stroke-opacity="0.95"/>` +
    `<text x="${cx}" y="${cy}" fill="${PREMOVE_COLORS.badgeInk}" font-size="${fontSize}" ` +
    `font-weight="700" font-family="system-ui,-apple-system,sans-serif" ` +
    `text-anchor="middle" dominant-baseline="central">${label}</text>` +
    `</g>`
  );
}

/** Chessground autoShapes rendering ordered step pills in the top-right corner of each target square. */
export function premoveBadgeShapes(premoves: readonly QueuedPremove[]): DrawShape[] {
  const byTarget = new Map<string, number[]>();
  for (const move of premoves) {
    const list = byTarget.get(move.to);
    if (list) list.push(move.step);
    else byTarget.set(move.to, [move.step]);
  }
  const shapes: DrawShape[] = [];
  for (const [sq, steps] of byTarget) {
    const label = formatPremoveSteps(steps);
    shapes.push({
      orig: sq as Key,
      customSvg: { html: badgeSvgHtml(sq, label) },
    });
  }
  return shapes;
}
