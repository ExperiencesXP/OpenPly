export interface ReviewBookmark {
  gameId: string;
  ply: number;
  position: string;
  game: string;
  note: string;
}

const KEY = 'openply.review-bookmarks.v1';

function isBookmark(value: unknown): value is ReviewBookmark {
  if (typeof value !== 'object' || value === null) return false;
  const item = value as Partial<ReviewBookmark>;
  return typeof item.gameId === 'string' && typeof item.ply === 'number' &&
    Number.isSafeInteger(item.ply) && item.ply >= 0 &&
    typeof item.position === 'string' && typeof item.game === 'string' && typeof item.note === 'string';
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
