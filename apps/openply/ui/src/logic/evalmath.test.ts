import { describe, expect, it } from 'vitest';
import { cpToWinPct, evalBarModel, formatScore, scoreToEp, scoreToWinPct, toWhitePov, whiteWinPct } from './evalmath';

describe('cpToWinPct', () => {
  it('is 50 at zero and symmetric', () => {
    expect(cpToWinPct(0)).toBeCloseTo(50, 6);
    expect(cpToWinPct(200) + cpToWinPct(-200)).toBeCloseTo(100, 6);
  });
  it('matches the Lichess curve at +100 cp', () => {
    expect(cpToWinPct(100)).toBeCloseTo(59.1, 1);
  });
  it('clamps beyond +-1000 cp', () => {
    expect(cpToWinPct(5000)).toBeCloseTo(cpToWinPct(1000), 9);
  });
});

describe('scoreToWinPct', () => {
  // The values of `win_percent` in crates/openply-analysis/src/winprob.rs.
  it.each([[5, 97.5447], [1, 97.5447], [0, 2.4553], [-1, 2.4553]])('grades mate %i like Rust', (value, pct) => {
    expect(scoreToWinPct({ kind: 'mate', value })).toBeCloseTo(pct, 3);
    expect(scoreToEp({ kind: 'mate', value })).toBeCloseTo(pct / 100, 5);
  });
  it('keeps a full evaluation bar for a mate', () => {
    expect(whiteWinPct({ kind: 'mate', value: 3 })).toBe(100);
    expect(whiteWinPct({ kind: 'mate', value: -3 })).toBe(0);
    expect(evalBarModel({ kind: 'mate', value: 3 }).valueNow).toBe(100);
  });
});

describe('formatScore', () => {
  it('formats pawns with a typographic minus', () => {
    expect(formatScore({ kind: 'cp', value: 140 })).toBe('+1.4');
    expect(formatScore({ kind: 'cp', value: -30 })).toBe('\u22120.3');
    expect(formatScore({ kind: 'cp', value: 2 })).toBe('0.0');
  });
  it('formats mate', () => {
    expect(formatScore({ kind: 'mate', value: 3 })).toBe('M3');
    expect(formatScore({ kind: 'mate', value: -2 })).toBe('\u2212M2');
  });
});

describe('toWhitePov', () => {
  it('negates for black', () => {
    expect(toWhitePov({ kind: 'cp', value: 120 }, 'b')).toEqual({ kind: 'cp', value: -120 });
    expect(toWhitePov({ kind: 'cp', value: 120 }, 'w')).toEqual({ kind: 'cp', value: 120 });
  });
});

describe('evalBarModel (ARIA meter)', () => {
  it('clamps valuenow to 0..100 and keeps both colours visible', () => {
    const big = evalBarModel({ kind: 'cp', value: 99999 });
    expect(big.valueNow).toBeLessThanOrEqual(100);
    expect(big.valueNow).toBeGreaterThanOrEqual(0);
    expect(big.whiteShare).toBeLessThanOrEqual(97);
    const neg = evalBarModel({ kind: 'cp', value: -99999 });
    expect(neg.valueNow).toBeGreaterThanOrEqual(0);
    expect(neg.whiteShare).toBeGreaterThanOrEqual(3);
  });
  it('has min 0 and max 100', () => {
    const m = evalBarModel({ kind: 'cp', value: 0 });
    expect([m.valueMin, m.valueMax]).toEqual([0, 100]);
    expect(m.valueNow).toBe(50);
  });
  it('words the value for screen readers', () => {
    expect(evalBarModel({ kind: 'cp', value: 140 }).valueText).toBe('White is better, +1.4');
    expect(evalBarModel({ kind: 'cp', value: -250 }).valueText).toBe('Black is better, \u22122.5');
    expect(evalBarModel({ kind: 'cp', value: 0 }).valueText).toBe('Position is equal, 0.0');
    expect(evalBarModel({ kind: 'mate', value: -4 }).valueText).toBe('Black mates in 4');
  });
  it('shows mate as M#', () => {
    const m = evalBarModel({ kind: 'mate', value: 5 });
    expect(m.label).toBe('M5');
    expect(m.valueNow).toBe(100);
    expect(m.leader).toBe('w');
  });
});
