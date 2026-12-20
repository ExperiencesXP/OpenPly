import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const SRC = new URL('../', import.meta.url);

const OVERLAY_BOARDS = [
  'ui/board.ts',
  'ui/analysisBoard.ts',
  'ui/train/puzzles/board.ts',
  'ui/train/practice/board.ts',
  'ui/train/calculation/board.ts',
  'ui/train/clock/board.ts',
];

describe('last-move highlight SVG overlay', () => {
  it('draws last-move highlights in the 8x8 SVG marks layer', () => {
    const src = readFileSync(new URL('ui/boardOverlay.ts', SRC), 'utf8');
    expect(src).toMatch(/setLastMove\(/);
    expect(src).toMatch(/class:\s*'op-last-move'/);
    expect(src).toMatch(/fill:\s*'#f6f669'/);
    expect(src).toMatch(/'fill-opacity':\s*0\.55/);
    // Must render inside renderMarks before userMarks so right-click marks stay above it.
    const lastMovePos = src.indexOf("class: 'op-last-move'");
    const userMarksPos = src.indexOf('for (const m of this.userMarks)');
    expect(lastMovePos).toBeGreaterThan(-1);
    expect(lastMovePos).toBeLessThan(userMarksPos);
  });

  it('disables Chessground pixel-translated lastMove highlights on every overlay board', () => {
    for (const file of OVERLAY_BOARDS) {
      const src = readFileSync(new URL(file, SRC), 'utf8');
      expect(src, `${file} must not enable Chessground highlight.lastMove`).not.toMatch(/lastMove:\s*true/);
      expect(src, `${file} must disable Chessground highlight.lastMove`).toMatch(/lastMove:\s*false/);
      expect(src, `${file} must pass lastMove to BoardOverlay`).toMatch(/this\.overlay\.setLastMove\(/);
    }
  });
});
