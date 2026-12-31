import { Chess } from 'chess.js';
import type { BlunderCause, MissDelay } from './types';
import { DEFAULT_MISS_DELAY, pickMissDays } from '../logic/missDelay';
import starterCsv from '../../../../../crates/openply-puzzles/data/lichess-starter.csv?raw';
import {
  MAX_WOODPECKER_NAME_LEN,
  type AttemptOutcome, type AttemptRecord, type GlickoRating, type LichessPuzzleInfo, type Puzzle, type PuzzleCounts,
  type PuzzleGeneration, type PuzzleQuery, type PuzzleStats, type ThemeSolveRate,
  type WoodpeckerCycle, type WoodpeckerOptions, type WoodpeckerProgress, type WoodpeckerSet,
} from './puzzleTypes';

export { MAX_WOODPECKER_NAME_LEN };

export function validateWoodpeckerName(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) throw new Error('woodpecker set name cannot be empty');
  if ([...trimmed].length > MAX_WOODPECKER_NAME_LEN) {
    throw new Error(`woodpecker set name must be ${MAX_WOODPECKER_NAME_LEN} characters or fewer`);
  }
  return trimmed;
}

interface StoredWoodpeckerSet {
  id: number;
  options: WoodpeckerOptions;
  items: Puzzle[];
  cycles: WoodpeckerCycle[];
  step: number;
  pending_ms: number;
}
import { retryEligible, type PlyAnalysis, type ReviewBundle, type Score } from './types';

/** Puzzle theme of each motif id, as `themes` in `openply-puzzles` maps it. A motif without one adds none. */
const MOTIF_THEME: Record<string, string> = {
  fork: 'fork',
  pin_absolute: 'pin',
  pin_relative: 'pin',
  skewer: 'skewer',
  hanging_piece: 'hangingPiece',
  discovered_attack: 'discoveredAttack',
  trapped_piece: 'trappedPiece',
  back_rank_threat: 'backRankMate',
  overloaded_defender: 'deflection',
  deflection: 'deflection',
  double_check: 'doubleCheck',
  discovered_check: 'discoveredCheck',
  removed_defender: 'capturingDefender',
  decoy: 'attraction',
  interference: 'interference',
  intermezzo: 'intermezzo',
  x_ray: 'xRayAttack',
  zugzwang: 'zugzwang',
};

function parseStarter(): Puzzle[] {
  return starterCsv.trim().split(/\r?\n/).slice(1).map((line) => {
    const f = line.split(',');
    return {
      id: f[0] as string, fen: f[1] as string, moves: (f[2] as string).split(' '), convention: 'opponent-first',
      rating: Number(f[3]), rating_deviation: Number(f[4]), popularity: Number(f[5]), plays: Number(f[6]),
      themes: (f[7] ?? '').split(' ').filter(Boolean), game_url: f[8] || null,
      opening_tags: (f[9] ?? '').split(' ').filter(Boolean), source: 'lichess_starter', origin: null,
      accepted_moves: [], daily_date: f[10] ? Number(f[10]) : null,
    };
  });
}

function hash(text: string): number {
  let value = 0xcbf29ce4;
  for (const byte of new TextEncoder().encode(text)) value = Math.imul(value ^ byte, 0x1000001b3) >>> 0;
  return value;
}

/** Browser-only adapter over the same starter data and wire shapes as the desktop backend. */
export class PreviewPuzzleStore {
  private puzzles = new Map(parseStarter().map((puzzle) => [puzzle.id, puzzle]));
  private attempts: AttemptRecord[] = [];
  private rating: GlickoRating = { rating: 1500, deviation: 200, volatility: 0.06 };
  private reviews = new Map<string, { dueAt: number; lapses: number }>();
  private woodpecker = new Map<number, StoredWoodpeckerSet>();
  private nextWoodpeckerId = 1;
  private woodpeckerSeeded = false;

  private toWoodpeckerSet(entry: StoredWoodpeckerSet): WoodpeckerSet {
    const active = entry.cycles.at(-1)!;
    return {
      id: entry.id,
      options: { ...entry.options, themes: [...entry.options.themes] },
      cycles: entry.cycles.map((cycle) => ({ ...cycle })),
      puzzle: entry.items[active.completed]!,
      step: entry.step,
      pending_ms: entry.pending_ms,
    };
  }

  async woodpeckerSets(): Promise<WoodpeckerSet[]> {
    if (!this.woodpeckerSeeded) {
      this.woodpeckerSeeded = true;
      if (this.woodpecker.size === 0) {
        const items = [...this.puzzles.values()].slice(0, 25);
        if (items.length === 25) {
          const id = this.nextWoodpeckerId++;
          this.woodpecker.set(id, {
            id,
            options: { source: 'lichess', size: 25, min_rating: null, max_rating: null, themes: [] },
            items,
            cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 0, last_played: null }],
            step: 0,
            pending_ms: 0,
          });
        }
      }
    }
    return [...this.woodpecker.values()].sort((a, b) => b.id - a.id).map((entry) => this.toWoodpeckerSet(entry));
  }

  async createWoodpecker(options: WoodpeckerOptions, games: Puzzle[] = []): Promise<WoodpeckerSet> {
    this.woodpeckerSeeded = true;
    const name = options.name != null ? validateWoodpeckerName(options.name) : undefined;
    if (![25, 50, 100, 200].includes(options.size)
      || (options.min_rating != null && options.max_rating != null && options.min_rating > options.max_rating)) {
      throw new Error('Check the set size, source and rating range.');
    }
    const pool = options.source === 'game'
      ? games.filter((p) => p.source === 'game')
      : [...this.puzzles.values()].filter((p) =>
          p.rating >= (options.min_rating ?? 0)
          && p.rating <= (options.max_rating ?? Number.MAX_SAFE_INTEGER)
          && (options.themes.length === 0 || p.themes.some((t) => options.themes.includes(t))));
    if (pool.length < options.size) {
      throw new Error(`Found only ${pool.length} of ${options.size} puzzles. Widen your filters, analyse more games or choose a smaller set.`);
    }
    const id = this.nextWoodpeckerId++;
    const stored: StoredWoodpeckerSet = {
      id,
      options: { ...options, ...(name !== undefined ? { name } : {}), themes: [...options.themes] },
      items: pool.slice(0, options.size),
      cycles: [{ cycle: 1, completed: 0, solved: 0, elapsed_ms: 0, last_played: null }],
      step: 0,
      pending_ms: 0,
    };
    this.woodpecker.set(id, stored);
    return this.toWoodpeckerSet(stored);
  }

  async saveWoodpecker(progress: WoodpeckerProgress): Promise<WoodpeckerSet> {
    const entry = this.woodpecker.get(progress.set_id);
    if (!entry) throw new Error(`unknown woodpecker set ${progress.set_id}`);
    const active = entry.cycles.at(-1)!;
    if (active.cycle !== progress.cycle || active.completed !== progress.slot || progress.elapsed_ms < entry.pending_ms) {
      throw new Error('Progress changed. Reopen this set to resume.');
    }
    const finished = progress.solved !== null;
    active.elapsed_ms = active.elapsed_ms - entry.pending_ms + progress.elapsed_ms;
    entry.pending_ms = finished ? 0 : progress.elapsed_ms;
    entry.step = finished ? 0 : progress.step;
    if (finished) {
      active.completed += 1;
      active.solved += Number(progress.solved);
      active.last_played = Date.now();
      if (active.completed === entry.options.size) {
        entry.cycles.push({ cycle: active.cycle + 1, completed: 0, solved: 0, elapsed_ms: 0, last_played: null });
      }
    }
    return this.toWoodpeckerSet(entry);
  }

  async renameWoodpecker(id: number, name: string): Promise<WoodpeckerSet> {
    const trimmed = validateWoodpeckerName(name);
    const entry = this.woodpecker.get(id);
    if (!entry) throw new Error(`unknown woodpecker set ${id}`);
    const key = trimmed.toLowerCase();
    for (const other of this.woodpecker.values()) {
      if (other.id !== id && other.options.name?.trim().toLowerCase() === key) {
        throw new Error('a woodpecker set with that name already exists');
      }
    }
    entry.options = { ...entry.options, name: trimmed };
    return this.toWoodpeckerSet(entry);
  }

  async deleteWoodpecker(id: number): Promise<boolean> {
    return this.woodpecker.delete(id);
  }

  async counts(): Promise<PuzzleCounts> {
    const values = [...this.puzzles.values()];
    const starter = values.filter((p) => p.source === 'lichess_starter').length;
    const downloaded = values.filter((p) => p.source === 'lichess').length;
    const game = values.filter((p) => p.source === 'game').length;
    return { starter, downloaded, game, total: values.length };
  }

  async list(query: PuzzleQuery): Promise<Puzzle[]> {
    return [...this.puzzles.values()].filter((puzzle) =>
      (query.id === undefined || query.id === puzzle.id)
      && (!query.unscheduled || !this.reviews.has(puzzle.id))
      && (!query.source || puzzle.source === query.source)
      && (!query.theme || puzzle.themes.includes(query.theme))
      && (query.min_rating === undefined || puzzle.rating >= query.min_rating)
      && (query.max_rating === undefined || puzzle.rating <= query.max_rating)
      && (query.due_before === undefined || (this.reviews.get(puzzle.id)?.dueAt ?? (query.include_unseen && puzzle.source === 'game' ? 0 : Number.POSITIVE_INFINITY)) <= query.due_before),
    ).sort((a, b) => a.rating - b.rating || a.id.localeCompare(b.id)).slice(0, query.limit);
  }

  async daily(date: string): Promise<Puzzle | null> {
    const pool = [...this.puzzles.values()].filter((p) => p.source !== 'game').sort((a, b) => a.id.localeCompare(b.id));
    return pool[hash(date) % pool.length] ?? null;
  }

  importPuzzles(puzzles: Puzzle[]): number {
    let inserted = 0;
    for (const puzzle of puzzles) {
      if (!this.puzzles.has(puzzle.id)) inserted += 1;
      this.puzzles.set(puzzle.id, puzzle);
    }
    return inserted;
  }

  async generate(bundles: ReviewBundle[], includeOpponent: boolean): Promise<PuzzleGeneration> {
    const generated = bundles.flatMap((bundle) => generateFromBundle(bundle, includeOpponent));
    return { games: bundles.length, generated: generated.length, inserted: this.importPuzzles(generated) };
  }

  /** Preview stand-in for the cause selector: stores and returns only the owner's matching plies. */
  generateForCause(bundles: ReviewBundle[], cause: BlunderCause): Puzzle[] {
    const generated = bundles.flatMap((bundle) => {
      const owner = bundle.game.user_color;
      if (!owner) return [];
      const plies = bundle.analysis.plies.filter((ply) =>
        ply.color === owner && ply.class === 'blunder' && ply.blunder_cause === cause);
      return generateFromBundle({ ...bundle, analysis: { ...bundle.analysis, plies } }, false)
        .map((puzzle) => ({ ...puzzle, origin: { ...puzzle.origin!, blunder_cause: cause } }));
    });
    this.importPuzzles(generated);
    return generated.sort((a, b) => a.rating - b.rating || a.id.localeCompare(b.id));
  }

  async record(puzzleId: string, solved: boolean, mode: string, rated = false, delay: MissDelay = DEFAULT_MISS_DELAY): Promise<AttemptOutcome> {
    const before = this.rating.rating;
    const counts = rated || mode === 'rated';
    if (counts) this.rating = { ...this.rating, rating: Math.max(100, before + (solved ? 14 : -18)), deviation: Math.max(30, this.rating.deviation * 0.94) };
    this.attempts.unshift({ puzzle_id: puzzleId, mode, solved, played_at: Date.now(), rating_before: before, rating_after: this.rating.rating, deviation_after: this.rating.deviation, volatility_after: this.rating.volatility, rated: counts });
    const puzzle = this.puzzles.get(puzzleId);
    let dueAt: number | null = null;
    if (puzzle?.source === 'game' || !solved) {
      const previous = this.reviews.get(puzzleId)?.lapses ?? 0;
      const lapses = solved ? 0 : previous + 1;
      const days = solved ? 21 : pickMissDays(delay);
      dueAt = Date.now() + days * 86_400_000;
      this.reviews.set(puzzleId, { dueAt, lapses });
    } else this.reviews.delete(puzzleId);
    return { rating: this.rating, due_at: dueAt };
  }

  async stats(): Promise<PuzzleStats> {
    return { rating: this.rating, attempts: this.attempts.length, solved: this.attempts.filter((a) => a.solved).length, rated_attempts: this.attempts.filter((a) => a.rated).length, current_streak: this.attempts.findIndex((a) => !a.solved) < 0 ? this.attempts.length : this.attempts.findIndex((a) => !a.solved) };
  }

  async history(limit: number, ratedOnly = false): Promise<AttemptRecord[]> {
    return this.attempts.filter((a) => a.rated || !ratedOnly).slice(0, limit);
  }

  async themeRates(): Promise<ThemeSolveRate[]> {
    const rates = new Map<string, { attempts: number; solved: number }>();
    for (const attempt of this.attempts) {
      for (const theme of this.puzzles.get(attempt.puzzle_id)?.themes ?? []) {
        const current = rates.get(theme) ?? { attempts: 0, solved: 0 };
        current.attempts += 1;
        current.solved += Number(attempt.solved);
        rates.set(theme, current);
      }
    }
    return [...rates].map(([theme, value]) => ({ theme, ...value, rate: value.solved / value.attempts })).sort((a, b) => b.attempts - a.attempts);
  }

  async removeDownloaded(): Promise<number> {
    const before = this.puzzles.size;
    for (const [id, puzzle] of this.puzzles) if (puzzle.source === 'lichess') this.puzzles.delete(id);
    return before - this.puzzles.size;
  }

  async lichessInfo(): Promise<LichessPuzzleInfo> {
    return {
      url: 'https://database.lichess.org/lichess_db_puzzle.csv.zst',
      licence: 'Database exports are released under the Creative Commons CC0 license.',
      compressed_size: 309_751_173,
      columns: 'PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags,DailyDate',
    };
  }
}

function clearWin(score: Score): boolean {
  return score.kind === 'mate' ? score.value > 0 : score.value >= 250;
}

function generateFromBundle(bundle: ReviewBundle, includeOpponent: boolean): Puzzle[] {
  const result: Puzzle[] = [];
  for (const ply of bundle.analysis.plies) {
    if (bundle.game.user_color && ply.color !== bundle.game.user_color && !includeOpponent) continue;
    const puzzle = puzzleFromPly(bundle, ply);
    if (puzzle) result.push(puzzle);
  }
  return result;
}

/** The drill for one reviewed move, or null when it is not an error or has no replayable line. */
export function puzzleFromPly(bundle: ReviewBundle, ply: PlyAnalysis): Puzzle | null {
  if (!retryEligible(ply.class) || !ply.best_pv.length || ply.best_pv[0] === ply.uci) return null;
  const position = bundle.positions.find((candidate) => candidate.ply === ply.ply);
  if (!position) return null;
  const board = new Chess(position.fen_before);
  const line: string[] = [];
  try {
    for (const uci of ply.best_pv.slice(0, clearWin(ply.score_before) ? 9 : 1)) {
      board.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci.slice(4, 5) || undefined });
      line.push(uci);
      if (board.isCheckmate()) break;
    }
  } catch {
    return null;
  }
  if (line.length % 2 === 0) line.pop();
  if (line.length === 0) return null;
  const themes = ply.motifs.flatMap((motif) => MOTIF_THEME[motif] ?? []);
  if (board.isCheckmate() && line.length % 2 === 1 && board.turn() !== ply.color) themes.push('mate', `mateIn${Math.ceil(line.length / 2)}`);
  if ((ply.sacrificed_material ?? 0) >= 2) themes.push('sacrifice');
  const opponent = ply.color === 'w' ? bundle.game.black.name : bundle.game.white.name;
  const rating = (ply.color === 'w' ? bundle.game.white.rating : bundle.game.black.rating) ?? 1500;
  return {
    id: `game:${bundle.game.id}:${ply.ply}`, fen: position.fen_before, moves: line, convention: 'solver-first', rating,
    rating_deviation: 200, popularity: 0, plays: 0, themes: [...new Set(themes)], game_url: bundle.game.url,
    opening_tags: bundle.game.opening ? [bundle.game.opening.name] : [], source: 'game',
    origin: { game_id: bundle.game.id, ply: ply.ply, opponent, player_color: ply.color, mistake_class: ply.class },
    accepted_moves: position.lines.filter((line) => line.uci !== ply.uci && line.uci !== ply.best_pv[0] && clearWin(line.score)).map((line) => line.uci), daily_date: null,
  };
}
