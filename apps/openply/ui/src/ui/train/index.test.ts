import { describe, expect, it, vi } from 'vitest';
import { registerTrainSection } from './registry';
import { TrainView } from './index';

/** A minimal element: attributes, a parent that can swap it, and listeners through EventTarget. */
class FakeEl extends EventTarget {
  innerHTML = '';
  parent: FakeHost | null = null;
  readonly attrs = new Map<string, string>();
  constructor(readonly cls: string) {
    super();
  }
  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  cloneNode(): FakeEl {
    const copy = new FakeEl(this.cls);
    for (const [k, v] of this.attrs) copy.attrs.set(k, v);
    return copy;
  }
  replaceWith(next: FakeEl): void {
    this.parent?.swap(this, next);
  }
  querySelectorAll(): never[] {
    return [];
  }
  querySelector(_sel?: string): FakeEl | null {
    return null;
  }
}

class FakeHost extends FakeEl {
  readonly children = new Map<string, FakeEl>([
    ['.train-tabs', new FakeEl('train-tabs')],
    ['.train-body', new FakeEl('train-body')],
  ]);
  constructor() {
    super('view');
    for (const child of this.children.values()) child.parent = this;
  }
  swap(old: FakeEl, next: FakeEl): void {
    for (const [sel, el] of this.children) {
      if (el === old) {
        this.children.set(sel, next);
        next.parent = this;
        old.parent = null;
      }
    }
  }
  override querySelector(sel: string): FakeEl | null {
    return (this.children.get(sel) as FakeEl | undefined) ?? null;
  }
}

describe('TrainView mount points', () => {
  it('gives every section a fresh host, so a listener a section forgot cannot fire in the next one', () => {
    const hosts: FakeEl[] = [];
    const leaked = vi.fn();
    // A careless section: it listens on its host and returns no cleanup.
    const careless = (host: HTMLElement) => {
      hosts.push(host as unknown as FakeEl);
      host.addEventListener('click', leaked);
    };
    registerTrainSection({ id: 'mount-test-a', label: 'A', icon: '', mount: careless });
    registerTrainSection({ id: 'mount-test-b', label: 'B', icon: '', mount: careless });

    const host = new FakeHost();
    const view = new TrainView(host as unknown as HTMLElement, { source: {} as never, go: vi.fn(), toast: vi.fn() });
    view.setActive(true, { name: 'train', section: 'mount-test-a' });
    view.setActive(true, { name: 'train', section: 'mount-test-b' });

    expect(hosts).toHaveLength(2);
    expect(hosts[1]).not.toBe(hosts[0]);
    expect(host.querySelector('.train-body')).toBe(hosts[1]);
    expect(hosts[1]!.attrs.get('aria-labelledby')).toBe('train-tab-mount-test-b');

    hosts[1]!.dispatchEvent(new Event('click'));
    // Only section B's own listener runs; section A's went away with its element.
    expect(leaked).toHaveBeenCalledTimes(1);
  });
});
