import type { EngineStatus } from '../data/appTypes';
import type { EngineDepths } from '../data/types';

export const DEFAULT_DEPTHS: EngineDepths = { fast: 12, deep: 18, maximum: 24 };
export const MIN_DEPTH = 1;
export const MAX_DEPTH = 60;

export type DepthsCheck = { ok: true; depths: EngineDepths } | { ok: false; message: string };

/** The three pass depths from the form: whole numbers, 1..60, each pass at least as deep as the last. */
export function validateDepths(fast: string, deep: string, maximum: string): DepthsCheck {
  const parse = (label: string, v: string): number | string => {
    const t = v.trim();
    if (!/^\d+$/.test(t)) return `${label} depth must be a whole number.`;
    const n = Number(t);
    if (n < MIN_DEPTH || n > MAX_DEPTH) return `${label} depth must be between ${MIN_DEPTH} and ${MAX_DEPTH}.`;
    return n;
  };
  const f = parse('Fast', fast);
  const d = parse('Deep', deep);
  const m = parse('Maximum', maximum);
  for (const x of [f, d, m]) if (typeof x === 'string') return { ok: false, message: x };
  const depths = { fast: f as number, deep: d as number, maximum: m as number };
  if (depths.fast > depths.deep || depths.deep > depths.maximum) {
    return { ok: false, message: 'Each pass must be at least as deep as the one before it.' };
  }
  return { ok: true, depths };
}

/** Boundary re-check margin, percent expected points (mirrors `grade::BOUNDARY_MARGIN_EP`). */
export const DEFAULT_BOUNDARY_MARGIN_PCT = 1.5;
export const MAX_BOUNDARY_MARGIN_PCT = 5;

export type MarginCheck = { ok: true; pct: number } | { ok: false; message: string };

/** The boundary margin from the form: a number from 0 (off) to 5, at most one decimal place. */
export function validateBoundaryMargin(text: string): MarginCheck {
  const v = Number(text.trim().replace(',', '.').replace(/%$/, ''));
  if (text.trim() === '' || !Number.isFinite(v)) return { ok: false, message: 'Enter the margin as a number, like 1.5.' };
  if (v < 0 || v > MAX_BOUNDARY_MARGIN_PCT) return { ok: false, message: `The margin goes from 0 (off) to ${MAX_BOUNDARY_MARGIN_PCT}%.` };
  return { ok: true, pct: Math.round(v * 10) / 10 };
}

export type EngineHealth = 'ready' | 'busy' | 'missing';

/** One word for the engine's state, for the status dot. */
export function engineHealth(e: EngineStatus | null): EngineHealth {
  if (!e || (!e.path && e.candidates.length === 0)) return 'missing';
  return e.running || e.active ? 'busy' : 'ready';
}

/** The file name of an engine path, either slash style. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}
