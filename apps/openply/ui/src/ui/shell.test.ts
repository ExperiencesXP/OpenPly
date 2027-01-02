import { describe, expect, it, vi } from 'vitest';
import { Shell } from './shell';

describe('Shell routes', () => {
  it('opens the game before Review becomes active, so the previous game is never the one on screen', () => {
    const calls: string[] = [];
    const page = { setActive: vi.fn() };
    vi.stubGlobal('document', { title: '' });
    const shell = {
      shellEl: () => ({ dataset: {} }),
      views: new Map(),
      review: {
        open: (id: string) => calls.push(`open ${id}`),
        setActive: (active: boolean) => calls.push(`active ${active}`),
      },
      checklist: { noteReviewOpened: vi.fn() },
      library: page, player: page, opening: page, insights: page, train: page, analysis: page, settings: page,
      updateNav: vi.fn(),
      tips: { screen: vi.fn() },
    };
    const apply = (Shell.prototype as unknown as { apply(route: unknown, focus: boolean): void }).apply;
    apply.call(shell, { name: 'review', gameId: 'b' }, false);
    apply.call(shell, { name: 'library' }, false);
    vi.unstubAllGlobals();
    expect(calls).toEqual(['open b', 'active true', 'active false']);
  });
});
