import { t as tr } from '../i18n';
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
    if (!/^\d+$/.test(t)) return tr('engine.depthInteger', { label });
    const n = Number(t);
    if (n < MIN_DEPTH || n > MAX_DEPTH) return tr('engine.depthRange', { label, MIN_DEPTH, MAX_DEPTH });
    return n;
  };
  const f = parse(tr('settings.fastLabel'), fast);
  const d = parse(tr('settings.deepLabel'), deep);
  const m = parse(tr('settings.maximumLabel'), maximum);
  for (const x of [f, d, m]) if (typeof x === 'string') return { ok: false, message: x };
  const depths = { fast: f as number, deep: d as number, maximum: m as number };
  if (depths.fast > depths.deep || depths.deep > depths.maximum) {
    return { ok: false, message: tr('engine.depthOrder') };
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
  if (text.trim() === '' || !Number.isFinite(v)) return { ok: false, message: tr('engine.marginNumber') };
  if (v < 0 || v > MAX_BOUNDARY_MARGIN_PCT) return { ok: false, message: tr('engine.marginRange', { MAX_BOUNDARY_MARGIN_PCT }) };
  return { ok: true, pct: Math.round(v * 10) / 10 };
}

export type EngineHealth = 'ready' | 'busy' | 'missing';

/**
 * One word for the engine's state, for the status dot. `searching` says whether it is working now:
 * `running` only means the process is up, and it stays up after the last game.
 */
export function engineHealth(e: EngineStatus | null, searching = false): EngineHealth {
  if (!e || (!e.path && e.candidates.length === 0)) return 'missing';
  return searching ? 'busy' : 'ready';
}

/** The file name of an engine path, either slash style. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** Windows Explorer's Copy as path wraps the whole file name in quotes. */
export function pastedEnginePath(raw: string): string {
  const path = raw.trim();
  return path.length >= 2 && path.startsWith('"') && path.endsWith('"') ? path.slice(1, -1) : path;
}

export function stockfishSetup(platform: string): string {
  if (/^Win/i.test(platform)) {
    return tr('engine.windows');
  }
  if (/^Mac/i.test(platform)) {
    return tr('engine.mac');
  }
  if (/Linux/i.test(platform)) {
    return tr('engine.linux');
  }
  return tr('engine.download');
}
