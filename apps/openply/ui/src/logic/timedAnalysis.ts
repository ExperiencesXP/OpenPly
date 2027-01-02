import { t as tr } from '../i18n';
import type { AnalysisDepth, AnalysisLimitMode, EngineTimeLimits, ReviewSettings } from '../data/types';
import { DEFAULT_DEPTHS } from './engine';

/**
 * Pure logic for time-per-position analysis (with a minimum depth) and mode-aware deepen choices.
 * Mirrors `crates/openply-engine/src/ladder.rs` and `crates/openply-engine/src/timed.rs`.
 */

export const DEFAULT_TIME_LIMITS: Readonly<EngineTimeLimits> = {
  fast_ms: 500,
  deep_ms: 2_000,
  maximum_ms: 8_000,
  min_depth: 12,
};

export const MIN_TIME_MS = 100;
export const MAX_TIME_MS = 60_000;
export const MIN_TIME_MIN_DEPTH = 6;
export const MAX_TIME_MIN_DEPTH = 30;
/** Positions already this deep (or deeper) count as covered in Time mode without re-searching. */
export const TIMED_SUFFICIENT_DEPTH = 30;

/** Hard safety ceiling (ms) matching `crates/openply-engine/src/timed.rs#time_ceiling`. */
export function timeCeilingMs(ms: number): number {
  const scaled = Math.min(120_000, Math.max(30_000, ms * 6));
  return Math.max(scaled, ms + 10_000);
}

export type LimitSettings = Pick<
  ReviewSettings,
  'analysis_limit_mode' | 'engine_depths' | 'engine_time_limits'
>;

export function isTimeMode(settings?: Pick<ReviewSettings, 'analysis_limit_mode'> | null): boolean {
  return settings?.analysis_limit_mode === 'time';
}

export function effectiveLimitMode(settings?: Pick<ReviewSettings, 'analysis_limit_mode'> | null): AnalysisLimitMode {
  return isTimeMode(settings) ? 'time' : 'depth';
}

export function effectiveTimeLimits(limits?: EngineTimeLimits | null): EngineTimeLimits {
  if (!limits) return { ...DEFAULT_TIME_LIMITS };
  const clampMs = (v: number, fallback: number) =>
    Number.isFinite(v) ? Math.min(MAX_TIME_MS, Math.max(MIN_TIME_MS, Math.round(v))) : fallback;
  const fast_ms = clampMs(limits.fast_ms, DEFAULT_TIME_LIMITS.fast_ms);
  const deep_ms = Math.max(fast_ms, clampMs(limits.deep_ms, DEFAULT_TIME_LIMITS.deep_ms));
  const maximum_ms = Math.max(deep_ms, clampMs(limits.maximum_ms, DEFAULT_TIME_LIMITS.maximum_ms));
  const min_depth = Number.isFinite(limits.min_depth)
    ? Math.min(MAX_TIME_MIN_DEPTH, Math.max(MIN_TIME_MIN_DEPTH, Math.round(limits.min_depth)))
    : DEFAULT_TIME_LIMITS.min_depth;
  return { fast_ms, deep_ms, maximum_ms, min_depth };
}

export function ladderTimeMs(limits?: EngineTimeLimits | null): [number, number, number] {
  const t = effectiveTimeLimits(limits);
  return [t.fast_ms, t.deep_ms, t.maximum_ms];
}

export function targetTimeMs(target: AnalysisDepth, limits?: EngineTimeLimits | null): number {
  const t = effectiveTimeLimits(limits);
  if (target === 'fast') return t.fast_ms;
  if (target === 'deep') return t.deep_ms;
  return t.maximum_ms;
}

/** Format milliseconds as plain seconds: `500` -> `"0.5 s"`, `2000` -> `"2 s"`, `1250` -> `"1.25 s"`. */
export function formatSeconds(ms: number): string {
  const sec = ms / 1000;
  const text = Number.isInteger(sec)
    ? String(sec)
    : sec.toFixed(2).replace(/\.?0+$/, '');
  return tr('timedAnalysis.secondsShort', { value: text });
}

/** Format milliseconds as a plain number string for an input field (`500` -> `"0.5"`). */
export function msToSecondsInput(ms: number): string {
  const sec = ms / 1000;
  return Number.isInteger(sec) ? String(sec) : sec.toFixed(2).replace(/\.?0+$/, '');
}

export type TimeLimitsValidation =
  | { ok: true; limits: EngineTimeLimits }
  | { ok: false; message: string };

function parseSecondsToMs(raw: string): number | null {
  const trimmed = raw.trim().replace(',', '.');
  if (!/^\d+(?:\.\d{1,3})?$/.test(trimmed)) return null;
  const seconds = Number(trimmed);
  if (!Number.isFinite(seconds)) return null;
  return Math.round(seconds * 1000);
}

/** Validate user-typed seconds per position (fast/deep/maximum) and minimum depth. */
export function validateTimeLimits(
  fast: string,
  deep: string,
  maximum: string,
  minDepth: string,
): TimeLimitsValidation {
  const f = parseSecondsToMs(fast);
  const d = parseSecondsToMs(deep);
  const m = parseSecondsToMs(maximum);
  const mdRaw = minDepth.trim();
  const md = /^\d+$/.test(mdRaw) ? Number(mdRaw) : NaN;
  if (f == null || d == null || m == null) {
    return { ok: false, message: tr('timedAnalysis.validationSecondsRange') };
  }
  if (
    f < MIN_TIME_MS || f > MAX_TIME_MS ||
    d < MIN_TIME_MS || d > MAX_TIME_MS ||
    m < MIN_TIME_MS || m > MAX_TIME_MS
  ) {
    return { ok: false, message: tr('timedAnalysis.validationSecondsRange') };
  }
  if (!(f <= d && d <= m)) {
    return { ok: false, message: tr('timedAnalysis.validationOrder') };
  }
  if (!Number.isInteger(md) || md < MIN_TIME_MIN_DEPTH || md > MAX_TIME_MIN_DEPTH) {
    return {
      ok: false,
      message: tr('timedAnalysis.validationMinDepthRange', {
        min: MIN_TIME_MIN_DEPTH,
        max: MAX_TIME_MIN_DEPTH,
      }),
    };
  }
  return { ok: true, limits: { fast_ms: f, deep_ms: d, maximum_ms: m, min_depth: md } };
}

/** True when a stored analysis already satisfies `target` under the current limit mode. */
export function storedSatisfiesTarget(
  storedDepth: number | null | undefined,
  storedSearchMs: number | null | undefined,
  target: AnalysisDepth,
  settings?: LimitSettings | null,
): boolean {
  if (storedDepth == null) return false;
  if (!isTimeMode(settings)) {
    const d = settings?.engine_depths ?? DEFAULT_DEPTHS;
    const want = target === 'fast' ? d.fast : target === 'deep' ? d.deep : d.maximum;
    return storedDepth >= want;
  }
  const limits = effectiveTimeLimits(settings?.engine_time_limits);
  if (storedDepth >= Math.max(TIMED_SUFFICIENT_DEPTH, limits.min_depth)) return true;
  const spent = storedSearchMs ?? 0;
  const wantMs = targetTimeMs(target, limits);
  if (storedDepth >= limits.min_depth && spent >= wantMs) return true;
  return spent >= timeCeilingMs(wantMs);
}

export interface DeepenChoice {
  target: AnalysisDepth;
  mode: AnalysisLimitMode;
  /** Target depth in Depth mode, or guaranteed minimum depth in Time mode. */
  depth: number;
  /** Target milliseconds per position in Time mode; undefined in Depth mode. */
  searchMs?: number;
}

/** Mode-aware deepen options (shallowest first, deduplicated). */
export function deepenChoices(
  storedDepth: number | null | undefined,
  storedSearchMs: number | null | undefined,
  settings?: LimitSettings | null,
): DeepenChoice[] {
  if (storedDepth == null) return [];
  if (!isTimeMode(settings)) {
    const d = settings?.engine_depths ?? DEFAULT_DEPTHS;
    const choices: DeepenChoice[] = [];
    for (const target of ['deep', 'maximum'] as const) {
      const depth = target === 'deep' ? d.deep : d.maximum;
      if (depth > storedDepth && !choices.some((c) => c.depth === depth)) {
        choices.push({ target, mode: 'depth', depth });
      }
    }
    return choices;
  }
  const limits = effectiveTimeLimits(settings?.engine_time_limits);
  if (storedDepth >= Math.max(TIMED_SUFFICIENT_DEPTH, limits.min_depth)) return [];
  const spent = storedSearchMs ?? 0;
  const choices: DeepenChoice[] = [];
  for (const target of ['deep', 'maximum'] as const) {
    const ms = targetTimeMs(target, limits);
    const covered =
      (storedDepth >= limits.min_depth && spent >= ms) ||
      spent >= timeCeilingMs(ms);
    if (!covered && !choices.some((c) => c.searchMs === ms)) {
      choices.push({ target, mode: 'time', depth: limits.min_depth, searchMs: ms });
    }
  }
  return choices;
}

/** Menu label for one deepen option, e.g. `"Deepen to depth 24"` or `"Deepen: 8 s per position"`. */
export function formatDeepenChoice(choice: DeepenChoice): string {
  if (choice.mode === 'time' && choice.searchMs != null) {
    return tr('timedAnalysis.deepenPerPosition', { time: formatSeconds(choice.searchMs) });
  }
  return tr('libraryView.library.deepenToDepth', { value: choice.depth });
}

/** Short target label for a single-option Deepen button suffix or tooltip. */
export function formatDeepenTargets(choices: readonly DeepenChoice[]): string {
  return choices
    .map((c) => (c.mode === 'time' && c.searchMs != null ? formatSeconds(c.searchMs) : String(c.depth)))
    .join(' / ');
}

/** Human label for the configured analysis target in the active mode (e.g. `"depth 18"` or `"2 s per position"`). */
export function formatConfiguredTarget(
  target: AnalysisDepth,
  settings?: LimitSettings | null,
): string {
  if (isTimeMode(settings)) {
    return tr('timedAnalysis.perPosition', { time: formatSeconds(targetTimeMs(target, settings?.engine_time_limits)) });
  }
  const d = settings?.engine_depths ?? DEFAULT_DEPTHS;
  const depth = target === 'fast' ? d.fast : target === 'deep' ? d.deep : d.maximum;
  return tr('boardView.reviewApp.depth', { value: depth });
}
