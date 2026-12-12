import { describe, expect, it } from 'vitest';
import { PreviewPuzzleStore } from '../data/previewPuzzles';
import { coachHint } from './puzzleCoach';
import { playPuzzleMove, puzzleHint, showPuzzleSolution, startPuzzle } from './puzzles';

describe('puzzle coach', () => {
  it('identifies a fork, a pin, castling and en passant from board evidence', () => {
    expect(coachHint('4k3/7q/8/3N4/8/8/8/4K3 w - - 0 1', 'd5f6', 'idea')).toMatch(/fork/);
    expect(coachHint('4k3/8/8/8/8/8/8/4K2R w K - 0 1', 'e1g1', 'idea')).toMatch(/rook/);
    expect(coachHint('6k1/8/8/3pP3/8/8/8/6K1 w - d6 0 1', 'e5d6', 'idea')).toMatch(/only on this turn/);
    expect(coachHint('4k2q/8/8/3N4/8/8/8/4K3 w - - 0 1', 'd5f6', 'idea')).toMatch(/check/);
    expect(coachHint('3k4/4n3/8/8/8/8/8/2B1K3 w - - 0 1', 'c1g5', 'idea')).toMatch(/pin/);
  });

  it('names the exact promotion only at the last hint', () => {
    const fen = '4k3/P7/8/8/8/8/8/4K3 w - - 0 1';
    expect(coachHint(fen, 'a7a8n', 'idea')).not.toContain('knight');
    expect(coachHint(fen, 'a7a8n', 'move')).toContain('Promote to a knight');
  });

  it('plays and reviews every decision in the bundled Lichess collection', async () => {
    const puzzles = await new PreviewPuzzleStore().list({ limit: 1000 });
    expect(puzzles.length).toBeGreaterThanOrEqual(300);
    for (const puzzle of puzzles) {
      let state = startPuzzle(puzzle);
      const solution = showPuzzleSolution(state);
      for (const uci of state.solverMoves) {
        const idea = puzzleHint(state);
        expect(idea.message, puzzle.id).not.toMatch(/unavailable|undefined/);
        const piece = puzzleHint(idea);
        expect(piece.message, puzzle.id).toContain(uci.slice(0, 2));
        expect(puzzleHint(piece).message, puzzle.id).toContain(uci.slice(2, 4));
        state = playPuzzleMove(idea, uci);
      }
      expect(state.status, puzzle.id).toBe('solved');
      expect(state.played, puzzle.id).toEqual(solution.played);
      expect(solution.lastMove, puzzle.id).toEqual(state.lastMove);
    }
  }, 30_000);
});
