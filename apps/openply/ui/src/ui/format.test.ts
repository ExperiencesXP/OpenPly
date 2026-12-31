import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { DEFAULT_LOCALE, formatPercentValue, setLocale } from '../i18n';
import { classLabel, fmtAcc, resolveClassTokens } from './format';

describe('custom class labels', () => {
  const s = { class_labels: { brilliant: 'Sigma', blunder: 'Clown' } };
  it('uses chess.com defaults unless overridden', () => {
    expect(classLabel(DEFAULT_SETTINGS, 'brilliant')).toBe('Brilliant');
    expect(classLabel(s, 'brilliant')).toBe('Sigma');
    expect(classLabel(s, 'blunder')).toBe('Clown');
    expect(classLabel(s, 'mistake')).toBe('Mistake');
  });
  it('ignores blank overrides', () => {
    expect(classLabel({ class_labels: { great: '   ' } }, 'great')).toBe('Great');
  });
  it('substitutes tokens with the right article', () => {
    expect(resolveClassTokens(' is {a:class}', 'blunder', DEFAULT_SETTINGS)).toBe(' is a blunder');
    expect(resolveClassTokens(' is {a:class}', 'inaccuracy', DEFAULT_SETTINGS)).toBe(' is an inaccuracy');
    expect(resolveClassTokens(' is {a:class}', 'blunder', s)).toBe(' is a Clown');
    expect(resolveClassTokens(' is {class}', 'brilliant', s)).toBe(' is Sigma');
    expect(resolveClassTokens(' is {class}', 'best', DEFAULT_SETTINGS)).toBe(' is best');
  });
});

it('shows accuracy and percentages in the notation of the locale', () => {
  expect([fmtAcc(81), formatPercentValue(81.44, 1)]).toEqual(['81.0', '81.4%']);
  setLocale('de-DE');
  expect([fmtAcc(81), formatPercentValue(81.44, 1)]).toEqual(['81,0', '81,4\u00a0%']);
  setLocale(DEFAULT_LOCALE);
});
