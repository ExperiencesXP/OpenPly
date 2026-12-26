import { afterEach, describe, expect, it, vi } from 'vitest';
import { readAnalysisOpeningCollapsed, writeAnalysisOpeningCollapsed } from './analysisPrefs';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('analysis opening panel collapse persistence', () => {
  it('defaults to expanded and remembers collapsed/expanded state in localStorage', () => {
    const store = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => { store.set(k, v); },
      removeItem: (k: string) => { store.delete(k); },
    });

    expect(readAnalysisOpeningCollapsed()).toBe(false);
    writeAnalysisOpeningCollapsed(true);
    expect(readAnalysisOpeningCollapsed()).toBe(true);
    writeAnalysisOpeningCollapsed(false);
    expect(readAnalysisOpeningCollapsed()).toBe(false);
  });

  it('falls back gracefully when localStorage is unavailable or throws', () => {
    const blocked = () => { throw new Error('blocked'); };
    vi.stubGlobal('localStorage', { getItem: blocked, setItem: blocked, removeItem: blocked });
    expect(readAnalysisOpeningCollapsed()).toBe(false);
    expect(() => writeAnalysisOpeningCollapsed(true)).not.toThrow();

    vi.stubGlobal('localStorage', undefined);
    expect(readAnalysisOpeningCollapsed()).toBe(false);
    expect(() => writeAnalysisOpeningCollapsed(false)).not.toThrow();
  });
});
