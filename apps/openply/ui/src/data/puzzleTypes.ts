import type { BlunderCause, CoachNote, Color, MoveClass, Speed } from './types';

export type PuzzleSource = 'lichess_starter' | 'lichess' | 'game';
export type PuzzleConvention = 'opponent-first' | 'solver-first';

export interface PuzzleOrigin {
  game_id: string;
  ply: number;
  opponent: string;
  player_color: Color;
  mistake_class: MoveClass;
  time_control?: PuzzleTimeControl | null;
  /** The cause recorded for this Blunder when the puzzle was built. */
  blunder_cause?: BlunderCause;
}

export interface PuzzleTimeControl {
  raw: string;
  initial_ms: number;
  increment_ms: number;
  speed: Speed | null;
}

export type PuzzleSpeedFilter = 'any' | 'rapid_classical' | 'blitz' | 'bullet';

export interface Puzzle {
  id: string;
  fen: string;
  moves: string[];
  convention: PuzzleConvention;
  rating: number;
  rating_deviation: number;
  popularity: number;
  plays: number;
  themes: string[];
  game_url: string | null;
  opening_tags: string[];
  source: PuzzleSource;
  origin: PuzzleOrigin | null;
  accepted_moves: string[];
  daily_date: number | null;
}

export interface PuzzleQuery {
  id?: string;
  unscheduled?: boolean;
  source?: PuzzleSource;
  theme?: string;
  min_rating?: number;
  max_rating?: number;
  due_before?: number;
  include_unseen?: boolean;
  speed_filter?: PuzzleSpeedFilter;
  limit: number;
}

export interface PuzzleCounts {
  starter: number;
  downloaded: number;
  game: number;
  total: number;
}

export interface GlickoRating {
  rating: number;
  deviation: number;
  volatility: number;
}

export interface AttemptOutcome {
  rating: GlickoRating;
  due_at: number | null;
}

export interface AttemptRecord {
  puzzle_id: string;
  mode: string;
  solved: boolean;
  played_at: number;
  rating_before: number;
  rating_after: number;
  deviation_after: number;
  volatility_after: number;
  /** Whether this attempt changed the rating. */
  rated: boolean;
}

export interface ThemeSolveRate {
  theme: string;
  attempts: number;
  solved: number;
  rate: number;
}

export interface PuzzleStats {
  rating: GlickoRating;
  attempts: number;
  solved: number;
  /** The attempts that changed the rating. */
  rated_attempts: number;
  current_streak: number;
}

/** `cause_training_puzzles`: puzzles for one recorded blunder cause, and how much could be read. */
export interface CauseTraining {
  puzzles: Puzzle[];
  /** Distinct games asked about. */
  games: number;
  /** Of those, games that are gone, not analysed, or have no owner. */
  unavailable: number;
}

/** `add_training_puzzle`: what "Add to training" did with one review move. */
export type TrainingStatus = 'added' | 'already_there' | 'not_an_error' | 'no_solution';

export interface TrainingAdd {
  status: TrainingStatus;
  puzzle_id: string | null;
  /** Solver moves in the drill (1 for a single-move drill). */
  solver_moves: number;
}

export interface PuzzleGeneration {
  games: number;
  generated: number;
  inserted: number;
}

export interface LichessPuzzleInfo {
  url: string;
  licence: string;
  compressed_size: number;
  columns: string;
}

export type DownloadPhase = 'idle' | 'downloading' | 'importing' | 'complete' | 'cancelled' | 'failed';
export interface PuzzleDownloadStatus {
  phase: DownloadPhase;
  url: string;
  total_bytes: number | null;
  downloaded_bytes: number;
  imported: number;
  rejected: number;
  error: string | null;
}
export interface PuzzleImportReport {
  inserted: number;
  duplicates: number;
  rejected: number;
}

export const MAX_WOODPECKER_NAME_LEN = 80;

export interface WoodpeckerOptions {
  name?: string | null;
  source: 'lichess' | 'game';
  size: number;
  min_rating: number | null;
  max_rating: number | null;
  themes: string[];
}

export interface WoodpeckerCycle {
  cycle: number;
  completed: number;
  solved: number;
  elapsed_ms: number;
  last_played: number | null;
}

export interface WoodpeckerSet {
  id: number;
  options: WoodpeckerOptions;
  cycles: WoodpeckerCycle[];
  puzzle: Puzzle;
  step: number;
  pending_ms: number;
}

export interface WoodpeckerProgress {
  set_id: number;
  cycle: number;
  slot: number;
  elapsed_ms: number;
  step: number;
  solved: boolean | null;
}

export interface ShieldDrill {
  game_id: string;
  ply: number;
  fen: string;
  trap: string;
  safe: string;
  refutation: string[];
  note: CoachNote;
}
