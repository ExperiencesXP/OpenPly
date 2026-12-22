import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { initialState, type AppState } from '../state/store';
import { EvalBar } from './panels';

/** The few element features EvalBar uses; the tests run without a DOM. */
class FakeEl {
  innerHTML = '';
  textContent = '';
  readonly attrs = new Map<string, string>();
  readonly dataset: Record<string, string> = {};
  readonly classList = { toggle: () => undefined };
  readonly style = { setProperty: () => undefined, removeProperty: () => undefined };
  private readonly children = new Map<string, FakeEl>();
  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
  querySelector(selector: string): FakeEl {
    if (!this.children.has(selector)) this.children.set(selector, new FakeEl());
    return this.children.get(selector)!;
  }
}

describe('EvalBar', () => {
  it('is hidden from assistive technology exactly while it has no value', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const scored: AppState = { ...initialState(1280, 800), bundle, gameId: bundle.game.id, screen: 'review', ply: 1 };
    const hidden: AppState = { ...scored, spoilerFree: { side: 'both', revealed: false, choices: {} } };
    const el = new FakeEl();
    const bar = new EvalBar(el as unknown as HTMLElement);

    bar.update(scored);
    const value = el.attrs.get('aria-valuenow');
    expect(value).toBeDefined();
    expect(el.attrs.has('aria-hidden')).toBe(false);

    bar.update(hidden);
    expect(el.attrs.get('aria-hidden')).toBe('true');
    expect(el.attrs.has('aria-valuenow')).toBe(false);

    // The same score comes back when the game is revealed.
    bar.update({ ...hidden, spoilerFree: { side: 'both', revealed: true, choices: {} } });
    expect(el.attrs.has('aria-hidden')).toBe(false);
    expect(el.attrs.get('aria-valuenow')).toBe(value);
  });
});
