import type { Color, MoveClass, Phase, PrincipleId, Speed } from './types';

/**
 * Wire types of `get_insights`: the serde JSON of `openply_insights::InsightsReport`
 * (crates/openply-insights/src/model.rs). Field names are snake_case as on the wire.
 */

export type InsightsPlatform = 'chesscom' | 'lichess' | 'otb' | 'unknown' | 'practice';

/** `get_insights(filter)`. Every field is optional; they combine with AND. */
export interface InsightsFilterWire {
  speed?: Speed | null;
  color?: Color | null;
  platform?: InsightsPlatform | null;
  /** Only games that started at or after this Unix-ms instant. */
  since_ms?: number | null;
  until_ms?: number | null;
  /** First and last day of a calendar period as midnight UTC, for games of which only the date is known. */
  date_only_from?: number | null;
  date_only_to?: number | null;
  /** JavaScript's `getTimezoneOffset()` (minutes west of UTC), so hour-of-day splits use local time. */
  tz_offset_min?: number | null;
  /** Sorted [effective Unix ms, minutes west of UTC] pairs from the local time zone. */
  tz_transitions?: [number, number][];
}

export type ClaimFamily = 'openings' | 'phases' | 'errors' | 'time' | 'conversion' | 'splits' | 'trends';
export type ClaimKind = 'weakness' | 'strength' | 'observation';
export type ClaimStatus = 'emerging' | 'established' | 'resolved' | 'stale';
export type ClaimUnit = 'share' | 'accuracy_points' | 'rating_points' | 'points';
export type ClaimBasis = 'tested' | 'descriptive';
export type Outcome = 'win' | 'draw' | 'loss';

export interface ClaimImpact {
  /** Expected score per game gained if the gap closed (0..1). */
  score_per_game: number;
  /** The same in rating points (rough, linearised Elo). */
  rating_points: number;
}

export interface Claim {
  id: string;
  family: ClaimFamily;
  kind: ClaimKind;
  status: ClaimStatus;
  basis: ClaimBasis;
  title: string;
  body: string;
  /** What to do about it. Empty for strengths. */
  action: string;
  n: number;
  /** `games`, `moves`, `blunders` or `losses`. */
  n_unit: string;
  /** Observations still missing before it can be established (0 once n >= 20). */
  needs_more: number;
  unit: ClaimUnit;
  effect: number;
  ci_low: number;
  ci_high: number;
  baseline: number | null;
  value: number | null;
  p_value: number | null;
  q_value: number | null;
  impact: ClaimImpact | null;
  /** Every game the claim is computed from, newest first. */
  game_ids: string[];
  /** The most telling games, a subset of `game_ids`. */
  example_ids: string[];
  first_game_at: number | null;
  last_game_at: number | null;
  focus_rank: number | null;
}

export interface FocusItem {
  rank: number;
  claim_id: string;
  headline: string;
  reason: string;
  action: string;
  rating_points: number | null;
  example_ids: string[];
}

export interface SeriesPoint {
  game_id: string;
  t: number;
  value: number;
  rolling: number;
}

export interface Series {
  speed: string;
  /** Named only on a rating line of a speed played on several platforms: their ratings do not compare. */
  platform?: InsightsPlatform;
  points: SeriesPoint[];
}

export interface OpeningRow {
  color: Color;
  /** Family row: family name. Variation row: full `Family: Variation` name. */
  name: string;
  family: string;
  /** Null for the default family grouping; the drill-down value otherwise. */
  variation: string | null;
  eco: string | null;
  games: number;
  wins: number;
  draws: number;
  losses: number;
  score: number;
  score_low: number;
  score_high: number;
  opening_accuracy: number | null;
  analysed: number;
  game_ids: string[];
  example_ids: string[];
}

export interface PhaseRow {
  phase: Phase;
  accuracy: number | null;
  acc_low: number | null;
  acc_high: number | null;
  games: number;
  ep_loss_per_move: number | null;
  errors_per_100: number | null;
}

export interface CauseRow {
  cause: string;
  label: string;
  count: number;
  share: number;
}

export interface PressureRow {
  pressure: string;
  label: string;
  moves: number;
  errors: number;
  error_rate: number;
  error_low: number;
  error_high: number;
  mean_ep_loss: number;
}

export interface ThinkRow {
  phase: Phase;
  median_seconds: number;
  moves: number;
}

export interface SplitRow {
  /** `color`, `speed`, `hour` or `platform`. */
  dimension: string;
  key: string;
  label: string;
  games: number;
  wins: number;
  draws: number;
  losses: number;
  score: number;
  score_low: number;
  score_high: number;
  accuracy: number | null;
  example_ids?: string[];
}

export interface ConversionSummary {
  winning_games: number;
  winning_won: number;
  winning_drawn: number;
  winning_lost: number;
  /** Owner's score: wins plus half the draws, over winning_games. */
  winning_score: number;
  /** Summed engine-curve expectation over the same winning_games. */
  winning_expected_points: number | null;
  losing_games: number;
  losing_saved_points: number;
  /** Summed engine-curve expectation over the same losing_games. */
  losing_expected_points: number | null;
}

export interface TimeProfile {
  games_with_clock: number;
  median_think_by_phase: ThinkRow[];
  losses: number;
  losses_on_time: number;
  flagged_from_equal: number;
  flagged_analysed?: number;
  book_time_share: number | null;
  book_time_games?: number;
  scramble_games: number;
}

export interface InsightsSummary {
  wins: number;
  draws: number;
  losses: number;
  score: number | null;
  peak_rating?: number | null;
  current_rating?: number | null;
  mean_accuracy: number | null;
  recent_accuracy: number | null;
  previous_accuracy: number | null;
  first_game_at: number | null;
  last_game_at: number | null;
}

export interface InsightsTrends {
  accuracy: Series[];
  rating: Series[];
  openings: OpeningRow[];
  phases: PhaseRow[];
  causes: CauseRow[];
  pressure: PressureRow[];
  time: TimeProfile;
  splits: SplitRow[];
  conversion: ConversionSummary;
}

export interface GameBrief {
  platform?: string;
  id: string;
  opponent: string;
  opponent_rating: number | null;
  outcome: Outcome | null;
  color: Color;
  started_at: number | null;
  speed: Speed | null;
  opening: string | null;
  accuracy: number | null;
  analysed: boolean;
}

export type PrincipleTrend = 'improving' | 'steady' | 'worsening';

/** One real move that broke a principle, with the game it is in. */
export interface PrincipleExample {
  game_id: string;
  ply: number;
  san: string;
  title: string;
  explanation: string;
  started_at: number | null;
}

/** A recurring principle pattern: descriptive counts of the owner's own moves (no population baseline). */
export interface PrincipleInsight {
  id: PrincipleId;
  label: string;
  phase: Phase;
  rule: string;
  /** Games in which the principle was checked at least once. */
  games: number;
  observations: number;
  violations: number;
  games_with_violations: number;
  violation_rate: number | null;
  recent_rate: number | null;
  previous_rate: number | null;
  recent_observations: number;
  previous_observations: number;
  /** `weakness` / `strength` only from 20 observations. */
  kind: ClaimKind;
  /** Only with at least 10 observations in each half. */
  trend: PrincipleTrend | null;
  status: ClaimStatus;
  /** At most three, one per game, serious first. */
  examples: PrincipleExample[];
}

/** One owner Brilliant move, with the position used for its board thumbnail. */
export interface BrilliantMove {
  game_id: string;
  ply: number;
  san: string;
  uci: string;
  class: MoveClass;
  fen_after: string;
  color: Color;
  started_at: number | null;
}

export interface PositionChoice {
  uci: string;
  san: string;
  games: number;
  mean_ep_loss: number;
  examples: { game_id: string; ply: number; opponent: string }[];
}

export interface RecurringPosition {
  fen: string;
  games: number;
  choices: PositionChoice[];
}

export interface AnalysisDepthCount {
  depth: number;
  games: number;
}

export type MoveClassCounts = Partial<Record<MoveClass, number>>;

export type SkillAxisId = 'openings' | 'tactics' | 'blunder_control' | 'conversion' | 'clock';

export interface SkillAxis {
  id: SkillAxisId;
  label: string;
  score: number | null;
  estimated_elo: number | null;
  cohort_score: number | null;
  provisional: boolean;
  sample_n: number;
  sample_unit: string;
  detail: string;
}

export interface SkillProfile {
  provisional: boolean;
  games_analysed: number;
  established_threshold: number;
  overall_score: number;
  overall_elo: number;
  axes: SkillAxis[];
}

export type CohortDeltaStatus = 'above' | 'on_par' | 'below' | 'insufficient_data';

export interface CohortMetricComparison {
  id: string;
  label: string;
  player_value: number | null;
  cohort_value: number;
  delta: number | null;
  higher_is_better: boolean;
  unit: string;
  sample_n: number;
  status: CohortDeltaStatus;
}

export interface CohortBenchmark {
  version: string;
  band_id: string;
  band_label: string;
  player_rating: number | null;
  rating_estimated: boolean;
  metrics: CohortMetricComparison[];
}

export type MotifOutcome = 'found' | 'missed' | 'allowed';

export interface MotifExample {
  game_id: string;
  ply: number;
  san: string;
  outcome: MotifOutcome;
  ep_loss: number;
  started_at: number | null;
}

export interface TacticsMotifRow {
  id: string;
  label: string;
  found: number;
  missed: number;
  allowed: number;
  total: number;
  find_rate: number | null;
  examples: MotifExample[];
}

export interface LadderExample {
  game_id: string;
  ply: number;
  san: string;
  outcome: Outcome;
  eval_pawns: number;
  fen_after?: string | null;
  color: Color;
  started_at: number | null;
}

export interface ConversionLadderRung {
  pawns: number;
  label: string;
  games: number;
  wins: number;
  draws: number;
  losses: number;
  win_rate: number;
  save_rate: number;
  score_rate: number;
  examples: LadderExample[];
}

export interface ConversionLadder {
  ahead: ConversionLadderRung[];
  behind: ConversionLadderRung[];
}

export type GameQualityBandId = 'spotless' | 'clean' | 'had_blunder' | 'thrown_by_one_move';

export interface GameQualityBand {
  id: GameQualityBandId;
  label: string;
  description: string;
  games: number;
  share: number;
  wins: number;
  draws: number;
  losses: number;
  example_ids: string[];
}

export interface CoachBrief {
  headline: string;
  narrative: string;
  provisional: boolean;
  top_strength: string | null;
  top_bottleneck: string | null;
  next_focus: string | null;
}

export interface InsightsReport {
  generated_at: number;
  filter: InsightsFilterWire;
  games_considered: number;
  games_analysed: number;
  games_partial: number;
  analysis_depths?: AnalysisDepthCount[];
  move_class_counts?: MoveClassCounts;
  recurring_positions?: RecurringPosition[];
  games_unattributed: number;
  archive_total: number;
  unanalysed_ids: string[];
  min_established_n: number;
  summary: InsightsSummary;
  claims: Claim[];
  focus: FocusItem[];
  /** Principle patterns over the owner's analysed games, in display order; empty when none. */
  principles: PrincipleInsight[];
  /** Owner-only Brilliant moves in the selected period, newest first. */
  brilliants: BrilliantMove[];
  skill_profile?: SkillProfile | null;
  cohort?: CohortBenchmark | null;
  tactics_motifs?: TacticsMotifRow[];
  conversion_ladder?: ConversionLadder;
  game_bands?: GameQualityBand[];
  coach_brief?: CoachBrief | null;
  trends: InsightsTrends;
  games: Record<string, GameBrief>;
}
