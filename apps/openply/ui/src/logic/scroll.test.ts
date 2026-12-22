import { describe, expect, it } from 'vitest';
import { currentSection, isAtBottom, isScrollKey, sectionScrollTop } from './scroll';

describe('sectionScrollTop', () => {
  const base = { bodyTop: 100, scrollTop: 0, maxScroll: 2000, stickyOffset: 0 };
  it('puts the section just under the top edge', () => {
    expect(sectionScrollTop({ ...base, cardTop: 600 })).toBe(492);
  });
  it('accounts for the scroll already done and the sticky section list', () => {
    expect(sectionScrollTop({ ...base, scrollTop: 300, cardTop: 400, stickyOffset: 44 })).toBe(548);
  });
  it('clamps to the scrollable range', () => {
    expect(sectionScrollTop({ ...base, cardTop: 99_999 })).toBe(2000);
    expect(sectionScrollTop({ ...base, scrollTop: 50, cardTop: 90 })).toBe(32);
    expect(sectionScrollTop({ ...base, cardTop: 0 })).toBe(0);
  });
});

describe('currentSection', () => {
  const tops = [
    { id: 'a', top: -400 },
    { id: 'b', top: -10 },
    { id: 'c', top: 300 },
  ];
  it('is the last section that reached the edge', () => {
    expect(currentSection(tops, 0, false)).toBe('b');
    expect(currentSection(tops, 320, false)).toBe('c');
  });
  it('falls back to the first section and to the last at the bottom', () => {
    expect(currentSection([{ id: 'a', top: 50 }], 0, false)).toBe('a');
    expect(currentSection(tops, 0, true)).toBe('c');
    expect(currentSection([], 0, false)).toBeNull();
  });
  it('keeps the requested section when the end of the page clamps the jump', () => {
    expect(currentSection(tops, 0, true, 'b')).toBe('b');
    expect(currentSection(tops, 0, false, 'c')).toBe('c');
    expect(currentSection(tops, 0, true, 'gone')).toBe('c');
  });
});

describe('isAtBottom', () => {
  it('is the end of a scrolled page, allowing for rounding', () => {
    expect(isAtBottom(499, 500)).toBe(true);
    expect(isAtBottom(498, 500)).toBe(false);
  });
  it('is false for a page that does not scroll', () => {
    expect(isAtBottom(0, 0)).toBe(false);
  });
});

describe('isScrollKey', () => {
  it('counts paging keys outside form controls only', () => {
    expect(isScrollKey('PageUp', false)).toBe(true);
    expect(isScrollKey(' ', true)).toBe(false);
    expect(isScrollKey('a', false)).toBe(false);
  });
});
