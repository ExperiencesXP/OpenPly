import { describe, expect, it } from 'vitest';
import { markCurrentMove } from './moves';

/** A move button: its class list, attributes and `data-ply`. */
class FakeButton {
  readonly classes = new Set<string>();
  readonly attrs = new Map<string, string>();
  readonly classList = {
    add: (c: string) => void this.classes.add(c),
    remove: (c: string) => void this.classes.delete(c),
  };
  constructor(readonly ply: number) {}
  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
}

class FakeList {
  readonly buttons = [1, 2, 3, 4].map((ply) => new FakeButton(ply));
  querySelectorAll(selector: string): FakeButton[] {
    expect(selector).toBe('.is-current, [aria-current]');
    return this.buttons.filter((b) => b.classes.has('is-current') || b.attrs.has('aria-current'));
  }
  querySelector(selector: string): FakeButton | null {
    const ply = Number(/data-ply="(\d+)"/.exec(selector)?.[1]);
    return this.buttons.find((b) => b.ply === ply) ?? null;
  }
}

describe('markCurrentMove', () => {
  it('leaves exactly one move marked current, for sighted and screen-reader users alike', () => {
    const list = new FakeList();
    const root = list as unknown as ParentNode;
    markCurrentMove(root, 1);
    markCurrentMove(root, 2);
    markCurrentMove(root, 4);
    const current = list.buttons.filter((b) => b.attrs.get('aria-current') === 'true');
    expect(current.map((b) => b.ply)).toEqual([4]);
    expect(list.buttons.filter((b) => b.classes.has('is-current')).map((b) => b.ply)).toEqual([4]);
  });

  it('clears the marker when the ply has no button (the start position)', () => {
    const list = new FakeList();
    const root = list as unknown as ParentNode;
    markCurrentMove(root, 3);
    expect(markCurrentMove(root, 0)).toBeNull();
    expect(list.buttons.some((b) => b.attrs.has('aria-current') || b.classes.has('is-current'))).toBe(false);
  });
});
