import type { AppSource, OpeningRepertoire, PracticeLesson, ReviewItem } from '../data/appTypes';
import type { Claim, ClaimFamily, InsightsReport } from '../data/insightsTypes';
import type { Puzzle } from '../data/puzzleTypes';
import { claimCause } from './blunderCauses';
import type { BlunderCause, Color, Phase } from '../data/types';
import type { SessionFacts } from './puzzleCoach';

export interface TrainingFocus {
  title: string;
  family?: ClaimFamily;
  phase?: Phase;
  color?: Color;
  gameIds: readonly string[];
  position?: { fen: string; color: Color };
  /** Set for a blunder-cause claim: train only that cause. `null` is a cause this build lacks. */
  cause?: BlunderCause | null;
}

export type TrainingExercise =
  | { kind: 'repertoire'; repertoire: OpeningRepertoire; reviews: ReviewItem[] }
  | { kind: 'puzzle'; puzzle: Puzzle; reason?: 'due' | 'weak' | 'wildcard' | 'warmup' }
  | { kind: 'lesson'; lesson: PracticeLesson }
  | { kind: 'position'; fen: string; color: Color; title: string };

/** Lichess tags for a puzzle's length, source or evaluation. They name nothing to look for. */
const EMPTY_THEMES = new Set(['short', 'long', 'veryLong', 'oneMove', 'master', 'masterVsMaster', 'superGM',
  'crushing', 'advantage', 'equality', 'middlegame', 'mate', 'brilliant', 'great']);

export function teachesTheme(theme: string): boolean {
  return !EMPTY_THEMES.has(theme);
}

let nextFocus: TrainingFocus | undefined;

export function focusToday(focus: TrainingFocus): void {
  nextFocus = focus;
}

/** What "Train this" on an Insights claim asks Today for. */
export function claimFocus(claim: Claim): TrainingFocus {
  const cause = claimCause(claim.id);
  return {
    title: claim.title, family: claim.family, ...(cause !== undefined ? { cause } : {}),
    phase: claim.family === 'openings' ? 'opening' : claim.family === 'conversion' || claim.id.includes('endgame') ? 'endgame' : undefined,
    gameIds: [...new Set([...claim.example_ids, ...claim.game_ids])],
  };
}

export function takeTodayFocus(): TrainingFocus | undefined {
  const focus = nextFocus;
  nextFocus = undefined;
  return focus;
}

function endgameFocus(report: InsightsReport): boolean {
  return report.claims.some((claim) =>
    claim.kind === 'weakness' && (claim.status === 'established' || claim.status === 'emerging')
    && (claim.family === 'conversion' || claim.id.includes('endgame')),
  );
}

function groupReviews(repertoire: OpeningRepertoire, items: ReviewItem[]): TrainingExercise[] {
  const positions = new Map<string, ReviewItem[]>();
  for (const item of items) {
    const group = positions.get(item.fen);
    if (group) group.push(item);
    else positions.set(item.fen, [item]);
  }
  return [...positions.values()].map((reviews) => ({ kind: 'repertoire', repertoire, reviews }));
}

async function examplePosition(source: AppSource, focus?: TrainingFocus): Promise<TrainingExercise | null> {
  if (!focus) return null;
  if (focus.position) return { kind: 'position', title: focus.title, ...focus.position };
  for (const id of focus.gameIds.slice(0, 3)) {
    try {
      const bundle = await source.getBundle(id).catch(() => null);
      const game = bundle?.game ?? await source.getGame(id);
      const color = focus.color ?? game.user_color;
      if (!color) continue;
      const candidates = (bundle?.analysis.plies ?? []).filter((ply) =>
        ply.color === color && (!focus.phase || ply.phase === focus.phase),
      );
      const ply = candidates.reduce<(typeof candidates)[number] | undefined>(
        (best, move) => !best || move.ep_loss > best.ep_loss ? move : best, undefined,
      )?.ply;
      if (ply !== undefined) {
        const fen = bundle?.positions.find((item) => item.ply === ply)?.fen_before
          ?? (ply === 1 ? game.initial_fen : game.moves.find((item) => item.ply === ply - 1)?.fen_after);
        if (fen) return { kind: 'position', fen, color, title: focus.title };
      }
      if (focus.phase === 'opening') {
        const fen = game.moves.slice(0, Math.max(2, game.opening?.book_plies ?? 6))
          .map((move) => move.fen_after).reverse().find((position) => position.split(' ')[1] === color);
        if (fen) return { kind: 'position', fen, color, title: focus.title };
      }
    } catch {
      // An example can be removed or reanalysed between visiting Insights and training.
    }
  }
  return null;
}

/** The puzzles from the player's own games that are not there as a due review. */
function ownMistakes(exercises: readonly TrainingExercise[]): Pick<SessionFacts, 'mistakes' | 'opponent'> {
  const own = exercises.flatMap((item) =>
    item.kind === 'puzzle' && item.puzzle.origin && item.reason !== 'due' ? [item.puzzle.origin] : []);
  const opponent = own.find((origin) => origin.opponent)?.opponent;
  return { mistakes: own.length, ...(opponent ? { opponent } : {}) };
}

/** What the coach knows about a session for one blunder cause. */
export function causeFacts(exercises: readonly TrainingExercise[]): SessionFacts {
  return { attempts: 0, due: 0, ...ownMistakes(exercises), lesson: false, endgame: false, waiting: false, focus: true };
}

/** The session for a blunder-cause claim: the matching positions and nothing else, so no due
 *  reviews, lessons, example positions or other mistakes. `null` when the cause cannot be served. */
export async function planCause(source: AppSource, focus: TrainingFocus) {
  if (!focus.cause || !source.causeTraining) return null;
  const { puzzles, games, unavailable } = await source.causeTraining(focus.cause, focus.gameIds);
  const exercises: TrainingExercise[] = puzzles.map((puzzle) => ({ kind: 'puzzle', puzzle }));
  return { exercises, games, unavailable };
}

const shieldDay = 'openply.blunderShield.lastDay';

export function markShieldPlayed(): void {
  try { localStorage.setItem(shieldDay, new Date().toDateString()); } catch { /* Storage may be disabled. */ }
}

function shieldPlayedToday(): boolean {
  try { return localStorage.getItem(shieldDay) === new Date().toDateString(); } catch { return false; }
}

let requestedSet: number | undefined;
export function requestWoodpecker(id: number): void {
  requestedSet = id;
}

export function takeWoodpeckerRequest(): number | undefined {
  const id = requestedSet;
  requestedSet = undefined;
  return id;
}

/** One attempt per local day, per set. A newly rolled cycle still counts yesterday's work. */
async function dailyDrills(source: AppSource) {
  const [sets, shield] = await Promise.all([
    source.woodpeckerSets?.().catch(() => []) ?? [],
    shieldPlayedToday() ? [] : source.blunderShield?.(1).catch(() => []) ?? [],
  ]);
  const today = new Date().toDateString();
  return {
    shieldDue: shield.length > 0,
    woodpeckerDue: sets.filter((set) => !set.cycles.some((cycle) =>
      cycle.last_played !== null && new Date(cycle.last_played).toDateString() === today)),
  };
}

export async function planToday(source: AppSource, focus?: TrainingFocus) {
  const now = Date.now();
  const [repertoires, puzzles, lessons, overview, insights, position, drills, due, starters, rates, history, stats] = await Promise.all([
    source.practiceRepertoires(),
    source.listPuzzles({ source: 'game', due_before: now, include_unseen: true, limit: 1000 }),
    source.practiceLessons(),
    source.practiceOverview(),
    focus ? Promise.resolve(null) : source.getInsights({}).catch(() => null),
    examplePosition(source, focus),
    dailyDrills(source),
    source.listPuzzles({ due_before: now, limit: 32 }),
    source.listPuzzles({ source: 'lichess_starter', unscheduled: true, limit: 300 }),
    source.puzzleThemeRates?.().catch(() => []) ?? [],
    source.puzzleHistory?.(40).catch(() => []) ?? [],
    source.puzzleStats?.().catch(() => null) ?? null,
  ]);
  const reviews = await Promise.all(repertoires.map((repertoire) => source.practiceDueReviews(repertoire.id)));
  const openingItems = repertoires.flatMap((repertoire, index) => groupReviews(repertoire, reviews[index] ?? []));
  const gameIds = new Set(focus?.gameIds);
  const relatedPuzzles = puzzles.filter((puzzle) => puzzle.origin && gameIds.has(puzzle.origin.game_id));
  const dueIds = new Set(due.map(p => p.id));
  const queue = new Map([...relatedPuzzles, ...due, ...puzzles].map(p => [p.id, p]));
  const mistakeItems: TrainingExercise[] = [...queue.values()].map(puzzle =>
    ({ kind: 'puzzle', puzzle, reason: dueIds.has(puzzle.id) ? 'due' : undefined }));
  const completed = new Set(overview.progress.filter((item) => item.completions > 0).map((item) => item.lesson_id));
  const unfinished = lessons.filter((lesson) => !completed.has(lesson.id));
  const prioritiseConversion = focus?.phase === 'endgame' || focus?.family === 'conversion'
    || (insights !== null && endgameFocus(insights));
  const relevantLessons = prioritiseConversion
    ? [...unfinished.filter((lesson) => lesson.category === 'pawn_endings' || lesson.category === 'rook_endings'),
      ...unfinished.filter((lesson) => lesson.category !== 'pawn_endings' && lesson.category !== 'rook_endings')]
    : unfinished;
  const lesson = relevantLessons[0] ?? (prioritiseConversion ? lessons.find((item) => item.category === 'pawn_endings') : undefined);
  const orderedOpenings = focus?.color
    ? [...openingItems.filter((item) => item.kind === 'repertoire' && item.repertoire.color === focus.color),
      ...openingItems.filter((item) => item.kind === 'repertoire' && item.repertoire.color !== focus.color)]
    : openingItems;
  const exercises: TrainingExercise[] = [];
  if (position) exercises.push(position);
  for (let index = 0; index < 3; index++) {
    const opening = orderedOpenings[index];
    const mistake = mistakeItems[index];
    if (opening) exercises.push(opening);
    if (mistake) exercises.push(mistake);
    if (index === 0 && lesson) exercises.push({ kind: 'lesson', lesson });
  }
  // Reserve a short finish even on days with a large backlog. Prefer fresh positions
  // near the player's level, with popularity breaking ties inside each rating band.
  const recent = new Set(history.map(a => a.puzzle_id));
  // Until a rated attempt, the rating is only the starting value and says nothing about the player.
  const target = stats?.rated_attempts ? stats.rating.rating : 1000;
  const band = (p: Puzzle) => Math.floor(Math.abs(p.rating - target) / 150);
  const pool = starters.filter(p => p.source === 'lichess_starter' && !queue.has(p.id))
    .sort((a, b) => Number(recent.has(a.id)) - Number(recent.has(b.id))
      || band(a) - band(b) || b.popularity - a.popularity);
  const weak = rates.filter(r => r.rate < 0.8 && r.attempts > 0 && teachesTheme(r.theme))
    .sort((a, b) => a.rate - b.rate || b.attempts - a.attempts)
    .find(r => pool.some(p => p.themes.includes(r.theme)));
  if (weak) {
    const index = pool.findIndex(p => p.themes.includes(weak.theme));
    exercises.push({ kind: 'puzzle', puzzle: pool.splice(index, 1)[0]!, reason: 'weak' });
  }
  const quick = pool.find(p => p.moves.length <= 4) ?? pool[0];
  if (quick) {
    pool.splice(pool.indexOf(quick), 1);
    while (exercises.length < 5 && pool.length) {
      exercises.splice(exercises.length < 3 && !focus ? 0 : exercises.length, 0,
        { kind: 'puzzle', puzzle: pool.shift()!, reason: 'warmup' });
    }
    exercises.push({ kind: 'puzzle', puzzle: quick, reason: 'wildcard' });
  }
  const focusMatched = position !== null || relatedPuzzles.length > 0 || (prioritiseConversion && lesson !== undefined);
  const inSession = (test: (item: TrainingExercise) => boolean) => exercises.filter(test).length;
  const dueNow = inSession((item) => item.kind === 'repertoire' || (item.kind === 'puzzle' && item.reason === 'due'));
  const coach: SessionFacts = {
    attempts: stats?.attempts ?? history.length,
    due: dueNow,
    ...ownMistakes(exercises),
    ...(weak ? { weak: weak.theme } : {}),
    lesson: lesson !== undefined,
    endgame: !focus && prioritiseConversion && (lesson?.category === 'pawn_endings' || lesson?.category === 'rook_endings'),
    waiting: due.length + openingItems.length > dueNow,
    focus: focus !== undefined && focusMatched,
  };
  return {
    exercises, rates, coach, streak: stats?.current_streak ?? 0,
    ...drills,
    reviewCount: reviews.reduce((sum, items) => sum + items.length, 0),
    puzzleCount: puzzles.length,
    lessonCount: unfinished.length,
    focusMatched,
  };
}
