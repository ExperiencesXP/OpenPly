import type { Color, MoveClass } from './types';

export type PuzzleSource = 'lichess_starter' | 'lichess' | 'game';
export type PuzzleConvention = 'opponent-first' | 'solver-first';

export interface PuzzleOrigin {
  game_id: string;
  ply: number;
  opponent: string;
  player_color: Color;
  mistake_class: MoveClass;
}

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
  source?: PuzzleSource;
  theme?: string;
  min_rating?: number;
  max_rating?: number;
  due_before?: number;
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
  current_streak: number;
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
