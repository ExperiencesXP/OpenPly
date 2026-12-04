import { describe, expect, it } from 'vitest';
import { restoreStudyTree, snapshotStudyTree } from './analysisStudy';
import { treeFromText } from './analysisTree';

describe('saved studies', () => {
  it('keeps comments verbatim and reopens the selected variation after JSON serialization', () => {
    const tree = treeFromText('1. e4 e5 (1... c5 {Sicilian} 2. Nf3) 2. Nf3 *')!;
    const c5 = tree.root.children[0]!.children[1]!;
    c5.comment = 'Exact text, including } and \n a line break';
    tree.goTo(c5.id);
    const saved = snapshotStudyTree(tree);
    const restored = restoreStudyTree(JSON.parse(JSON.stringify(saved)))!;
    expect(restored.current.san).toBe('c5');
    expect(restored.current.comment).toBe(c5.comment);
    expect(snapshotStudyTree(restored)).toEqual(saved);
  });

  it('rejects a damaged snapshot instead of opening a truncated line', () => {
    const tree = treeFromText('1. d4 d5 *')!;
    const saved = snapshotStudyTree(tree);
    saved.moves[1]!.uci = 'e1e8';
    expect(restoreStudyTree(saved)).toBeNull();
  });
});
