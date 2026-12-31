import { Chess } from 'chess.js';
import { moveUci, playUci } from '../data/chessutil';
import type { NamedBranch, VariationNode } from '../data/reviewBookmarks';

let nextSeq = 1;
function newId(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${(nextSeq++).toString(36)}`;
}

export interface ExploreStepLike {
  fen: string;
  lastMove: [string, string] | null;
  feedback: { uci: string; san: string; fenBefore: string } | null;
}

/** Build a named variation branch from an Explore session history (`history[0]` is root). */
export function createBranchFromExplore(
  name: string,
  history: readonly ExploreStepLike[],
  notesByFen: Record<string, string> = {},
): NamedBranch | null {
  const root = history[0];
  if (!root || history.length < 2) return null;
  let currentList: VariationNode[] = [];
  const rootNodes = currentList;
  for (let i = 1; i < history.length; i++) {
    const step = history[i]!;
    const uci = step.feedback?.uci ?? (step.lastMove ? `${step.lastMove[0]}${step.lastMove[1]}` : '');
    let san = step.feedback?.san ?? '';
    if (!san && uci) {
      const prevFen = history[i - 1]!.fen;
      san = playUci(prevFen, uci)?.move.san ?? uci;
    }
    if (!uci) break;
    const node: VariationNode = {
      id: newId('node'),
      uci,
      san: san || uci,
      fen: step.fen,
      note: notesByFen[step.fen] ?? '',
      children: [],
    };
    currentList.push(node);
    currentList = node.children;
  }
  if (rootNodes.length === 0) return null;
  return {
    id: newId('branch'),
    name: name.trim() || 'Variation',
    rootFen: root.fen,
    moves: rootNodes,
    createdAt: Date.now(),
  };
}

/** Build a named linear branch from UCI moves starting at `rootFen`. */
export function createBranchFromUcis(
  name: string,
  rootFen: string,
  ucis: readonly string[],
  notes: readonly string[] = [],
): NamedBranch | null {
  if (ucis.length === 0) return null;
  const chess = new Chess(rootFen);
  const rootNodes: VariationNode[] = [];
  let currentList = rootNodes;
  for (let i = 0; i < ucis.length; i++) {
    const uci = ucis[i]!;
    const move = moveUci(chess, uci);
    if (!move) break;
    const node: VariationNode = {
      id: newId('node'),
      uci,
      san: move.san,
      fen: chess.fen(),
      note: (notes[i] ?? '').trim(),
      children: [],
    };
    currentList.push(node);
    currentList = node.children;
  }
  if (rootNodes.length === 0) return null;
  return {
    id: newId('branch'),
    name: name.trim() || 'Variation',
    rootFen,
    moves: rootNodes,
    createdAt: Date.now(),
  };
}

function mapNodes(
  nodes: readonly VariationNode[],
  fn: (node: VariationNode) => VariationNode | null,
): VariationNode[] {
  const out: VariationNode[] = [];
  for (const node of nodes) {
    const mappedChildren = mapNodes(node.children, fn);
    const updated = fn({ ...node, children: mappedChildren });
    if (updated) out.push(updated);
  }
  return out;
}

/** Add a move (by UCI) under `parentNodeId` (or at root when `parentNodeId` is null). */
export function addMoveToBranch(
  branch: NamedBranch,
  parentNodeId: string | null,
  uci: string,
  note = '',
): NamedBranch | null {
  const parentFen = parentNodeId ? findNode(branch.moves, parentNodeId)?.fen : branch.rootFen;
  if (!parentFen) return null;
  const played = playUci(parentFen, uci);
  if (!played) return null;

  const siblings = parentNodeId ? (findNode(branch.moves, parentNodeId)?.children ?? []) : branch.moves;
  if (siblings.some((n) => n.uci === uci)) return branch;

  const newNode: VariationNode = {
    id: newId('node'),
    uci,
    san: played.move.san,
    fen: played.chess.fen(),
    note: note.trim(),
    children: [],
  };

  if (!parentNodeId) {
    return { ...branch, moves: [...branch.moves, newNode] };
  }
  return {
    ...branch,
    moves: mapNodes(branch.moves, (node) =>
      node.id === parentNodeId ? { ...node, children: [...node.children, newNode] } : node,
    ),
  };
}

export function findNode(nodes: readonly VariationNode[], id: string): VariationNode | null {
  for (const node of nodes) {
    if (node.id === id) return node;
    const inside = findNode(node.children, id);
    if (inside) return inside;
  }
  return null;
}

export function updateNodeNote(branch: NamedBranch, nodeId: string, note: string): NamedBranch {
  return {
    ...branch,
    moves: mapNodes(branch.moves, (node) =>
      node.id === nodeId ? { ...node, note: note.trim().slice(0, 500) } : node,
    ),
  };
}

export function renameBranch(branch: NamedBranch, name: string): NamedBranch {
  const clean = name.trim();
  return clean ? { ...branch, name: clean } : branch;
}

export function deleteNode(branch: NamedBranch, nodeId: string): NamedBranch {
  return {
    ...branch,
    moves: mapNodes(branch.moves, (node) => (node.id === nodeId ? null : node)),
  };
}

/** Return the ordered sequence of VariationNodes from root to `targetNodeId` (or mainline leaf). */
export function flattenBranchPath(branch: NamedBranch, targetNodeId?: string): VariationNode[] {
  if (!targetNodeId) {
    const path: VariationNode[] = [];
    let cur = branch.moves[0];
    while (cur) {
      path.push(cur);
      cur = cur.children[0];
    }
    return path;
  }

  const acc: VariationNode[] = [];
  function dfs(nodes: readonly VariationNode[]): boolean {
    for (const node of nodes) {
      acc.push(node);
      if (node.id === targetNodeId) return true;
      if (dfs(node.children)) return true;
      acc.pop();
    }
    return false;
  }

  return dfs(branch.moves) ? acc : [];
}

function cloneNodes(nodes: readonly VariationNode[]): VariationNode[] {
  return nodes.map((node) => ({ ...node, children: cloneNodes(node.children) }));
}

/** Merge a new linear path (from Explore history) into an existing branch without duplicating shared prefixes. */
export function mergeExploreIntoBranch(
  branch: NamedBranch,
  history: readonly ExploreStepLike[],
): NamedBranch {
  if (history.length < 2 || history[0]?.fen !== branch.rootFen) return branch;
  const moves = cloneNodes(branch.moves);
  let currentSiblings = moves;
  let parentFen = branch.rootFen;
  let chess: Chess | null = null;
  let changed = false;

  for (let i = 1; i < history.length; i++) {
    const step = history[i]!;
    const uci = step.feedback?.uci ?? (step.lastMove ? `${step.lastMove[0]}${step.lastMove[1]}` : '');
    if (!uci) break;
    const existing = currentSiblings.find((n) => n.uci === uci);
    if (existing) {
      parentFen = existing.fen;
      currentSiblings = existing.children;
      chess = null;
    } else {
      if (!chess) {
        try {
          chess = new Chess(parentFen);
        } catch {
          break;
        }
      }
      const move = moveUci(chess, uci);
      if (!move) break;
      const fen = chess.fen();
      const added: VariationNode = {
        id: newId('node'),
        uci,
        san: move.san,
        fen,
        note: '',
        children: [],
      };
      currentSiblings.push(added);
      parentFen = fen;
      currentSiblings = added.children;
      changed = true;
    }
  }
  return changed ? { ...branch, moves } : branch;
}
