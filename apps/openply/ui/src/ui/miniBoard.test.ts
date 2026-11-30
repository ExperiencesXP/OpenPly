import { describe, expect, it } from 'vitest';
import { checkSquare, miniBoardClass, miniBoardInner, moveSquares, placePieces, squareCell } from './miniBoard';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

/** Every `translate(x%, y%)` in the markup, as whole cells. */
function cells(html: string, tag: string): { cls: string; col: number; row: number }[] {
  const re = new RegExp(`<${tag} class="([^"]+)" style="transform:translate\\((-?[\\d.]+)%,(-?[\\d.]+)%\\)"`, 'g');
  return [...html.matchAll(re)].map((m) => ({ cls: m[1]!, col: Number(m[2]) / 100, row: Number(m[3]) / 100 }));
}

describe('mini board geometry', () => {
  it('maps squares to screen cells for both orientations', () => {
    expect(squareCell('a1', 'white')).toEqual({ col: 0, row: 7 });
    expect(squareCell('h8', 'white')).toEqual({ col: 7, row: 0 });
    expect(squareCell('a1', 'black')).toEqual({ col: 7, row: 0 });
    expect(squareCell('e4', 'black')).toEqual({ col: 3, row: 3 });
    expect(squareCell('z9')).toBeNull();
  });

  it('places all 32 pieces of the start position on their squares', () => {
    const pieces = placePieces(START, 'white');
    expect(pieces).toHaveLength(32);
    expect(pieces.find((p) => p.square === 'e1')).toMatchObject({ role: 'king', color: 'white', col: 4, row: 7 });
    expect(pieces.find((p) => p.square === 'd8')).toMatchObject({ role: 'queen', color: 'black', col: 3, row: 0 });
    const flipped = placePieces(START, 'black');
    expect(flipped.find((p) => p.square === 'e1')).toMatchObject({ col: 3, row: 0 });
  });

  it('ignores malformed placements instead of drawing a shifted board', () => {
    expect(placePieces('')).toEqual([]);
    expect(placePieces('8/8/8 w - - 0 1')).toEqual([]);
  });

  it('reads the highlighted move from UCI or a pair', () => {
    expect(moveSquares('e7e8q')).toEqual(['e7', 'e8']);
    expect(moveSquares(['g1', 'f3'])).toEqual(['g1', 'f3']);
    expect(moveSquares('')).toEqual([]);
    expect(moveSquares(null)).toEqual([]);
  });

  it('finds the king in check', () => {
    expect(checkSquare('rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3')).toBe('e1');
    expect(checkSquare(START)).toBeNull();
    expect(checkSquare('not a fen')).toBeNull();
  });
});

describe('mini board markup', () => {
  it('positions every piece and square by whole multiples of its own size', () => {
    const fen = 'rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2';
    const html = miniBoardInner({ fen, orientation: 'white', lastMove: 'e7e5' });
    const pieces = cells(html, 'piece');
    expect(pieces).toHaveLength(32);
    for (const p of pieces) {
      expect(Number.isInteger(p.col) && p.col >= 0 && p.col <= 7).toBe(true);
      expect(Number.isInteger(p.row) && p.row >= 0 && p.row <= 7).toBe(true);
    }
    expect(pieces).toContainEqual({ cls: 'black pawn', col: 4, row: 3 });
    expect(pieces).toContainEqual({ cls: 'white pawn', col: 4, row: 4 });
    expect(cells(html, 'square')).toEqual([
      { cls: 'last-move', col: 4, row: 1 },
      { cls: 'last-move', col: 4, row: 3 },
    ]);
    // No pixel sizes anywhere: nothing depends on when or how the board was measured.
    expect(html).not.toMatch(/\dpx/);
  });

  it('draws black-oriented boards from Black side', () => {
    const html = miniBoardInner({ fen: START, orientation: 'black' });
    expect(cells(html, 'piece')).toContainEqual({ cls: 'white king', col: 3, row: 0 });
    expect(miniBoardClass('black')).toBe('cg-wrap mini-board orientation-black');
  });

  it('marks check and adds coordinates on request', () => {
    const mate = 'rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3';
    const html = miniBoardInner({ fen: mate, coordinates: true });
    expect(cells(html, 'square')).toEqual([{ cls: 'check', col: 4, row: 7 }]);
    expect(html).toContain('<coords class="ranks">');
    expect(html).toContain('<coords class="files">');
    expect(miniBoardInner({ fen: mate, check: false })).not.toContain('class="check"');
    expect(miniBoardInner({ fen: START, orientation: 'black', coordinates: true })).toContain('<coords class="files black">');
  });
});
