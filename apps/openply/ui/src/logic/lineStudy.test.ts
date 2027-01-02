import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { START_FEN } from './analysisTree';
import { setLanguage } from '../i18n/locale';
import { candidateMoves, reviewLines, traceLine } from './lineStudy';

describe('line study', () => {
  it('numbers Black starts and counts material for the first mover', () => {
    const steps = traceLine('4k3/8/8/8/8/8/r6P/4K3 b - - 0 42', ['a2h2']);
    expect(steps[0]).toMatchObject({ label: '42… Rxh2', balance: 1 });
  });

  it('accounts for en passant and recaptures', () => {
    const steps = traceLine(START_FEN, ['e2e4', 'a7a6', 'e4e5', 'd7d5', 'e5d6', 'c7d6']);
    expect(steps[4].detail).toContain('en passant');
    expect(steps.map(step => step.balance)).toEqual([0, 0, 0, 0, 1, 0]);
  });

  it('handles capture underpromotion and check', () => {
    const [step] = traceLine('r7/1P6/1k6/8/8/8/8/4K3 w - - 0 1', ['b7a8n']);
    expect(step.balance).toBe(7);
    expect(step.detail).toContain('promotes to a knight. Check.');
  });

  it('describes castling and stops at mate', () => {
    expect(traceLine('4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1', ['e1c1'])[0].detail).toContain('queenside');
    const steps = traceLine(START_FEN, ['f2f3', 'e7e5', 'g2g4', 'd8h4', 'e2e4']);
    expect(steps).toHaveLength(4);
    expect(steps[3].detail).toContain('Checkmate');
  });

  it('keeps only a legal prefix and rejects mismatched continuations', () => {
    expect(traceLine(START_FEN, ['e2e4', 'e7e5!', 'd7d5'])).toHaveLength(1);
    expect(traceLine('bad', ['e2e4'])).toEqual([]);
    expect(candidateMoves('d2d4', ['e2e4', 'e7e5'])).toEqual(['d2d4']);
    expect(candidateMoves('e2e4', [])).toEqual(['e2e4']);
  });

  it('keeps game, best and independent retry branches separate', async () => {
    const b = await new FixtureSource().getBundle('game-1');
    const p = { ...b.analysis.plies[0], uci: 'e2e4', best_uci: 'd2d4', best_pv: ['d2d4', 'd7d5'] };
    const pos = { ...b.positions[0], lines: [] };
    const next = b.positions[1];
    const lines = reviewLines(p, pos, next, 'g1f3');
    expect(lines.map(line => line.steps[0].uci)).toEqual(['e2e4', 'd2d4', 'g1f3']);
    expect(lines[0].steps[1].uci).toBe(next.lines[0].uci);
    expect(reviewLines(p, pos, { ...next, fen_before: START_FEN }, 'd2d4')).toHaveLength(2);
    expect(reviewLines(p, pos, { ...next, fen_before: START_FEN })[0].steps).toHaveLength(1);
  });

  it('gives each piece the article and case its sentence needs in German and Spanish', () => {
    const detail = (fen: string, uci: string) => traceLine(fen, [uci])[0]!.detail;
    const capture = '4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1';
    const promotion = '8/P6k/8/8/8/8/8/4K3 w - - 0 1';
    try {
      setLanguage('de');
      expect(detail(capture, 'e4d5')).toBe('Weiß schlägt einen Springer mit dem Bauern auf d5.');
      expect(detail(promotion, 'a7a8r')).toBe('Weiß zieht den Bauern von a7 nach a8 und wandelt in einen Turm um.');
      setLanguage('es');
      expect(detail(capture, 'e4d5')).toBe('Blancas capturan un caballo con el peón en d5.');
      expect(detail(promotion, 'a7a8r')).toBe('Blancas mueven el peón de a7 a a8 y promocionan a torre.');
    } finally {
      setLanguage('auto');
    }
  });
});
