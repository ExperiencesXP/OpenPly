import { Chess } from 'chess.js';
import { describe, expect, it, vi } from 'vitest';
import { legalDests } from './chessutil';

describe('legal board destinations', () => {
  it('reuses a position across boards but gives each board its own mutable destinations', () => {
    const fen = 'r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1';
    const first = legalDests(new Chess(fen));
    first.get('e1')!.splice(0);
    first.delete('h1');
    const board = new Chess(fen);
    const generate = vi.spyOn(board, 'moves');
    const again = legalDests(board);
    expect(generate).not.toHaveBeenCalled();
    expect(again.get('e1')).toEqual(expect.arrayContaining(['c1', 'g1']));
    expect(again.has('h1')).toBe(true);
    expect(legalDests(new Chess(fen.replace('KQkq', 'kq'))).get('e1')).not.toContain('g1');
  });

  it('follows changes of turn, en passant rights and undo on a single board', () => {
    const board = new Chess('4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1');
    const before = legalDests(board);
    board.move('d5');
    expect(legalDests(board).get('e5')).toContain('d6');
    expect(legalDests(new Chess(board.fen().replace('d6', '-'))).get('e5')).toEqual(['e6']);
    board.undo();
    expect(legalDests(board)).toEqual(before);
  });
});
