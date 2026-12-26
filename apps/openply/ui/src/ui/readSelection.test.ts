import { describe, expect, it } from 'vitest';
import { menuPosition, textLanguage } from './readSelection';

const inside = (lang: string | null) => ({ closest: () => (lang === null ? null : { getAttribute: () => lang }) }) as unknown as Element;

describe('textLanguage', () => {
  it.each([['en', 'en'], ['de-AT', 'de'], ['fr', 'fr'], ['zh-Hans', 'zh'], ['tlh', null], ['', null], [null, null]])('%j is read as %j', (lang, expected) => {
    expect(textLanguage(inside(lang))).toBe(expected);
  });
});

describe('menuPosition', () => {
  const view = { width: 360, height: 640 };
  it('opens at the pointer and stays inside the window', () => {
    expect(menuPosition({ x: 20, y: 30 }, { width: 168, height: 80 }, view)).toEqual({ left: 20, top: 30 });
    expect(menuPosition({ x: 350, y: 630 }, { width: 168, height: 80 }, view)).toEqual({ left: 188, top: 556 });
  });
});
