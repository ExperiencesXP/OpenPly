import { describe, expect, it } from 'vitest';
import {
  addMoveToBranch,
  createBranchFromUcis,
  deleteNode,
  flattenBranchPath,
  mergeExploreIntoBranch,
  renameBranch,
  updateNodeNote,
} from './variationTree';

const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

describe('variationTree', () => {
  it('builds named branches, attaches nested sub-lines and per-move notes, and flattens paths', () => {
    let branch = createBranchFromUcis('King Pawn', START_FEN, ['e2e4', 'e7e5'], ['Controls d5', 'Classical'])!;
    expect(branch.name).toBe('King Pawn');
    expect(branch.moves[0]!.san).toBe('e4');
    expect(branch.moves[0]!.note).toBe('Controls d5');

    const e4Id = branch.moves[0]!.id;
    branch = addMoveToBranch(branch, e4Id, 'c7c5', 'Sicilian')!;
    expect(branch.moves[0]!.children).toHaveLength(2);
    const c5Id = branch.moves[0]!.children[1]!.id;

    branch = updateNodeNote(branch, c5Id, 'Asymmetric reply');
    branch = renameBranch(branch, 'Openings');
    expect(branch.name).toBe('Openings');

    const pathToSicilian = flattenBranchPath(branch, c5Id);
    expect(pathToSicilian.map((n) => n.san)).toEqual(['e4', 'c5']);
    expect(pathToSicilian[1]!.note).toBe('Asymmetric reply');

    // Merge another explore path into the same branch
    const merged = mergeExploreIntoBranch(branch, [
      { fen: START_FEN, lastMove: null, feedback: null },
      { fen: branch.moves[0]!.fen, lastMove: ['e2', 'e4'], feedback: { uci: 'e2e4', san: 'e4', fenBefore: START_FEN } },
      { fen: branch.moves[0]!.children[1]!.fen, lastMove: ['c7', 'c5'], feedback: { uci: 'c7c5', san: 'c5', fenBefore: branch.moves[0]!.fen } },
      { fen: '', lastMove: ['g1', 'f3'], feedback: { uci: 'g1f3', san: 'Nf3', fenBefore: branch.moves[0]!.children[1]!.fen } },
    ]);
    expect(merged.moves[0]!.children[1]!.children[0]!.san).toBe('Nf3');

    const pruned = deleteNode(merged, c5Id);
    expect(pruned.moves[0]!.children).toHaveLength(1);
  });

  it('backtracks cleanly in flattenBranchPath and preserves immutability in mergeExploreIntoBranch', () => {
    let branch = createBranchFromUcis('Lines', START_FEN, ['e2e4', 'e7e5', 'g1f3', 'b8c6'])!;
    branch = addMoveToBranch(branch, branch.moves[0]!.id, 'c7c5')!;
    const c5 = branch.moves[0]!.children[1]!;
    branch = addMoveToBranch(branch, c5.id, 'g1f3')!;
    const nf3Side = branch.moves[0]!.children[1]!.children[0]!;

    // Must backtrack past the 1...e5 2.Nf3 Nc6 branch without leaking its nodes into the path.
    expect(flattenBranchPath(branch, nf3Side.id).map((n) => n.san)).toEqual(['e4', 'c5', 'Nf3']);
    expect(flattenBranchPath(branch, 'missing-id')).toEqual([]);

    const beforeSnapshot = JSON.stringify(branch);
    const merged = mergeExploreIntoBranch(branch, [
      { fen: START_FEN, lastMove: null, feedback: null },
      { fen: branch.moves[0]!.fen, lastMove: ['e2', 'e4'], feedback: { uci: 'e2e4', san: 'e4', fenBefore: START_FEN } },
      { fen: '', lastMove: ['e7', 'e6'], feedback: { uci: 'e7e6', san: 'e6', fenBefore: branch.moves[0]!.fen } },
      { fen: '', lastMove: ['d2', 'd4'], feedback: { uci: 'd2d4', san: 'd4', fenBefore: '' } },
    ]);
    // Original branch stays untouched; merged branch gains 1...e6 2.d4.
    expect(JSON.stringify(branch)).toBe(beforeSnapshot);
    expect(merged.moves[0]!.children.map((n) => n.san)).toEqual(['e5', 'c5', 'e6']);
    expect(merged.moves[0]!.children[2]!.children[0]!.san).toBe('d4');
  });
});
