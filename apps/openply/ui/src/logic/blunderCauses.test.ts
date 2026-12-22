import { afterEach, describe, expect, it } from 'vitest';
import { setLanguage } from '../i18n';
import { causeLabel } from './blunderCauses';

describe('causeLabel', () => {
  afterEach(() => setLanguage('auto'));

  it('names a cause in the interface language', () => {
    expect(causeLabel('allowed_fork')).toBe('Allowed a fork');
    setLanguage('de');
    expect(causeLabel('allowed_fork')).toBe('Gabel zugelassen');
  });

  it('keeps the label from the report for a cause it does not know', () => {
    expect(causeLabel('zugzwang', 'Ran out of moves')).toBe('Ran out of moves');
    expect(causeLabel('zugzwang')).toBe('zugzwang');
  });
});
