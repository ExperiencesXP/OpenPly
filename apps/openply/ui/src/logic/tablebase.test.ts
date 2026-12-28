import { describe, expect, it } from 'vitest';
import { setLanguage } from '../i18n';
import { checkTablebaseEligibility, classifyTablebaseResponse, tablebaseOutcome } from './tablebase';

describe('tablebase view and 50-move rule', () => {
  it('enforces 7-piece and no-castling eligibility', () => {
    expect(checkTablebaseEligibility('4k3/8/8/8/8/8/PPPP4/RNBQK3 w - - 0 1').eligible).toBe(false);
    expect(checkTablebaseEligibility('4k3/8/8/8/8/8/8/R3K3 w Q - 0 1').eligible).toBe(false);
    const ok = checkTablebaseEligibility('8/8/8/8/8/5k2/8/R5K1 w - - 40 30');
    expect(ok.eligible).toBe(true);
    expect(ok.halfmoveClock).toBe(40);
    expect(ok.pliesToFifty).toBe(60);
  });

  it('accounts for the 50-move rule on cursed wins, DTZ thresholds, and checkmates', () => {
    const fen = '8/8/8/8/8/5k2/p7/R5K1 w - - 80 60';
    const report = classifyTablebaseResponse(
      fen,
      {
        category: 'cursed-win',
        dtm: 25,
        dtz: 25,
        checkmate: false,
        stalemate: false,
        insufficient_material: false,
        moves: [
          { uci: 'a1e1', san: 'Re1', category: 'loss', dtm: -24, dtz: -24, checkmate: false },
          { uci: 'g1f1', san: 'Kf1', category: 'draw', dtm: 0, dtz: 0, checkmate: false },
          { uci: 'a1a2', san: 'Rxa2', category: 'loss', dtm: -10, dtz: -10, checkmate: false },
        ],
      },
      true,
    );

    // Re1 does not zero the clock: 80 + 1 + 24 = 105 > 100 -> 50-move draw
    const re1 = report.moves.find((m) => m.uci === 'a1e1')!;
    expect(re1.outcome).toBe('draw');
    expect(re1.fifty_move_draw).toBe(true);
    expect(re1.zeroing).toBe(false);

    // Rxa2 is a capture (zeroing move): clock resets to 0 -> stays a win!
    const rxa2 = report.moves.find((m) => m.uci === 'a1a2')!;
    expect(rxa2.outcome).toBe('win');
    expect(rxa2.fifty_move_draw).toBe(false);
    expect(rxa2.zeroing).toBe(true);
    expect(report.outcome).toBe('win');
  });
});

it('names an outcome in the reader\'s language', () => {
  setLanguage('de');
  try {
    expect(['win', 'draw', 'loss', 'unknown'].map(tablebaseOutcome)).toEqual(['Sieg', 'Remis', 'Niederlage', 'unknown']);
  } finally {
    setLanguage('auto');
  }
});
