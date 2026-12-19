import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { TrainSectionDeps } from './registry';
import { mountWoodpecker } from './woodpecker/view';
import { mountBlunderShield } from './blunder-shield/view';
import { mountCalculation } from './calculation/view';
import { mountClockTrainer } from './clock/view';
import { mountPractice } from './practice/view';

/**
 * Just enough of an element for a Train section to mount on and for the test to see which
 * listeners are still attached. Every Train section shares one host element in the hub, so a
 * listener that outlives its section reacts to clicks in the next one (audit 05, finding 1).
 */
class FakeHost extends EventTarget {
  innerHTML = '';
  private readonly live = new Map<EventListenerOrEventListenerObject, string>();

  override addEventListener(type: string, listener: EventListenerOrEventListenerObject | null, options?: AddEventListenerOptions | boolean): void {
    super.addEventListener(type, listener, options);
    if (!listener) return;
    this.live.set(listener, type);
    const signal = typeof options === 'object' ? options.signal : undefined;
    signal?.addEventListener('abort', () => this.live.delete(listener));
  }

  override removeEventListener(type: string, listener: EventListenerOrEventListenerObject | null, options?: EventListenerOptions | boolean): void {
    super.removeEventListener(type, listener, options);
    if (listener) this.live.delete(listener);
  }

  get listenerCount(): number {
    return this.live.size;
  }

  querySelector(): null {
    return null;
  }

  querySelectorAll(): never[] {
    return [];
  }

  setAttribute(): void {}

  /** The click target: every action button the sections share by name resolves here. */
  closest(): { dataset: Record<string, string> } {
    return { dataset: { action: 'retry', value: 'all' } };
  }
}

/** A backend that never answers: the sections stay in their loading state. */
const pendingSource = new Proxy({}, { get: () => () => new Promise(() => undefined) });

function deps(): TrainSectionDeps & { toasts: string[] } {
  const toasts: string[] = [];
  return { source: pendingSource as TrainSectionDeps['source'], go: vi.fn(), toast: (message) => toasts.push(message), toasts };
}

const sections = [
  ['Calculation', mountCalculation],
  ['Clock', mountClockTrainer],
  ['Practice', mountPractice],
  ['Woodpecker Method', mountWoodpecker],
  ['Blunder Shield', mountBlunderShield],
] as const;

describe('Train sections release the shared host when unmounted', () => {
  let win: FakeHost;
  beforeEach(() => {
    win = new FakeHost();
    vi.stubGlobal('window', win);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  for (const [name, mount] of sections) {
    it(`${name}: no listener stays on the host after cleanup`, () => {
      const host = new FakeHost();
      const cleanup = mount(host as unknown as HTMLElement, deps());
      expect(host.listenerCount).toBeGreaterThan(0);
      cleanup();
      expect(host.listenerCount).toBe(0);
    });

    it(`${name}: a click in the next section does not reach the unmounted one`, () => {
      const host = new FakeHost();
      const d = deps();
      const cleanup = mount(host as unknown as HTMLElement, d);
      cleanup();
      const before = host.innerHTML;
      for (const type of ['click', 'change', 'input', 'keydown']) host.dispatchEvent(new Event(type));
      expect(host.innerHTML).toBe(before);
      expect(d.toasts).toEqual([]);
      expect(d.go).not.toHaveBeenCalled();
    });
  }

  it('Practice stops listening for launch requests on the window once unmounted', () => {
    const host = new FakeHost();
    const cleanup = mountPractice(host as unknown as HTMLElement, deps());
    expect(win.listenerCount).toBe(1);
    cleanup();
    expect(win.listenerCount).toBe(0);
    expect((win as unknown as Record<string, unknown>)['openplyPractice']).toBeUndefined();
  });
});
