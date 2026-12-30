import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { fasterThreads, nextTip } from './tips';

const st = DEFAULT_SETTINGS;

describe('first-time tips', () => {
  it('offers the tour first, then the tips of the screen in order', () => {
    expect(nextTip('settings', new Set(), st, false)).toBe('welcome');
    expect(nextTip('review', new Set(['welcome']), st, false)).toBe('review');
    expect(nextTip('review', new Set(['welcome', 'review']), st, false)).toBe('coach');
    expect(nextTip('review', new Set(['welcome', 'review', 'coach']), st, false)).toBeNull();
    expect(nextTip('settings', new Set(['welcome']), st, false)).toBeNull();
  });

  it('puts the speed tip first during a long analysis, only where analysis is shown', () => {
    expect(nextTip('library', new Set(), st, true)).toBe('speed');
    expect(nextTip('train', new Set(), st, true)).toBe('welcome');
    expect(nextTip('library', new Set(['speed']), st, true)).toBe('welcome');
  });

  it('leaves out tips about options that are already on', () => {
    const on = { ...st, cloud_evals: true, analysis_depth: 'fast' as const, engine_threads: 6, coach_ai_provider: 'ollama' as const };
    expect(nextTip('library', new Set(['welcome', 'library']), on, true)).toBeNull();
    expect(nextTip('analysis', new Set(['welcome', 'analysis']), on, false)).toBeNull();
    expect(nextTip('review', new Set(['welcome', 'review']), on, false)).toBeNull();
  });

  it('avoids duplicating welcome, library and import tips while the first-start checklist is active', () => {
    expect(nextTip('library', new Set(), st, false, true)).toBeNull();
    expect(nextTip('import', new Set(), st, false, true)).toBeNull();
    // Other screen tips and the online-options notice still show when relevant.
    expect(nextTip('analysis', new Set(), st, false, true)).toBe('analysis');
    expect(nextTip('analysis', new Set(['analysis']), st, false, true)).toBe('online');
    expect(nextTip('library', new Set(), st, true, true)).toBe('speed');
  });

  it('suggests half of the processor, and nothing on small machines', () => {
    expect(fasterThreads(15)).toBe(8);
    expect(fasterThreads(7)).toBe(4);
    expect(fasterThreads(3)).toBeNull();
    expect(fasterThreads(undefined)).toBeNull();
  });
});
