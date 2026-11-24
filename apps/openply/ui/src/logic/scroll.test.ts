import { describe, expect, it } from 'vitest';
import { currentSection, sectionScrollTop } from './scroll';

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
});
