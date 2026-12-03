import { afterEach, describe, expect, it, vi } from 'vitest';
import { boardAnimation, prefersReducedMotion, scrollBehavior } from './motion';

function stubMotion(reduce: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: reduce && query === '(prefers-reduced-motion: reduce)',
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('reduced motion', () => {
  it('animates normally when the system does not ask otherwise', () => {
    stubMotion(false);
    expect(prefersReducedMotion()).toBe(false);
    expect(scrollBehavior()).toBe('smooth');
    expect(boardAnimation(190)).toEqual({ enabled: true, duration: 190 });
  });

  it('jumps instead of gliding when it does', () => {
    stubMotion(true);
    expect(prefersReducedMotion()).toBe(true);
    expect(scrollBehavior()).toBe('auto');
    expect(boardAnimation(190)).toEqual({ enabled: false, duration: 190 });
  });

  it('assumes motion is fine where matchMedia does not exist', () => {
    expect(prefersReducedMotion()).toBe(false);
  });
});
