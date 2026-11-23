import type { CoachNote, GameAnalysis, Game, ReviewBundle, ReviewSettings, Span } from './types';

/**
 * Everything the review UI needs from its backend. The FixtureSource below it implements this
 * in the browser; the Tauri implementation (later) forwards each method to a command that returns
 * the Rust serde JSON for the types in ./types.ts, so nothing in the UI changes.
 *
 * Rust counterparts:
 *   getGame          -> openply_core::archive (Game)
 *   getAnalysis      -> openply_core::GameAnalysis (stored, graded)
 *   getCoachNotes    -> openply_coach::coach_notes
 *   getSummaryLine   -> openply_coach::game_summary_line
 *   get/setSettings  -> app settings store (class_labels, accuracy method, ...)
 */
export interface ReviewSource {
  /** Ids of the games that can be reviewed (design fixtures in the browser). */
  listGames(): Promise<{ id: string; title: string; subtitle: string }[]>;
  getGame(id: string): Promise<Game>;
  getAnalysis(id: string): Promise<GameAnalysis>;
  getCoachNotes(id: string): Promise<CoachNote[]>;
  getSummaryLine(id: string): Promise<Span[]>;
  /** The review bundle in one round trip (game + analysis + coach + positions). */
  getBundle(id: string): Promise<ReviewBundle>;
  getSettings(): Promise<ReviewSettings>;
  setSettings(settings: ReviewSettings): Promise<void>;
}
