import { AnalysisTree, normaliseFen, type AnalysisNode } from './analysisTree';

export interface StudyTree {
  fen: string;
  comment: string;
  moves: { parent: number; uci: string; comment: string }[];
  selected: number;
}

export interface StudySourceGame {
  gameId: string;
  ply?: number;
}

export interface AnalysisStudy {
  id: string;
  name: string;
  sourceGame: StudySourceGame | null;
  localOnly?: boolean;
  tree: StudyTree;
}

/** Flatten the tree so long main lines survive JSON's maximum nesting depth. */
export function snapshotStudyTree(tree: AnalysisTree): StudyTree {
  const nodes = [tree.root];
  const moves: StudyTree['moves'] = [];
  let selected = 0;
  for (const [parent, node] of nodes.entries()) {
    for (const child of node.children) {
      nodes.push(child);
      moves.push({ parent, uci: child.uci, comment: child.comment });
      if (child === tree.current) selected = moves.length;
    }
  }
  return { fen: tree.root.fen, comment: tree.root.comment, moves, selected };
}

export function restoreStudyTree(snapshot: StudyTree): AnalysisTree | null {
  if (!normaliseFen(snapshot.fen)) return null;
  const tree = new AnalysisTree(snapshot.fen);
  tree.root.comment = snapshot.comment;
  const nodes: AnalysisNode[] = [tree.root];
  for (const move of snapshot.moves) {
    const parent = nodes[move.parent];
    if (!parent || parent.children.some((child) => child.uci === move.uci)) return null;
    tree.current = parent;
    const node = tree.play(move.uci);
    if (!node) return null;
    node.comment = move.comment;
    nodes.push(node);
  }
  const selected = nodes[snapshot.selected];
  if (!selected) return null;
  tree.current = selected;
  return tree;
}
