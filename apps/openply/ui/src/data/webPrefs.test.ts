import { afterEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n/locale';
import { applyWebPreferences, collectWebPreferences } from './webPrefs';

function storage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial));
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
  });
  return values;
}

afterEach(() => {
  setLanguage('auto');
  vi.unstubAllGlobals();
});

describe('webview preferences', () => {
  it('collects the choices that matter and applies them back exactly', () => {
    const values = storage({
      'openply.language': 'de',
      'openply.library.spoilerFree': '1',
      'openply.analysis.openingCollapsed': '1',
      'openply.coach.deeperPinned': '1',
      'openply.coach.modelHintSeen': '1',
      'openply.today.coach': 'off',
      'openply.tips': 'off',
      'openply.puzzleSounds': 'on',
      'openply.puzzles.mistakes.target': 'excellent',
      'openply.coach.model.review': 'model-a',
      'openply.puzzleBest': '999',
      'openply.blunderShield.lastDay': 'Mon Dec 28 2026',
    });
    setLanguage('de');
    const collected = collectWebPreferences();
    expect(collected).toEqual({
      language: 'de',
      library_spoiler_free: true,
      analysis_opening_collapsed: true,
      coach_deeper_pinned: true,
      coach_model_hint_seen: true,
      today_coach: false,
      interface_tips: false,
      puzzle_sounds: true,
      mistake_drill_target: 'excellent',
      coach_model_review: 'model-a',
    });
    // Per-archive data and daily state stay out of preferences.
    expect(JSON.stringify(collected)).not.toContain('999');

    const fresh = storage();
    applyWebPreferences(collected);
    expect(fresh.get('openply.language')).toBe('de');
    expect(fresh.get('openply.library.spoilerFree')).toBe('1');
    expect(fresh.get('openply.analysis.openingCollapsed')).toBe('1');
    expect(fresh.get('openply.coach.deeperPinned')).toBe('1');
    expect(fresh.get('openply.coach.modelHintSeen')).toBe('1');
    expect(fresh.get('openply.today.coach')).toBe('off');
    expect(fresh.get('openply.tips')).toBe('off');
    expect(fresh.get('openply.puzzleSounds')).toBe('on');
    expect(fresh.get('openply.puzzles.mistakes.target')).toBe('excellent');
    expect(fresh.get('openply.coach.model.review')).toBe('model-a');
    expect(fresh.get('openply.puzzleBest')).toBeUndefined();
    expect(fresh.get('openply.blunderShield.lastDay')).toBeUndefined();
    expect(values.get('openply.puzzleBest')).toBe('999');
  });

  it('turns defaults back on when the restored preferences omit them', () => {
    const values = storage({
      'openply.library.spoilerFree': '1',
      'openply.today.coach': 'off',
      'openply.puzzleSounds': 'on',
      'openply.coach.model.review': 'old-model',
    });
    applyWebPreferences({ language: 'es', today_coach: true, coach_model_review: 'new-model' });
    expect(values.get('openply.language')).toBe('es');
    expect(values.get('openply.library.spoilerFree')).toBeUndefined();
    expect(values.get('openply.today.coach')).toBeUndefined();
    expect(values.get('openply.puzzleSounds')).toBeUndefined();
    expect(values.get('openply.coach.model.review')).toBe('new-model');
  });

  it('ignores damaged or unknown values without throwing', () => {
    const values = storage({ 'openply.library.spoilerFree': '1' });
    expect(() => applyWebPreferences({
      language: 42,
      library_spoiler_free: 'yes',
      puzzle_sounds: 'on',
      mistake_drill_target: 'impossible',
      coach_model_review: 9,
      unknown: true,
    })).not.toThrow();
    expect(values.get('openply.language') ?? 'auto').toBe('auto');
    expect(values.get('openply.library.spoilerFree')).toBeUndefined();
    expect(values.get('openply.puzzleSounds')).toBeUndefined();
    expect(values.get('openply.puzzles.mistakes.target')).toBeUndefined();
    expect(values.get('openply.coach.model.review')).toBeUndefined();
    expect(() => applyWebPreferences(null)).not.toThrow();
  });
});
