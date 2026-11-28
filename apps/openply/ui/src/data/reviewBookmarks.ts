export interface VariationNode {
  id: string;
  uci: string;
  san: string;
  fen: string;
  note: string;
  children: VariationNode[];
}

export interface NamedBranch {
  id: string;
  name: string;
  rootFen: string;
  moves: VariationNode[];
  createdAt: number;
}

export interface ReviewBookmark {
  gameId: string;
  ply: number;
  position: string;
  game: string;
  note: string;
  branches?: NamedBranch[];
}

const KEY = 'openply.review-bookmarks.v1';

function isVariationNode(value: unknown): value is VariationNode {
  if (typeof value !== 'object' || value === null) return false;
  const node = value as Partial<VariationNode>;
  return typeof node.id === 'string' &&
    typeof node.uci === 'string' &&
    typeof node.san === 'string' &&
    typeof node.fen === 'string' &&
    typeof node.note === 'string' &&
    Array.isArray(node.children) &&
    node.children.every(isVariationNode);
}

function isNamedBranch(value: unknown): value is NamedBranch {
  if (typeof value !== 'object' || value === null) return false;
  const branch = value as Partial<NamedBranch>;
  return typeof branch.id === 'string' &&
    typeof branch.name === 'string' &&
    typeof branch.rootFen === 'string' &&
    typeof branch.createdAt === 'number' &&
    Array.isArray(branch.moves) &&
    branch.moves.every(isVariationNode);
}

function isBookmark(value: unknown): value is ReviewBookmark {
  if (typeof value !== 'object' || value === null) return false;
  const item = value as Partial<ReviewBookmark>;
  return typeof item.gameId === 'string' && typeof item.ply === 'number' &&
    Number.isSafeInteger(item.ply) && item.ply >= 0 &&
    typeof item.position === 'string' && typeof item.game === 'string' && typeof item.note === 'string' &&
    (item.branches === undefined || (Array.isArray(item.branches) && item.branches.every(isNamedBranch)));
}

export function readReviewBookmarks(): ReviewBookmark[] {
  const raw = localStorage.getItem(KEY);
  if (!raw) return [];
  const items: unknown = JSON.parse(raw);
  return Array.isArray(items) ? items.filter(isBookmark) : [];
}

export function writeReviewBookmarks(items: ReviewBookmark[]): void {
  localStorage.setItem(KEY, JSON.stringify(items));
}
