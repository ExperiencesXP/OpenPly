import type { Puzzle, PuzzleQuery } from '../data/puzzleTypes';

/** The archive's list: own-game puzzles first, then ascending rating, cut off at the limit. */
type ListPuzzles = (query: PuzzleQuery) => Promise<Puzzle[]>;

const POOL = 200;
/** How far from the player's rating each wider search looks. */
const REACH = [25, 75, 200, 500, 1200];

type Filter = Omit<PuzzleQuery, 'limit' | 'min_rating' | 'max_rating'>;

/**
 * The puzzles nearest the player's rating. The list alone would fill up with own-game puzzles of any
 * rating, so ask for a narrow band and widen it only while there are too few. A rating range is an
 * index lookup, also with the whole Lichess database.
 */
async function nearestPool(list: ListPuzzles, playerRating: number, filter: Filter = {}): Promise<Puzzle[]> {
  const rating = Math.round(playerRating);
  const found = new Map<string, Puzzle>();
  const add = async (query: PuzzleQuery) => {
    for (const puzzle of await list({ ...filter, ...query })) if (!found.has(puzzle.id)) found.set(puzzle.id, puzzle);
  };
  for (const reach of REACH) {
    await add({ limit: POOL, min_rating: Math.max(0, rating - reach), max_rating: rating + reach });
    if (found.size >= POOL) break;
  }
  if (found.size < POOL) await add({ limit: 1000 });
  return [...found.values()]
    .sort((a, b) => Math.abs(a.rating - rating) - Math.abs(b.rating - rating))
    .slice(0, POOL);
}

export function ratedPool(list: ListPuzzles, playerRating: number): Promise<Puzzle[]> {
  return nearestPool(list, playerRating);
}

/** Theme puzzles nearest the player's rating, widened until a sparse theme has given all it has. */
export function themePool(list: ListPuzzles, theme: string, playerRating: number): Promise<Puzzle[]> {
  return nearestPool(list, playerRating, { theme });
}

const RUSH_STEP = 50;
const RUSH_BELOW = 600;
const RUSH_ABOVE = 900;
const RUSH_PER_STEP = 30;

/** Puzzles for a rush, from well below the player's rating to well above it, some from each step. */
export async function rushPool(list: ListPuzzles, playerRating: number, random = Math.random): Promise<Puzzle[]> {
  const from = Math.max(0, Math.round(playerRating) - RUSH_BELOW);
  const steps = Array.from({ length: (RUSH_BELOW + RUSH_ABOVE) / RUSH_STEP }, (_, step) => from + step * RUSH_STEP);
  const found = (await Promise.all(steps.map(async (low) => {
    const high = low + RUSH_STEP - 1;
    // A large database has far more puzzles in a step than the limit. Start somewhere inside it.
    const start = low + Math.floor(random() * RUSH_STEP);
    const part = await list({ limit: RUSH_PER_STEP, min_rating: start, max_rating: high });
    return part.length >= RUSH_PER_STEP ? part : list({ limit: RUSH_PER_STEP, min_rating: low, max_rating: high });
  }))).flat();
  // A small collection may have next to nothing near this rating.
  return found.length >= 50 ? found : list({ limit: 1000 });
}
