import { describe, expect, it } from 'vitest';
import type { EngineStatus } from '../data/appTypes';
import { pastedEnginePath, stockfishSetup, baseName, engineHealth, validateBoundaryMargin, validateDepths } from './engine';

const status = (over: Partial<EngineStatus> = {}): EngineStatus => ({
  path: 'C:\\sf\\stockfish.exe',
  name: 'Stockfish 19',
  running: false,
  candidates: [{ path: 'C:\\sf\\stockfish.exe', name: 'Stockfish 19' }],
  threads: 7,
  hash_mb: 512,
  queued: 0,
  active: null,
  ...over,
});

describe('depth validation', () => {
  it('accepts a rising ladder and returns numbers', () => {
    expect(validateDepths('12', ' 18 ', '24')).toEqual({ ok: true, depths: { fast: 12, deep: 18, maximum: 24 } });
    expect(validateDepths('20', '20', '20').ok).toBe(true);
  });

  it('rejects non-numbers, out-of-range and falling ladders with a reason', () => {
    expect(validateDepths('', '18', '24')).toEqual({ ok: false, message: 'Fast depth must be a whole number.' });
    expect(validateDepths('12', '1.5', '24').ok).toBe(false);
    expect(validateDepths('0', '18', '24')).toEqual({ ok: false, message: 'Fast depth must be between 1 and 60.' });
    expect(validateDepths('12', '18', '99')).toEqual({ ok: false, message: 'Maximum depth must be between 1 and 60.' });
    expect(validateDepths('30', '18', '24')).toEqual({ ok: false, message: 'Each pass must be at least as deep as the one before it.' });
  });
});

describe('engine health', () => {
  it('is missing without a path or candidates, busy while working, ready otherwise', () => {
    expect(engineHealth(null)).toBe('missing');
    expect(engineHealth(status({ path: null, candidates: [] }))).toBe('missing');
    expect(engineHealth(status())).toBe('ready');
    expect(engineHealth(status({ running: true }), true)).toBe('busy');
    // The process stays up after the last game, and while a paused queue searches nothing.
    expect(engineHealth(status({ running: true }))).toBe('ready');
    expect(engineHealth(status({ running: true, active: 'chesscom:1' }), false)).toBe('ready');
    expect(engineHealth(null, true)).toBe('missing');
  });

  it('takes the file name from either slash style', () => {
    expect(baseName('C:\\Chess\\stockfish\\sf.exe')).toBe('sf.exe');
    expect(baseName('/usr/bin/stockfish')).toBe('stockfish');
  });
});

describe('validateBoundaryMargin', () => {
  it('takes 0 to 5 percent and rounds to a tenth', () => {
    expect(validateBoundaryMargin('1.5')).toEqual({ ok: true, pct: 1.5 });
    expect(validateBoundaryMargin('2,25%')).toEqual({ ok: true, pct: 2.3 });
    expect(validateBoundaryMargin('0')).toEqual({ ok: true, pct: 0 });
    expect(validateBoundaryMargin('6').ok).toBe(false);
    expect(validateBoundaryMargin('-1').ok).toBe(false);
    expect(validateBoundaryMargin('abc').ok).toBe(false);
    expect(validateBoundaryMargin('').ok).toBe(false);
  });
});

describe('engine setup', () => {
  it('accepts Explorer paths and keeps spaces inside filenames', () => {
    expect(pastedEnginePath('  "C:\\Chess Tools\\sf.exe"  ')).toBe('C:\\Chess Tools\\sf.exe');
    expect(pastedEnginePath('/games/my engine')).toBe('/games/my engine');
    expect(pastedEnginePath('""')).toBe('');
    expect(pastedEnginePath('"unfinished')).toBe('"unfinished');
  });

  it('gives platform-specific installation steps and an upstream fallback', () => {
    expect(stockfishSetup('Win32')).toContain('Copy as path');
    expect(stockfishSetup('MacIntel')).toContain('brew install stockfish');
    expect(stockfishSetup('Linux x86_64')).toContain('/usr/games/stockfish');
    expect(stockfishSetup('')).toContain('stockfishchess.org/download');
  });
});
