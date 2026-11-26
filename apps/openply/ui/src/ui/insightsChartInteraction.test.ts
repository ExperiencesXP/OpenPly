import { describe, expect, it } from 'vitest';
import { initialChartInteraction, reduceChartInteraction, type ChartInteractionState } from './insightsChartInteraction';

const visible = (index: number, locked = false): ChartInteractionState => ({ index, locked });

describe('chart tooltip interaction state', () => {
  it('shows on hover and hides immediately when an unlocked pointer leaves', () => {
    const hovered = reduceChartInteraction(initialChartInteraction, { type: 'hover', index: 4 }, 8);
    expect(hovered).toEqual(visible(4));
    expect(reduceChartInteraction(hovered, { type: 'leave' }, 8)).toEqual(initialChartInteraction);
  });

  it('click pins the point, ignores hover and leave, then a second click unpins it', () => {
    const hovered = reduceChartInteraction(initialChartInteraction, { type: 'hover', index: 2 }, 8);
    const pinned = reduceChartInteraction(hovered, { type: 'click', index: 2 }, 8);
    expect(pinned).toEqual(visible(2, true));
    expect(reduceChartInteraction(pinned, { type: 'hover', index: 6 }, 8)).toEqual(pinned);
    expect(reduceChartInteraction(pinned, { type: 'leave' }, 8)).toEqual(pinned);
    const unpinned = reduceChartInteraction(pinned, { type: 'click', index: 2 }, 8);
    expect(unpinned).toEqual(visible(2));
    expect(reduceChartInteraction(unpinned, { type: 'leave' }, 8)).toEqual(initialChartInteraction);
  });

  it('a touch-style tap pins even without a preceding hover', () => {
    expect(reduceChartInteraction(initialChartInteraction, { type: 'click', index: 5 }, 8)).toEqual(visible(5, true));
  });

  it('Escape and outside clicks dismiss a pinned tooltip', () => {
    const pinned = visible(3, true);
    expect(reduceChartInteraction(pinned, { type: 'escape' }, 8)).toEqual(initialChartInteraction);
    expect(reduceChartInteraction(pinned, { type: 'outside' }, 8)).toEqual(initialChartInteraction);
  });

  it('arrows move through points and Enter toggles the pin without opening the game', () => {
    const first = reduceChartInteraction(initialChartInteraction, { type: 'step', key: 'ArrowRight', shift: false }, 3);
    expect(first).toEqual(visible(0));
    const next = reduceChartInteraction(first, { type: 'step', key: 'ArrowRight', shift: false }, 3);
    expect(next).toEqual(visible(1));
    const pinned = reduceChartInteraction(next, { type: 'toggle-lock' }, 3);
    expect(pinned).toEqual(visible(1, true));
    const end = reduceChartInteraction(pinned, { type: 'step', key: 'End', shift: false }, 3);
    expect(end).toEqual(visible(2, true));
    expect(reduceChartInteraction(end, { type: 'toggle-lock' }, 3)).toEqual(visible(2));
    expect(reduceChartInteraction(end, { type: 'step', key: 'Home', shift: false }, 3)).toEqual(visible(0, true));
  });

  it('clamps keyboard movement and ignores interactions when there are no points', () => {
    const last = reduceChartInteraction(visible(2), { type: 'step', key: 'ArrowRight', shift: true }, 3);
    expect(last).toEqual(visible(2));
    for (const event of [{ type: 'hover', index: 0 }, { type: 'click', index: 0 }, { type: 'step', key: 'ArrowLeft', shift: false }] as const) {
      expect(reduceChartInteraction(initialChartInteraction, event, 0)).toEqual(initialChartInteraction);
    }
  });
});
