//! Wire types of the insights report (serde JSON, snake_case) and the compact per-game facts the
//! detectors read. The report shape is what `get_insights` returns to the UI.

use openply_core::{BlunderCause, Color, MoveClass, Phase, Platform, Pressure, Speed};
use openply_principles::{PrincipleId, Severity};
use serde::{Deserialize, Serialize};

/// No claim is established below this many observations (design rule, OpenSkak section 12).
pub const MIN_ESTABLISHED_N: u32 = 20;
/// A claim whose newest evidence game is older than this, measured against the newest game in the
/// archive, decays to `stale`.
pub const STALE_AFTER_MS: i64 = 90 * 24 * 60 * 60 * 1000;
/// False discovery rate the screening holds.
pub const FDR_Q: f64 = 0.05;

// ---------------------------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------------------------

/// `get_insights(filter)`. Every field is optional; they combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InsightsFilter {
    pub speed: Option<Speed>,
    pub color: Option<Color>,
    pub platform: Option<Platform>,
    /// Only games that started at or after this Unix-ms instant.
    pub since_ms: Option<i64>,
    /// Inclusive end of a calendar month or year, in Unix milliseconds.
    pub until_ms: Option<i64>,
    /// The first and last day of a calendar period as midnight UTC, for games of which only the
    /// date is known (see `GameQuery::date_only_from`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_only_from: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_only_to: Option<i64>,
    /// Minutes WEST of UTC (JavaScript's `getTimezoneOffset()`), so time-of-day splits use the
    /// player's clock. Defaults to UTC.
    pub tz_offset_min: Option<i32>,
    /// Sorted (effective Unix ms, minutes west of UTC) changes after the initial offset.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tz_transitions: Vec<(i64, i32)>,
}

// ---------------------------------------------------------------------------------------------
// Facts (input to the detectors)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Win,
    Draw,
    Loss,
}

impl Outcome {
    pub fn score(self) -> f64 {
        match self {
            Outcome::Win => 1.0,
            Outcome::Draw => 0.5,
            Outcome::Loss => 0.0,
        }
    }
}

/// Minimum analysed games needed before the provisional 5-axis skill profile unlocks.
pub const MIN_PROFILE_GAMES: u32 = 5;

/// One of the archive owner's moves, reduced to what the detectors need.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlyFacts {
    pub ply: u16,
    pub san: String,
    pub phase: Phase,
    pub class: MoveClass,
    pub ep_before: f64,
    pub ep_after: f64,
    pub ep_loss: f64,
    /// Centipawns after the move from the owner's point of view (mates mapped to +-1000).
    /// `None` lets synthetic tests fall back to inverting `ep_after`.
    pub cp_after: Option<i32>,
    /// Position after the move when retained for clickable conversion boards.
    pub fen_after: Option<String>,
    pub think_ms: Option<u64>,
    pub pressure: Option<Pressure>,
    pub cause: Option<BlunderCause>,
    /// Motif ids recorded on this ply (`PlyAnalysis::motifs`).
    pub motifs: Vec<String>,
}

impl PlyFacts {
    /// A mistake, miss or blunder (inaccuracies are too small to count as errors here).
    pub fn is_error(&self) -> bool {
        matches!(
            self.class,
            MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
        )
    }

    /// Moves that carry a decision: not book, not forced.
    pub fn is_decision(&self) -> bool {
        !matches!(self.class, MoveClass::Book | MoveClass::Forced)
    }
}

/// How the archive owner fared on a single tactical motif occurrence in one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifOutcome {
    Found,
    Missed,
    Allowed,
}

/// One tactical motif occurrence derived for a game (from `PlyAnalysis::motifs` or board replay).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotifEvent {
    pub motif: String,
    pub outcome: MotifOutcome,
    pub ply: u16,
    pub san: String,
    pub ep_loss: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisFacts {
    /// Accuracy of the owner's side (method chosen by the loader).
    pub accuracy: Option<f64>,
    /// Opening, middlegame, endgame accuracy of the owner's side.
    pub phase_accuracy: [Option<f64>; 3],
    /// Only a fast pass is stored.
    pub partial: bool,
    pub depth: u16,
    pub(crate) positions: Vec<PositionSample>,
    pub plies: Vec<PlyFacts>,
    /// Brilliant moves played by the owner, with their board positions.
    pub brilliants: Vec<BrilliantMove>,
    /// Pre-derived tactical motif events (found / missed / allowed) for this game.
    pub motif_events: Vec<MotifEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PositionSample {
    pub fen: String,
    pub ply: u16,
    pub uci: String,
    pub san: String,
    pub ep_loss: f64,
}

/// Everything the engine knows about one game of the archive owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameFacts {
    pub id: String,
    pub started_at: Option<i64>,
    pub speed: Option<Speed>,
    /// From the time control itself: over-the-board and unknown platforms give no speed for it.
    pub correspondence: bool,
    pub platform: Platform,
    pub color: Color,
    /// `None` when the result is unknown (`*`).
    pub outcome: Option<Outcome>,
    pub lost_on_time: bool,
    pub user_rating: Option<u16>,
    pub opponent_rating: Option<u16>,
    pub opponent: String,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    /// Even-pace per-move budget, 0 when the control is unknown or daily.
    pub budget_ms: u64,
    pub analysis: Option<AnalysisFacts>,
    /// The owner's principle results for this game; empty without an analysis.
    pub principles: Vec<PrincipleFacts>,
}

/// One principle for the owner in one game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrincipleFacts {
    pub id: PrincipleId,
    /// Moves checked against the rule (followed it or broke it).
    pub observations: u32,
    pub violations: Vec<ViolationFacts>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViolationFacts {
    pub ply: u16,
    pub san: String,
    pub severity: Severity,
    pub title: String,
    pub explanation: String,
    pub ep_loss: f64,
}

// ---------------------------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Openings,
    Phases,
    Errors,
    Time,
    Conversion,
    Splits,
    Trends,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::Openings => "Openings",
            Family::Phases => "Game phases",
            Family::Errors => "Errors",
            Family::Time => "Time",
            Family::Conversion => "Conversion",
            Family::Splits => "Colour, speed and hour",
            Family::Trends => "Progress",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Weakness,
    Strength,
    /// A neutral fact the player should know (a count or a share), not a comparison.
    Observation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Too few observations (n below 20) or not yet significant.
    Emerging,
    /// n >= 20 and it survived false-discovery screening (or it is a counted fact with n >= 20).
    Established,
    /// Was established on the older games and has gone away in the recent ones.
    Resolved,
    /// Not seen for 90 days of archive time.
    Stale,
}

/// What `effect`, `ci_low`, `ci_high` and `baseline` are measured in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// A difference of shares or scores, 0..1 (0.12 = twelve percentage points).
    Share,
    /// Accuracy points (0..100).
    AccuracyPoints,
    /// Rating points.
    RatingPoints,
    /// Expected points (0..1) per game.
    Points,
}

/// How the claim was tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Compared against an explicit baseline and screened with Benjamini-Hochberg.
    Tested,
    /// A count or a share reported as it is; never ranked by significance.
    Descriptive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Impact {
    /// Expected score per game gained if the gap closed (0..1).
    pub score_per_game: f64,
    /// The same in rating points (rough, linearised Elo).
    pub rating_points: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    /// Stable between runs: `<family>:<detector>:<segment>`.
    pub id: String,
    pub family: Family,
    pub kind: Kind,
    pub status: Status,
    pub basis: Basis,
    pub title: String,
    /// Plain-English sentence(s) with the numbers and the sample size.
    pub body: String,
    /// What to do about it. Empty for strengths.
    pub action: String,
    /// Sample size the claim stands on (games, moves or blunders, see `n_unit`).
    pub n: u32,
    pub n_unit: String,
    /// More needed before it can be established: observations (`n_unit`) or games, whichever is
    /// further from 20. More than `20 - n` always means games.
    pub needs_more: u32,
    pub unit: Unit,
    /// Segment value minus baseline, in `unit`.
    pub effect: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    /// The comparison value (the rest of the games, the player's own average, ...).
    pub baseline: Option<f64>,
    /// The segment's own value.
    pub value: Option<f64>,
    pub p_value: Option<f64>,
    /// Benjamini-Hochberg adjusted p-value over every claim that could be established.
    pub q_value: Option<f64>,
    pub impact: Option<Impact>,
    /// Every game the claim is computed from, newest first.
    pub game_ids: Vec<String>,
    /// The most telling games, worst (or best, for strengths) first. Always a subset of `game_ids`.
    pub example_ids: Vec<String>,
    pub first_game_at: Option<i64>,
    pub last_game_at: Option<i64>,
    /// 1-based rank in the "work on next" list when the claim is in it.
    pub focus_rank: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub rank: u32,
    pub claim_id: String,
    pub headline: String,
    pub reason: String,
    pub action: String,
    pub rating_points: Option<f64>,
    pub example_ids: Vec<String>,
}

// ---- trends and tables --------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeriesPoint {
    pub game_id: String,
    pub t: i64,
    pub value: f64,
    /// Trailing mean over the last 15 games of the same series.
    pub rolling: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub speed: String,
    /// The platform a rating line belongs to, named only when the speed was played on several: their
    /// rating scales do not compare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
    pub points: Vec<SeriesPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningRow {
    pub color: Color,
    /// Family row: the family name. Variation row: the full `Family: Variation` name.
    pub name: String,
    pub family: String,
    /// `None` for the default family grouping; the drill-down value otherwise.
    pub variation: Option<String>,
    pub eco: Option<String>,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub score: f64,
    pub score_low: f64,
    pub score_high: f64,
    /// Mean accuracy of the opening phase in these games, when analysed.
    pub opening_accuracy: Option<f64>,
    pub analysed: u32,
    pub game_ids: Vec<String>,
    pub example_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseRow {
    pub phase: Phase,
    pub accuracy: Option<f64>,
    pub acc_low: Option<f64>,
    pub acc_high: Option<f64>,
    pub games: u32,
    /// Mean expected points lost per move.
    pub ep_loss_per_move: Option<f64>,
    /// Errors (mistake, miss, blunder) per 100 decision moves.
    pub errors_per_100: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CauseRow {
    /// A `BlunderCause` id: `hung_piece`, `mate`, `allowed_fork`, ..., `other`.
    pub cause: String,
    pub label: String,
    pub count: u32,
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PressureRow {
    /// `comfortable`, `moderate`, `low`, `scramble`, `forced`.
    pub pressure: String,
    pub label: String,
    pub moves: u32,
    pub errors: u32,
    pub error_rate: f64,
    pub error_low: f64,
    pub error_high: f64,
    pub mean_ep_loss: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThinkRow {
    pub phase: Phase,
    pub median_seconds: f64,
    pub moves: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitRow {
    /// `color`, `speed`, `hour`, `platform`.
    pub dimension: String,
    pub key: String,
    pub label: String,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub score: f64,
    pub score_low: f64,
    pub score_high: f64,
    pub accuracy: Option<f64>,
    #[serde(default)]
    pub example_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversion {
    /// Games where the owner reached a clearly winning position (sustained, 2+ moves).
    pub winning_games: u32,
    pub winning_won: u32,
    pub winning_drawn: u32,
    pub winning_lost: u32,
    /// Owner's score in those games: wins plus half the draws.
    pub winning_score: f64,
    /// Sum of the engine-curve expected scores, over `winning_games` (not a per-game mean).
    pub winning_expected_points: Option<f64>,
    pub losing_games: u32,
    /// Owner's score from clearly losing positions, over `losing_games`.
    pub losing_saved_points: f64,
    /// Sum of the engine-curve expected scores, over `losing_games` (not a per-game mean).
    pub losing_expected_points: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeProfile {
    pub games_with_clock: u32,
    pub median_think_by_phase: Vec<ThinkRow>,
    /// Non-correspondence losses (games where a clock loss is possible).
    pub losses: u32,
    pub losses_on_time: u32,
    /// Lost on time while the last known evaluation was at least equal (analysed games only).
    pub flagged_from_equal: u32,
    /// Flagged losses that carry an analysis with a final evaluation.
    #[serde(default)]
    pub flagged_analysed: u32,
    /// Mean per-game share of the clock spent on book moves (games with 8+ timed moves).
    pub book_time_share: Option<f64>,
    /// Games behind `book_time_share`.
    #[serde(default)]
    pub book_time_games: u32,
    /// Games in which the owner reached scramble or forced pressure for 3+ moves.
    pub scramble_games: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub score: Option<f64>,
    /// Owner ratings before chart downsampling, including speeds with just one game.
    pub peak_rating: Option<u16>,
    pub current_rating: Option<u16>,
    pub mean_accuracy: Option<f64>,
    /// Mean accuracy of the most recent 20 analysed games (from 5 on), and of the 20 before them
    /// once there are that many.
    pub recent_accuracy: Option<f64>,
    pub previous_accuracy: Option<f64>,
    pub first_game_at: Option<i64>,
    pub last_game_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trends {
    pub accuracy: Vec<Series>,
    pub rating: Vec<Series>,
    pub openings: Vec<OpeningRow>,
    pub phases: Vec<PhaseRow>,
    pub causes: Vec<CauseRow>,
    pub pressure: Vec<PressureRow>,
    pub time: TimeProfile,
    pub splits: Vec<SplitRow>,
    pub conversion: Conversion,
}

/// What the UI needs to label a game it links to, without a round trip per game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameBrief {
    pub id: String,
    /// Same key as the platform split, including for games with PGN ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    pub opponent: String,
    pub opponent_rating: Option<u16>,
    pub outcome: Option<Outcome>,
    pub color: Color,
    pub started_at: Option<i64>,
    pub speed: Option<Speed>,
    pub opening: Option<String>,
    pub accuracy: Option<f64>,
    pub analysed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    /// The violation rate fell between the older and the newer half.
    Improving,
    Steady,
    Worsening,
}

/// One real move that broke a principle, with the game it is in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrincipleExample {
    pub game_id: String,
    pub ply: u16,
    pub san: String,
    pub title: String,
    pub explanation: String,
    pub started_at: Option<i64>,
}

/// A recurring principle pattern: descriptive counts of the owner's own moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrincipleInsight {
    pub id: PrincipleId,
    pub label: String,
    pub phase: Phase,
    pub rule: String,
    /// Games in which the principle was checked at least once.
    pub games: u32,
    /// Moves checked against the rule (followed it or broke it).
    pub observations: u32,
    pub violations: u32,
    pub games_with_violations: u32,
    /// Violations per observation; `None` without observations.
    pub violation_rate: Option<f64>,
    /// The newer and the older half of the games that checked the rule.
    pub recent_rate: Option<f64>,
    pub previous_rate: Option<f64>,
    pub recent_observations: u32,
    pub previous_observations: u32,
    /// `weakness` / `strength` only from 20 observations; `observation` otherwise.
    pub kind: Kind,
    /// Only with at least 10 observations in each half.
    pub trend: Option<Trend>,
    pub status: Status,
    /// At most three, one per game, serious first.
    pub examples: Vec<PrincipleExample>,
}

/// A Brilliant or Great move played by the archive owner, linked to its exact review ply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrilliantMove {
    pub game_id: String,
    pub ply: u16,
    pub san: String,
    pub uci: String,
    pub class: MoveClass,
    /// Position immediately after the move, for the thumbnail and last-move highlight.
    pub fen_after: String,
    /// Owner's side, also the thumbnail orientation.
    pub color: Color,
    pub started_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionExample {
    pub game_id: String,
    pub ply: u16,
    pub opponent: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionChoice {
    pub uci: String,
    pub san: String,
    pub games: u32,
    pub mean_ep_loss: f64,
    pub examples: Vec<PositionExample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecurringPosition {
    pub fen: String,
    pub games: u32,
    pub choices: Vec<PositionChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisDepthCount {
    pub depth: u16,
    pub games: u32,
}

// ---- 5-Axis Skill Profile & Peer Cohort Benchmarks ----------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillAxisId {
    Openings,
    Tactics,
    BlunderControl,
    Conversion,
    Clock,
}

impl SkillAxisId {
    pub const ALL: [SkillAxisId; 5] = [
        SkillAxisId::Openings,
        SkillAxisId::Tactics,
        SkillAxisId::BlunderControl,
        SkillAxisId::Conversion,
        SkillAxisId::Clock,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SkillAxisId::Openings => "Openings",
            SkillAxisId::Tactics => "Tactics",
            SkillAxisId::BlunderControl => "Blunder Control",
            SkillAxisId::Conversion => "Conversion",
            SkillAxisId::Clock => "Clock",
        }
    }
}

/// One axis of the 5-axis Chess DNA skill profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillAxis {
    pub id: SkillAxisId,
    pub label: String,
    /// Documented 0..=100 score anchored to static cohort curves; `None` when no data exists.
    pub score: Option<f64>,
    /// Estimated skill Elo for this axis; `None` when no data exists.
    pub estimated_elo: Option<u16>,
    /// Typical score for the player's peer Elo cohort (for radar overlay).
    pub cohort_score: Option<f64>,
    /// True until both the overall archive and this axis meet `MIN_ESTABLISHED_N` (20).
    pub provisional: bool,
    pub sample_n: u32,
    pub sample_unit: String,
    /// Concise factual explanation of the raw metric behind the score.
    pub detail: String,
}

/// 5-axis Chess DNA Skill Profile; unlocked at `n >= 5` analysed games (`provisional` below 20).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillProfile {
    pub provisional: bool,
    pub games_analysed: u32,
    pub established_threshold: u32,
    pub overall_score: f64,
    pub overall_elo: u16,
    pub axes: Vec<SkillAxis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CohortDeltaStatus {
    Above,
    OnPar,
    Below,
    InsufficientData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CohortMetricComparison {
    pub id: String,
    pub label: String,
    pub player_value: Option<f64>,
    pub cohort_value: f64,
    pub delta: Option<f64>,
    pub higher_is_better: bool,
    /// `"percent"` or `"per_game"`.
    pub unit: String,
    pub sample_n: u32,
    pub status: CohortDeltaStatus,
}

/// Static peer-cohort comparison ("You vs typical 1400–1600s"), zero telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CohortBenchmark {
    pub version: String,
    pub band_id: String,
    pub band_label: String,
    pub player_rating: Option<u16>,
    /// True when the cohort band was inferred from accuracy because no rated games were present.
    pub rating_estimated: bool,
    pub metrics: Vec<CohortMetricComparison>,
}

// ---- Archive-Wide Tactics Motif Index -----------------------------------------------------

/// One clickable game + ply instance of a tactical motif.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotifExample {
    pub game_id: String,
    pub ply: u16,
    pub san: String,
    pub outcome: MotifOutcome,
    pub ep_loss: f64,
    pub started_at: Option<i64>,
}

/// Archive-wide counts for one tactical motif (`openply_coach::motifs::MOTIF_IDS`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TacticsMotifRow {
    pub id: String,
    pub label: String,
    pub found: u32,
    pub missed: u32,
    pub allowed: u32,
    pub total: u32,
    /// `found / (found + missed)` when the owner had tactical opportunities.
    pub find_rate: Option<f64>,
    /// Up to 6 clickable examples (prioritizing missed and allowed, plus found).
    pub examples: Vec<MotifExample>,
}

// ---- Conversion Ladders & Game Quality Bands ----------------------------------------------

/// One clickable board behind a conversion ladder rung.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LadderExample {
    pub game_id: String,
    pub ply: u16,
    pub san: String,
    pub outcome: Outcome,
    /// Evaluation in pawns from the owner's point of view at the key moment.
    pub eval_pawns: f64,
    /// Optional board FEN after `ply` for mini-board thumbnails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fen_after: Option<String>,
    pub color: Color,
    pub started_at: Option<i64>,
}

/// One rung (`+3`, `+5`, `+8` or `-3`, `-5`, `-8`) of the Conversion Ladder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionLadderRung {
    /// Positive for ahead (`3`, `5`, `8`), negative for behind (`-3`, `-5`, `-8`).
    pub pawns: i8,
    pub label: String,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// `wins / games` (0..1).
    pub win_rate: f64,
    /// `(wins + draws) / games` (0..1) — games saved from defeat.
    pub save_rate: f64,
    /// `(wins + 0.5 * draws) / games` (0..1).
    pub score_rate: f64,
    /// Clickable "boards behind these numbers" (throws first when ahead, saves first when behind).
    pub examples: Vec<LadderExample>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConversionLadder {
    pub ahead: Vec<ConversionLadderRung>,
    pub behind: Vec<ConversionLadderRung>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameQualityBandId {
    Spotless,
    Clean,
    HadBlunder,
    ThrownByOneMove,
}

/// One quality bucket partitioning all analysed games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameQualityBand {
    pub id: GameQualityBandId,
    pub label: String,
    pub description: String,
    pub games: u32,
    pub share: f64,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub example_ids: Vec<String>,
}

// ---- Deterministic Coach Brief ------------------------------------------------------------

/// Concise 2–3 sentence deterministic coaching brief built from the report's ranked evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachBrief {
    pub headline: String,
    pub narrative: String,
    pub provisional: bool,
    pub top_strength: Option<String>,
    pub top_bottleneck: Option<String>,
    pub next_focus: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsightsReport {
    pub generated_at: i64,
    pub filter: InsightsFilter,
    /// Games that match the filter and belong to the archive owner (colour known).
    pub games_considered: u32,
    /// Of those, games with a stored engine analysis.
    pub games_analysed: u32,
    /// Of the analysed, games where only the fast pass is stored.
    pub games_partial: u32,
    /// Stored analysis depth and number of games at each depth, ascending.
    #[serde(default)]
    pub analysis_depths: Vec<AnalysisDepthCount>,
    /// Counts by classification for the owner's analysed moves in the selected games.
    #[serde(default)]
    pub move_class_counts: std::collections::BTreeMap<MoveClass, u32>,
    #[serde(default)]
    pub recurring_positions: Vec<RecurringPosition>,
    /// Games that match the filter but cannot be attributed to a side.
    pub games_unattributed: u32,
    /// Every game in the archive, ignoring the filter (tells an empty archive from an empty filter).
    pub archive_total: u32,
    /// Ids of considered games without an analysis, newest first (capped at 5000).
    pub unanalysed_ids: Vec<String>,
    pub min_established_n: u32,
    pub summary: Summary,
    pub claims: Vec<Claim>,
    pub focus: Vec<Focus>,
    /// Principle patterns over the owner's analysed games, in display order; empty when none.
    pub principles: Vec<PrincipleInsight>,
    /// Owner-only Brilliant moves in the selected period, newest first.
    pub brilliants: Vec<BrilliantMove>,
    /// 5-axis Skill Profile (provisional at 5..19 analysed games, established at 20+).
    #[serde(default)]
    pub skill_profile: Option<SkillProfile>,
    /// Peer-cohort static reference comparison ("You vs typical 1400–1600s").
    #[serde(default)]
    pub cohort: Option<CohortBenchmark>,
    /// Archive-wide Tactics Motif Index (Found / Missed / Allowed) with clickable examples.
    #[serde(default)]
    pub tactics_motifs: Vec<TacticsMotifRow>,
    /// Win rates from +3/+5/+8 pawns ahead and save rates from -3/-5/-8 pawns behind.
    #[serde(default)]
    pub conversion_ladder: ConversionLadder,
    /// Partition of analysed games into Spotless / Clean / Had a blunder / Thrown by one move.
    #[serde(default)]
    pub game_bands: Vec<GameQualityBand>,
    /// Deterministic 2–3 sentence Coach Brief built from the ranked evidence.
    #[serde(default)]
    pub coach_brief: Option<CoachBrief>,
    pub trends: Trends,
    /// Labels for the games the claims and tables link to (keyed by game id).
    pub games: std::collections::BTreeMap<String, GameBrief>,
}
