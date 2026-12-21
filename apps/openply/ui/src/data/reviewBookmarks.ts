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

/**
 * Where saved positions live. In the desktop app that is the archive (`list_review_bookmarks` /
 * `save_review_bookmarks`), so notes and branches are part of the user's data like their games.
 * Without one (the browser preview, tests, an older shell) they stay in this webview's
 * localStorage, exactly as before.
 *
 * Callers read and write synchronously: with an archive connected, reads come from an in-memory
 * copy and every write replaces the stored list in order, in the background.
 */
export interface ReviewBookmarkStore {
  list(): Promise<ReviewBookmark[]>;
  save(items: ReviewBookmark[]): Promise<void>;
}

let archive: ReviewBookmarkStore | null = null;
let cache: ReviewBookmark[] = [];
let ready: Promise<void> = Promise.resolve();
let saving: Promise<void> = Promise.resolve();
let reportError: (error: unknown) => void = () => {};
/** Counts writes, so a re-read of the archive never replaces a list written after it was asked for. */
let writes = 0;

function readLocal(): ReviewBookmark[] {
  const raw = localStorage.getItem(KEY);
  if (!raw) return [];
  let items: unknown;
  try {
    items = JSON.parse(raw);
  } catch {
    // Keep the unreadable value aside instead of letting the next save overwrite it.
    try {
      localStorage.setItem(`${KEY}.unreadable`, raw);
    } catch {
      /* storage full or blocked: nothing more to keep */
    }
    return [];
  }
  return Array.isArray(items) ? items.filter(isBookmark) : [];
}

/** Archive items win for the same game and ply; local-only ones follow, in their own order. */
export function mergeReviewBookmarks(primary: ReviewBookmark[], extra: ReviewBookmark[]): ReviewBookmark[] {
  const key = (b: ReviewBookmark) => `${b.gameId}\u0000${b.ply}`;
  const seen = new Set(primary.map(key));
  return [...primary, ...extra.filter((b) => !seen.has(key(b)))];
}

export function readReviewBookmarks(): ReviewBookmark[] {
  return archive ? cache.slice() : readLocal();
}

export function writeReviewBookmarks(items: ReviewBookmark[]): void {
  if (!archive) {
    localStorage.setItem(KEY, JSON.stringify(items));
    return;
  }
  const store = archive;
  const snapshot = items.slice();
  cache = snapshot;
  writes += 1;
  // Saves run one after another, so the archive always ends with the latest list.
  saving = saving.then(() => store.save(snapshot)).catch((error: unknown) => reportError(error));
}

/**
 * Forget the saved positions of games that were just deleted. The archive deletes them with the
 * games, so this drops them from the in-memory copy (the next save sends the whole list and would
 * bring them back) and then reads the archive again, which also drops any saved under another id
 * of the same game. Without an archive they are removed from localStorage.
 */
export function forgetReviewBookmarksOfGames(gameIds: readonly string[]): Promise<void> {
  const deleted = new Set(gameIds);
  const kept = (items: ReviewBookmark[]) => items.filter((item) => !deleted.has(item.gameId));
  if (!archive) {
    try {
      const local = readLocal();
      const rest = kept(local);
      if (rest.length !== local.length) localStorage.setItem(KEY, JSON.stringify(rest));
    } catch {
      /* storage blocked: the games are deleted all the same */
    }
    return Promise.resolve();
  }
  const store = archive;
  cache = kept(cache);
  const asked = writes;
  saving = saving
    .then(async () => {
      const stored = kept((await store.list()).filter(isBookmark));
      if (writes === asked) cache = stored;
    })
    // The copy has already dropped the games' positions by id; the archive no longer has them.
    .catch(() => {});
  return saving;
}

/**
 * Move saved positions into the archive. Bookmarks still in localStorage (from before this
 * existed) are merged in once and then removed from the webview. If the archive cannot be read,
 * localStorage stays in use for this session and nothing is lost.
 */
export function connectReviewBookmarks(
  store: ReviewBookmarkStore,
  onError: (error: unknown) => void = () => {},
): Promise<void> {
  reportError = onError;
  ready = (async () => {
    let stored: ReviewBookmark[];
    try {
      stored = (await store.list()).filter(isBookmark);
    } catch (error) {
      archive = null;
      onError(error);
      return;
    }
    let local: ReviewBookmark[] = [];
    try {
      local = readLocal();
    } catch {
      local = [];
    }
    archive = store;
    cache = stored;
    if (local.length === 0) return;
    const merged = mergeReviewBookmarks(stored, local);
    try {
      await store.save(merged);
    } catch (error) {
      archive = null;
      onError(error);
      return;
    }
    cache = merged;
    try {
      localStorage.removeItem(KEY);
    } catch {
      /* the archive has them; a leftover copy merges harmlessly next time */
    }
  })();
  return ready;
}

/** Resolves once saved positions can be read (immediately without an archive). */
export function reviewBookmarksReady(): Promise<void> {
  return ready;
}

/** Resolves when every write so far has reached the archive. */
export function flushReviewBookmarks(): Promise<void> {
  return saving;
}

/** Tests: forget the archive connection and the in-memory copy. */
export function resetReviewBookmarkStore(): void {
  archive = null;
  cache = [];
  ready = Promise.resolve();
  saving = Promise.resolve();
  reportError = () => {};
  writes = 0;
}
