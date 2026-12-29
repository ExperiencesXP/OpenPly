import { languageChoice, languages, setLanguage } from '../i18n/locale';

/**
 * Choices the interface keeps in the webview's own storage rather than in the archive. Only
 * these travel with a backup's preferences: study content, bookmarks/journal/progress (which
 * live in the archive or are per-archive data) and the day's training shield are left alone.
 */
export interface WebPreferences {
  language?: 'auto' | 'en' | 'es' | 'de';
  library_spoiler_free?: boolean;
  analysis_opening_collapsed?: boolean;
  coach_deeper_pinned?: boolean;
  coach_model_hint_seen?: boolean;
  today_coach?: boolean;
  interface_tips?: boolean;
  puzzle_sounds?: boolean;
  mistake_drill_target?: 'improve' | 'good' | 'excellent';
  coach_model_review?: string;
  coach_model_analysis?: string;
  coach_model_insights?: string;
}

const KEYS = {
  language: 'openply.language',
  spoiler: 'openply.library.spoilerFree',
  openingCollapsed: 'openply.analysis.openingCollapsed',
  deeperPinned: 'openply.coach.deeperPinned',
  modelHint: 'openply.coach.modelHintSeen',
  todayCoach: 'openply.today.coach',
  tips: 'openply.tips',
  puzzleSounds: 'openply.puzzleSounds',
  mistakeTarget: 'openply.puzzles.mistakes.target',
  modelReview: 'openply.coach.model.review',
  modelAnalysis: 'openply.coach.model.analysis',
  modelInsights: 'openply.coach.model.insights',
} as const;

function read(key: string): string | null {
  try {
    return globalThis.localStorage?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

function write(key: string, value: string | null): void {
  try {
    if (value === null) globalThis.localStorage?.removeItem(key);
    else globalThis.localStorage?.setItem(key, value);
  } catch {
    // Storage may be unavailable; the choice still holds for this session.
  }
}

function flag(key: string, fallback = false): boolean {
  const value = read(key);
  if (value === null) return fallback;
  return value === '1' || value === 'on';
}

function model(key: string): string | undefined {
  const value = read(key)?.trim();
  return value && value.length <= 200 && !/[\u0000-\u001f\u007f]/.test(value) ? value : undefined;
}

/** The current webview preferences, ready to store in a backup. */
export function collectWebPreferences(): WebPreferences {
  const language = languageChoice();
  const target = read(KEYS.mistakeTarget);
  return {
    language,
    library_spoiler_free: flag(KEYS.spoiler),
    analysis_opening_collapsed: flag(KEYS.openingCollapsed),
    coach_deeper_pinned: flag(KEYS.deeperPinned),
    coach_model_hint_seen: flag(KEYS.modelHint),
    today_coach: read(KEYS.todayCoach) !== 'off',
    interface_tips: read(KEYS.tips) !== 'off',
    puzzle_sounds: read(KEYS.puzzleSounds) === 'on',
    mistake_drill_target: target === 'good' || target === 'excellent' ? target : 'improve',
    coach_model_review: model(KEYS.modelReview),
    coach_model_analysis: model(KEYS.modelAnalysis),
    coach_model_insights: model(KEYS.modelInsights),
  };
}

function bool(value: unknown, fallback: boolean): boolean {
  return typeof value === 'boolean' ? value : fallback;
}

function modelValue(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  return trimmed && trimmed.length <= 200 && !/[\u0000-\u001f\u007f]/.test(trimmed) ? trimmed : null;
}

/**
 * Apply webview preferences brought back by a restore. Unknown or damaged values fall back to
 * their defaults instead of throwing.
 */
export function applyWebPreferences(raw: unknown): void {
  const prefs = raw && typeof raw === 'object' ? raw as Record<string, unknown> : {};
  const language = typeof prefs['language'] === 'string' && (prefs['language'] === 'auto' || prefs['language'] in languages)
    ? prefs['language']
    : 'auto';
  setLanguage(language);
  write(KEYS.language, language);

  write(KEYS.spoiler, bool(prefs['library_spoiler_free'], false) ? '1' : null);
  write(KEYS.openingCollapsed, bool(prefs['analysis_opening_collapsed'], false) ? '1' : null);
  write(KEYS.deeperPinned, bool(prefs['coach_deeper_pinned'], false) ? '1' : null);
  write(KEYS.modelHint, bool(prefs['coach_model_hint_seen'], false) ? '1' : null);
  write(KEYS.todayCoach, bool(prefs['today_coach'], true) ? null : 'off');
  write(KEYS.tips, bool(prefs['interface_tips'], true) ? null : 'off');
  write(KEYS.puzzleSounds, bool(prefs['puzzle_sounds'], false) ? 'on' : null);
  const target = prefs['mistake_drill_target'];
  write(KEYS.mistakeTarget, target === 'good' || target === 'excellent' ? target : null);
  write(KEYS.modelReview, modelValue(prefs['coach_model_review']));
  write(KEYS.modelAnalysis, modelValue(prefs['coach_model_analysis']));
  write(KEYS.modelInsights, modelValue(prefs['coach_model_insights']));
}
