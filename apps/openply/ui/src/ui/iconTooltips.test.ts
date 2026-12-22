import { describe, expect, it } from 'vitest';
import { iconLabel, tooltipPosition } from './iconTooltips';

/** Just the parts of an element `iconLabel` reads; the tests run without a DOM. */
function control(text: string, attrs: Record<string, string>, svg = true): HTMLElement {
  return {
    innerText: text,
    getAttribute: (name: string) => attrs[name] ?? null,
    querySelector: () => (svg ? {} : null),
  } as unknown as HTMLElement;
}

describe('iconLabel', () => {
  it('names an icon-only control, preferring the title with its shortcut', () => {
    expect(iconLabel(control('', { 'aria-label': 'Next move', title: 'Next move (→)' }))).toBe('Next move (→)');
    expect(iconLabel(control('', { 'aria-label': 'Flip board' }))).toBe('Flip board');
    expect(iconLabel(control('×', { 'aria-label': 'Close' }, false))).toBe('Close');
  });

  it('keeps the name while the native title is held back', () => {
    expect(iconLabel(control('', { 'aria-label': 'Edit PGN for A vs B' }), 'Edit PGN')).toBe('Edit PGN');
  });

  it('leaves alone controls with a visible label, no name, or no face', () => {
    expect(iconLabel(control('Import games', { title: 'Import' }))).toBeNull();
    expect(iconLabel(control('11', { 'aria-label': 'Filters' }))).toBeNull();
    expect(iconLabel(control('', {}))).toBeNull();
    // The row-wide link over a Library row is empty: it is not an icon button.
    expect(iconLabel(control('', { 'aria-label': 'Open game' }, false))).toBeNull();
  });
});

describe('tooltipPosition', () => {
  const view = { width: 360, height: 560 };
  const tip = { width: 100, height: 24 };

  it('centres the label below the control', () => {
    expect(tooltipPosition({ left: 100, top: 40, width: 30, height: 30 }, tip, view)).toEqual({ left: 65, top: 76 });
  });

  it('flips above at the bottom edge and stays inside the sides', () => {
    expect(tooltipPosition({ left: 330, top: 530, width: 30, height: 30 }, tip, view)).toEqual({ left: 256, top: 500 });
    expect(tooltipPosition({ left: 0, top: 0, width: 20, height: 20 }, tip, view).left).toBe(4);
  });
});
