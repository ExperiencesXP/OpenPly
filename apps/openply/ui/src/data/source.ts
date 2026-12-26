import type { ReviewBookmark } from './reviewBookmarks';
import type { DecisionEntry } from '../logic/decisionJournal';
import type { AnalysisPartialEvent, BranchGrade, BranchGradeInput, EngineComparison, ReviewSeed } from './appTypes';
import type { ReviewProgress } from '../logic/reviewProgress';
import type { CoachNote, GameAnalysis, Game, OwnerSide, PositionEvaluation, PositionReply, ReviewBundle, ReviewSettings, Span } from './types';

export type { AnalysisPartialEvent, BranchGrade, BranchGradeInput, ReviewSeed };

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
export interface SetSettingsOptions {
  /** Required to turn `sealed_live` on from off (docs/review-spec.md section 8). */
  acknowledgedWarning?: boolean;
}

export interface GetBundleOptions {
  /** Optional session-only owner override; leaves the archived game untouched. */
  ownerOverride?: OwnerSide | null;
}

export interface ReviewSource {
  /** Ids of the games that can be reviewed (design fixtures in the browser). */
  listGames(): Promise<{ id: string; title: string; subtitle: string }[]>;
  getGame(id: string): Promise<Game>;
  getAnalysis(id: string): Promise<GameAnalysis>;
  getCoachNotes(id: string): Promise<CoachNote[]>;
  getSummaryLine(id: string): Promise<Span[]>;
  /** The review bundle in one round trip (game + analysis + coach + positions). */
  getBundle(id: string, options?: GetBundleOptions): Promise<ReviewBundle>;
  /** Stream local PVs until cancelled, the position is terminal, or the engine exits. */
  analyseInfinite?(fen: string, update: (ev: PositionEvaluation) => void, signal: AbortSignal): Promise<void>;
  /** Bounded one-position analysis for branch feedback. Desktop command: `analyse_position`. */
  analysePosition?(fen: string, depth: number): Promise<PositionEvaluation>;
  /**
   * The coach's answers about one position, from searches the board already has: `evaluation` of the
   * position, and for the move `uci` that led to it, `before` of the one it was played in. Local.
   * Desktop command: `position_talk`.
   */
  positionTalk?(evaluation: PositionEvaluation, before: PositionEvaluation | null, uci: string | null): Promise<PositionReply[]>;
  /** Unclamped (1..40) local-engine analysis for depth studies. Desktop: `analyse_position_exact`. */
  analysePositionExact?(fen: string, depth: number): Promise<PositionEvaluation>;
  /** Two configured UCI engines on one position and depth. Desktop command: `compare_engines`. */
  compareEngines?(fen: string, depth: number, secondaryPath?: string | null): Promise<EngineComparison>;
  /** Authoritative position-legality check for the board editor. Desktop command: `validate_position`. */
  validatePosition?(fen: string): Promise<{ valid: boolean; errors: string[] }>;
  reviewCloudEval?(id: string, ply: number): Promise<PositionEvaluation | null>;
  /** Lichess cloud evaluation of any position (the analysis board). Desktop command: `cloud_eval_fen`. */
  cloudEvalFen?(fen: string, gameId?: string | null): Promise<PositionEvaluation | null>;
  /** Saved review positions in the archive. Desktop: `list_review_bookmarks`. */
  listReviewBookmarks?(): Promise<ReviewBookmark[]>;
  /** Replace the saved review positions. Desktop: `save_review_bookmarks`. */
  saveReviewBookmarks?(items: ReviewBookmark[]): Promise<void>;
  /** Persisted decision-journal entries. Desktop: `list_decision_journal`. */
  listDecisionJournal?(gameId?: string): Promise<DecisionEntry[]>;
  /** Persist or update one decision-journal entry. Desktop: `save_decision_entry`. */
  saveDecisionEntry?(entry: DecisionEntry): Promise<void>;
  /** Delete one decision-journal entry. Desktop: `delete_decision_entry`. */
  deleteDecisionEntry?(id: string): Promise<void>;
  /** Persisted review session progress for one game. Desktop: `get_review_progress`. */
  getReviewProgress?(gameId: string): Promise<ReviewProgress | null>;
  /** All persisted review session progress records. Desktop: `list_review_progress`. */
  listReviewProgress?(): Promise<ReviewProgress[]>;
  /** Save or update one game's review session progress. Desktop: `save_review_progress`. */
  saveReviewProgress?(progress: ReviewProgress): Promise<void>;
  /** Reset one game's persisted review progress. Desktop: `reset_review_progress`. */
  resetReviewProgress?(gameId: string): Promise<void>;
  getSettings(): Promise<ReviewSettings>;
  /**
   * Saves the settings and resolves with the effective values the backend stored. Turning the
   * during-game analysis on needs `acknowledgedWarning: true` (docs/review-spec.md section 8).
   */
  setSettings(settings: ReviewSettings, options?: SetSettingsOptions): Promise<ReviewSettings>;
}
