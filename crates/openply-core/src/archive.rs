//! The archive of record: one SQLite file (WAL mode) shared by the desktop app and the
//! `openply-link` native host, which may both have it open at once.
//!
//! Layout notes: `games` carries one indexed column per [`GameQuery`] filter plus the whole
//! [`Game`] as JSON (so a row can be read back without reassembly); `game_alt_ids` maps every
//! id the game is known under to its primary id (dedupe in both directions); `tags`, `evals`
//! and `analyses` are keyed by game and profile.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use rusqlite::named_params;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params_from_iter};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, Position};

mod provenance;
mod training;
pub use provenance::{LOCAL_ONLY_PGN_MARKER, mark_pgn_local_only, pgn_is_local_only};
pub use training::{TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals};

use crate::ids::{ChessComGameKind, chesscom_typed_id, chesscom_typed_link, content_ids_for_game};
use crate::timecontrol::{clock_differences, speed_for_platform, think_times};
use crate::{
    AccuracyReport, Color, CoreError, Game, GameAnalysis, GameEvals, GameId, GameOrigin,
    GameResult, LinkedAccount, Opening, Platform, Player, PositionEval, Result, START_FEN, Speed,
    SpeedOrigin,
};

/// Archive schema version written by this build. Migrations are forward-only.
pub const SCHEMA_VERSION: i64 = 18;

/// Shared with standalone puzzle stores, which can also open without the Library.
pub const WOODPECKER_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS woodpecker_sets (
    id INTEGER PRIMARY KEY,
    options TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS woodpecker_items (
    set_id INTEGER NOT NULL REFERENCES woodpecker_sets(id) ON DELETE CASCADE,
    slot INTEGER NOT NULL,
    puzzle TEXT NOT NULL,
    PRIMARY KEY (set_id, slot)
);
CREATE TABLE IF NOT EXISTS woodpecker_cycles (
    set_id INTEGER NOT NULL REFERENCES woodpecker_sets(id) ON DELETE CASCADE,
    cycle INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    pending_ms INTEGER NOT NULL DEFAULT 0,
    step INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (set_id, cycle)
);
CREATE TABLE IF NOT EXISTS woodpecker_results (
    set_id INTEGER NOT NULL,
    cycle INTEGER NOT NULL,
    slot INTEGER NOT NULL,
    solved INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    played_at INTEGER NOT NULL,
    PRIMARY KEY (set_id, cycle, slot),
    FOREIGN KEY (set_id, cycle) REFERENCES woodpecker_cycles(set_id, cycle) ON DELETE CASCADE,
    FOREIGN KEY (set_id, slot) REFERENCES woodpecker_items(set_id, slot) ON DELETE CASCADE
);
"#;

/// One persisted decision-journal entry: the user's pre-reveal evaluation, candidate move,
/// confidence, and reasoning paired with the post-reveal engine/coach comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionEntry {
    pub id: String,
    pub game_id: String,
    pub ply: u32,
    pub fen: String,
    pub color: String,
    pub user_eval: String,
    pub candidate_uci: String,
    pub candidate_san: String,
    pub confidence: u8,
    pub reasoning: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revealed_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_best_uci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_best_san: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_eval_cp: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_eval_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_uci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_san: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coach_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_best: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_accurate: Option<bool>,
    #[serde(default)]
    pub missed_defense: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

/// User's review progress for a game, distinct from engine-analysis coverage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    #[default]
    Unreviewed,
    InReview,
    Reviewed,
}

/// Persisted per-game review session state: which key moments, variations, and coach explanations
/// the user has actually examined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewProgress {
    pub game_id: String,
    pub status: ReviewStatus,
    #[serde(default)]
    pub key_moments_total: u32,
    #[serde(default)]
    pub examined_plies: Vec<u32>,
    #[serde(default)]
    pub examined_variations: Vec<String>,
    #[serde(default)]
    pub examined_explanations: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ply: Option<u32>,
    #[serde(default)]
    pub updated_at: i64,
}

/// What saving a PGN edit did to the game's stored analysis.
///
/// An edit that changes what the analysis was computed from (moves, start position, clocks, the
/// time control or a rating) removes the graded analysis, but engine evaluations describe
/// positions, not games: every evaluation of a position the edited game still reaches stays
/// valid. Those are kept so the next analysis run searches only what the edit changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgnEditAnalysis {
    /// The stored graded analysis no longer describes the game and was removed.
    pub invalidated: bool,
    /// Every position is the same as before (only clocks, ratings or the time control changed).
    /// The stored evaluations were kept in place, so the game can be regraded without the engine.
    pub positions_unchanged: bool,
    /// Plies at the start of the game whose positions are unchanged (the common prefix of the
    /// old and new move lists from the same start position).
    pub preserved_plies: u16,
    /// Position evaluations kept to seed the next analysis run when the moves changed: the
    /// unchanged prefix plus any later position the edited game still reaches by transposition.
    pub retained_positions: usize,
}

/// Provider-specific progress, committed only after an entire successful sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSyncCheckpoint {
    /// Chess.com scan start or Lichess creation cutoff, in Unix milliseconds.
    pub through_ms: i64,
    /// Case-sensitive Lichess IDs for games whose final state is still pending.
    pub pending_game_ids: BTreeSet<String>,
    /// When Lichess was first found to return nothing at all for a pending game.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub absent_since: BTreeMap<String, i64>,
}

/// The owner's side in a game, derived from the owner-flagged linked accounts on its platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerSide {
    White,
    Black,
    Both,
    Neither,
}

/// Owner-perspective result filter. Win/Loss/Draw require exactly one owned side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerResult {
    Win,
    Loss,
    Draw,
    Both,
    Neither,
    /// At least one side is the owner: White, Black or Both. The counterpart of `Neither`.
    Mine,
}

/// How long a writer waits for the other process's lock before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Only an explicit import may restore a game the user removed from the Library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Manual,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpsertOutcome {
    Inserted,
    /// Already stored, or previously deleted and skipped by an automatic import.
    Duplicate,
    /// Same game already stored; missing fields (clocks, ratings, url, opening) were filled in.
    Updated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertResult {
    pub game_id: GameId,
    pub outcome: UpsertOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSort {
    NewestFirst,
    OldestFirst,
    /// Highest accuracy of the archive owner's side first; games without one go last. Both added
    /// sorts keep the numeric case `read_summary` uses, so a row never ranks differently from the
    /// accuracy the list shows (white's when the owning colour is unknown).
    AccuracyFirst,
    /// Highest rating of the archive owner's side in the game first; games without ratings last.
    RatingFirst,
}

/// Change counters for one listed game, for caches of facts derived from it.
///
/// Every content change to a stored game (moves, headers, tags, favourite, opening, owner
/// override) or to a stored analysis gives that row a new value from one archive-wide counter,
/// so equal revisions mean equal content. Rows written before revisions existed read 0 until
/// they next change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameRevision {
    pub game: i64,
    /// Revision of the analysis [`Archive::get_analysis`] returns for the game with no profile
    /// given (the same row the summary's accuracy comes from), if there is one.
    pub analysis: Option<i64>,
}

/// One game whose best stored analysis predates the current grading rules version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleAnalysisRow {
    pub game_id: GameId,
    pub profile_id: String,
    pub rules_version: String,
    /// Whether this exact engine profile has stored evals to regrade from.
    pub has_evals: bool,
}

/// Filter for the game list. All fields are optional and combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameQuery {
    pub platform: Option<Platform>,
    pub speed: Option<Speed>,
    pub user_color: Option<Color>,
    pub result: Option<GameResult>,
    pub owner_result: Option<OwnerResult>,
    /// Case-insensitive match on either player's name.
    pub player: Option<String>,
    pub opening_eco: Option<String>,
    /// Search text for the opening. Every word must be part of the opening's name or, when it looks
    /// like one (`B`, then one or two digits), start its ECO code. Case, accents, apostrophes and
    /// Defence/Defense do not matter. Games without an opening never match.
    pub opening: Option<String>,
    /// Inclusive bounds on the opponent's rating. Games without that rating never match. When no
    /// single side is the owner's, either player's rating may match, like the `player` filter.
    pub opponent_rating_min: Option<u16>,
    pub opponent_rating_max: Option<u16>,
    pub tag: Option<String>,
    /// Extra required tags can be combined with the primary tag and the exclusion filter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_tags: Vec<String>,
    /// Games carrying this tag are left out (the library hides practice games by default).
    pub exclude_tag: Option<String>,
    pub favourite_only: bool,
    pub analysed_only: bool,
    #[serde(default)]
    pub unanalysed_only: bool,
    pub review_status: Option<ReviewStatus>,
    /// Inclusive lower bound on `started_at` (Unix ms). Games without a date never match.
    pub started_after: Option<i64>,
    /// Inclusive upper bound on `started_at` (Unix ms). Games without a date never match.
    pub started_before: Option<i64>,
    /// The first and last day of the same search as midnight UTC, for games of which only the date
    /// is known. They stand at midnight UTC of their date, whatever the reader's time zone is.
    pub date_only_from: Option<i64>,
    pub date_only_to: Option<i64>,
    pub sort: Option<GameSort>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Row for list views: everything a game list needs without loading moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameSummary {
    pub id: GameId,
    pub platform: Platform,
    pub white: crate::Player,
    pub black: crate::Player,
    /// Exactly one owner side, for compatibility with existing user-colour callers.
    pub user_color: Option<Color>,
    /// The full owner relationship, including the Both and Neither cases.
    pub owner_side: OwnerSide,
    pub result: GameResult,
    pub speed: Option<Speed>,
    pub time_control_raw: String,
    pub started_at: Option<i64>,
    pub ply_count: u16,
    pub opening: Option<crate::Opening>,
    /// Where a practice/play-out game was started from, when it came from another game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<GameOrigin>,
    pub favourite: bool,
    /// Accuracy (default method) of the user's side, or white's when unknown, if analysed.
    pub accuracy: Option<f64>,
    pub analysis_depth: Option<u16>,
    /// User's review progress state, distinct from engine analysis coverage.
    #[serde(default)]
    pub review_status: ReviewStatus,
    #[serde(default)]
    pub review_examined_count: u32,
    #[serde(default)]
    pub review_total_count: u32,
}

#[derive(Debug)]
pub struct Archive {
    conn: rusqlite::Connection,
}

const SCHEMA_V1: &str = r#"
CREATE TABLE games (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    platform TEXT NOT NULL,
    external_id TEXT,
    url TEXT,
    white_name TEXT NOT NULL,
    white_l TEXT NOT NULL,
    white_rating INTEGER,
    white_title TEXT,
    black_name TEXT NOT NULL,
    black_l TEXT NOT NULL,
    black_rating INTEGER,
    black_title TEXT,
    user_color TEXT,
    result TEXT NOT NULL,
    termination TEXT,
    speed TEXT,
    speed_origin TEXT NOT NULL,
    time_control_raw TEXT NOT NULL,
    initial_ms INTEGER NOT NULL,
    increment_ms INTEGER NOT NULL,
    delay_ms INTEGER NOT NULL,
    delay_kind TEXT NOT NULL,
    periods TEXT NOT NULL,
    daily_seconds INTEGER,
    rated INTEGER,
    started_at INTEGER,
    initial_fen TEXT NOT NULL,
    ply_count INTEGER NOT NULL,
    opening_eco TEXT,
    opening_name TEXT,
    opening_book_plies INTEGER,
    pgn TEXT NOT NULL,
    favourite INTEGER NOT NULL DEFAULT 0,
    imported_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    game_json TEXT NOT NULL
);
CREATE INDEX idx_games_started_at ON games(started_at);
CREATE INDEX idx_games_platform ON games(platform);
CREATE INDEX idx_games_speed ON games(speed);
CREATE INDEX idx_games_result ON games(result);
CREATE INDEX idx_games_user_color ON games(user_color);
CREATE INDEX idx_games_favourite ON games(favourite);
CREATE INDEX idx_games_opening_eco ON games(opening_eco);

CREATE TABLE game_alt_ids (
    alt_id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE
);
CREATE INDEX idx_alt_ids_game ON game_alt_ids(game_id);

CREATE TABLE tags (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (game_id, tag)
);
CREATE INDEX idx_tags_tag ON tags(tag);

CREATE TABLE evals (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    depth INTEGER NOT NULL,
    json TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (game_id, profile_id)
);

CREATE TABLE analyses (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    status TEXT NOT NULL,
    depth INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    json TEXT NOT NULL,
    PRIMARY KEY (game_id, profile_id)
);

CREATE TABLE accounts (
    platform TEXT NOT NULL,
    username TEXT NOT NULL,
    synced_until INTEGER,
    last_sync_at INTEGER,
    enabled INTEGER NOT NULL,
    PRIMARY KEY (platform, username)
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// Backend-specific evaluation answers shared by every game with the same position.
const SCHEMA_V2: &str = r#"
CREATE TABLE position_cache (
    fen TEXT PRIMARY KEY,
    json TEXT NOT NULL
);
"#;

/// Owner identity lives on accounts, not on imported games. Existing linked accounts were all
/// imported as the user's own, so the migration opts them in explicitly.
const SCHEMA_V3: &str = r#"
ALTER TABLE accounts ADD COLUMN is_owner INTEGER NOT NULL DEFAULT 1;
CREATE INDEX idx_accounts_owner ON accounts(platform, is_owner, username);
"#;

/// Practice games were stored as over-the-board games before the platform existed; correct both
/// the indexed column and the JSON payload so old rows list, filter and derive their owner like
/// games created after the fix.
const SCHEMA_V4: &str = r#"
UPDATE games SET
    platform = 'practice',
    game_json = json_set(game_json, '$.platform', 'practice')
WHERE platform = 'otb'
  AND EXISTS (SELECT 1 FROM tags t WHERE t.game_id = games.id AND lower(t.tag) = 'practice');
"#;

/// Review bookmarks: saved positions with the user's note and named variation branches. They are
/// the user's own analysis, so they live in the archive of record rather than in the webview.
/// `game_id` is kept as given (no foreign key) so a bookmark survives a re-import of its game;
/// deleting the game ([`Archive::delete_games`]) removes it.
const SCHEMA_V5: &str = r#"
CREATE TABLE IF NOT EXISTS review_bookmarks (
    game_id TEXT NOT NULL,
    ply INTEGER NOT NULL,
    sort_order INTEGER NOT NULL,
    position TEXT NOT NULL,
    game TEXT NOT NULL,
    note TEXT NOT NULL,
    branches TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (game_id, ply)
);
"#;

/// Resumable review sessions: tracks which key moments, variations, and coach explanations the
/// user has actually examined, independent of engine-analysis coverage.
const SCHEMA_V9: &str = r#"
CREATE TABLE IF NOT EXISTS review_progress (
    game_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    key_moments_total INTEGER NOT NULL DEFAULT 0,
    examined_plies TEXT NOT NULL DEFAULT '[]',
    examined_variations TEXT NOT NULL DEFAULT '[]',
    examined_explanations TEXT NOT NULL DEFAULT '[]',
    last_ply INTEGER,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_review_progress_status ON review_progress(status);
"#;

/// Engine evaluations kept across a PGN edit that changed the moves: the positions the edited
/// game still reaches, keyed by FEN and seeding the next analysis run. Cleared as soon as full
/// evals for the edited game are stored. One row per (game, engine profile), shaped like `evals`.
const SCHEMA_V10: &str = r#"
CREATE TABLE IF NOT EXISTS retained_evals (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL,
    json TEXT NOT NULL,
    PRIMARY KEY (game_id, profile_id)
);
"#;

/// Content revisions (see [`GameRevision`]). One counter shared by games and analyses; the
/// triggers stamp a row on insert and whenever an update changes its content, so a re-import that
/// stores an identical row keeps its revision and the caches keyed by it stay warm.
const SCHEMA_V12_REVISIONS: &str = r#"
CREATE TABLE IF NOT EXISTS revision_counter (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT OR IGNORE INTO revision_counter (id, value) VALUES (1, 0);

CREATE TRIGGER IF NOT EXISTS games_revision_on_insert AFTER INSERT ON games
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE games SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS games_revision_on_update AFTER UPDATE ON games
WHEN NEW.revision IS OLD.revision
 AND (NEW.game_json IS NOT OLD.game_json OR NEW.owner_override IS NOT OLD.owner_override)
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE games SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;

CREATE TRIGGER IF NOT EXISTS analyses_revision_on_insert AFTER INSERT ON analyses
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE analyses SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER IF NOT EXISTS analyses_revision_on_update AFTER UPDATE ON analyses
WHEN NEW.revision IS OLD.revision
 AND (NEW.json IS NOT OLD.json OR NEW.status IS NOT OLD.status OR NEW.depth IS NOT OLD.depth)
BEGIN
    UPDATE revision_counter SET value = value + 1 WHERE id = 1;
    UPDATE analyses SET revision = (SELECT value FROM revision_counter WHERE id = 1)
    WHERE rowid = NEW.rowid;
END;
"#;

/// Persistent decision journal and calibration learning record.
const SCHEMA_V13: &str = r#"
CREATE TABLE IF NOT EXISTS decision_journal (
    id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL,
    ply INTEGER NOT NULL,
    fen TEXT NOT NULL,
    color TEXT NOT NULL,
    user_eval TEXT NOT NULL,
    candidate_uci TEXT NOT NULL,
    candidate_san TEXT NOT NULL,
    confidence INTEGER NOT NULL,
    reasoning TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT '[]',
    revealed_at INTEGER,
    engine_best_uci TEXT,
    engine_best_san TEXT,
    engine_eval_cp INTEGER,
    engine_eval_label TEXT,
    played_uci TEXT,
    played_san TEXT,
    played_class TEXT,
    coach_summary TEXT,
    matched_best INTEGER,
    eval_accurate INTEGER,
    missed_defense INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_decision_journal_game ON decision_journal(game_id, ply);
CREATE INDEX IF NOT EXISTS idx_decision_journal_created ON decision_journal(created_at DESC);
"#;

/// One saved review position. Field names match the UI's `ReviewBookmark` (camelCase), and
/// `branches` is the UI's variation tree, stored as opaque JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBookmark {
    pub game_id: String,
    pub ply: u32,
    pub position: String,
    pub game: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches: Option<serde_json::Value>,
}

/// A free-board study. Its source game, when supplied, is descriptive and may be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStudy {
    pub id: String,
    pub name: String,
    pub source_game: Option<StudySourceGame>,
    /// Screenshot-derived positions must stay off remote evaluation and explorer services.
    #[serde(default)]
    pub local_only: bool,
    pub tree: StudyTree,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudySourceGame {
    pub game_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ply: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyTree {
    pub fen: String,
    pub comment: String,
    pub moves: Vec<StudyMove>,
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyMove {
    /// An earlier entry in this tree, indexed with the root at zero.
    pub parent: usize,
    pub uci: String,
    pub comment: String,
}

const GAME_COLUMNS: &str = "id, source, platform, external_id, url,
    white_name, white_l, white_rating, white_title,
    black_name, black_l, black_rating, black_title,
    user_color, result, termination, speed, speed_origin,
    time_control_raw, initial_ms, increment_ms, delay_ms, delay_kind, periods, daily_seconds,
    rated, started_at, initial_fen, ply_count,
    opening_eco, opening_name, opening_book_plies,
    pgn, favourite, imported_at, updated_at, game_json";

/// Query-time owner derivation. An explicit per-game `owner_override` takes precedence when set.
/// Otherwise practice games derive from their stored colour, and chess.com/Lichess games match
/// owner-flagged accounts on the same platform case-insensitively (covering pasted PGNs whose
/// Site/Link identified the server).
const OWNER_SIDE_SQL: &str = "CASE \
    WHEN g.owner_override IN ('white', 'black', 'both', 'neither') THEN g.owner_override \
    WHEN g.platform = 'practice' AND g.user_color = 'w' THEN 'white' \
    WHEN g.platform = 'practice' AND g.user_color = 'b' THEN 'black' \
    ELSE CASE \
        WHEN EXISTS (SELECT 1 FROM accounts aw WHERE aw.platform = g.platform AND aw.is_owner = 1 \
                        AND lower(aw.username) = g.white_l) \
        THEN CASE \
            WHEN EXISTS (SELECT 1 FROM accounts ab WHERE ab.platform = g.platform AND ab.is_owner = 1 \
                            AND lower(ab.username) = g.black_l) \
            THEN 'both' ELSE 'white' END \
        WHEN EXISTS (SELECT 1 FROM accounts ab WHERE ab.platform = g.platform AND ab.is_owner = 1 \
                        AND lower(ab.username) = g.black_l) \
        THEN 'black' \
        ELSE 'neither' END \
    END";

/// Which stored analysis is a game's best: complete before partial, then deepest, then by
/// profile id so the game list and [`Archive::get_analysis`] always agree on the row (the list's
/// accuracy and revision describe the analysis a review or report reads).
const BEST_ANALYSIS_ORDER: &str = "(status = 'complete') DESC, depth DESC, profile_id ASC";
const BEST_ANALYSIS_ORDER_A2: &str =
    "(a2.status = 'complete') DESC, a2.depth DESC, a2.profile_id ASC";

/// The few facts whole-archive queries need from the stored JSON, answered from the indexes
/// [`ensure_summary_indexes`] builds so they never read the JSON itself (tens of kilobytes per
/// game). SQLite only uses an indexed expression when the query spells it the same way, hence the
/// shared constants, written for the aliases `an` (analyses) and `og` (games). `json_valid` keeps
/// one unreadable row from failing the index, and with it the archive.
const ACCURACY_SQL: &str =
    "CASE WHEN json_valid(an.json) THEN json_extract(an.json, '$.accuracy') END";
const RULES_VERSION_SQL: &str = "CASE WHEN json_valid(an.json) \
    THEN COALESCE(json_extract(an.json, '$.grading.rules_version'), '') END";
const ORIGIN_SQL: &str =
    "CASE WHEN json_valid(og.game_json) THEN json_extract(og.game_json, '$.origin') END";

/// Columns [`read_summary`] expects, in order (indexes 0..=17, then the origin, the analysis
/// accuracy, the owner side, the review progress and the analysis depth).
const SUMMARY_COLUMNS: &str = "g.id, g.platform, g.white_name, g.white_rating, g.white_title, \
    g.black_name, g.black_rating, g.black_title, g.user_color, g.result, g.speed, \
    g.time_control_raw, g.started_at, g.ply_count, g.opening_eco, g.opening_name, \
    g.opening_book_plies, g.favourite";

impl Archive {
    /// Open (creating and migrating if needed) the archive at `path`. Enables WAL and a busy
    /// timeout so the app and the link host can share it.
    pub fn open(path: &Path) -> Result<Archive> {
        Archive::from_connection(Connection::open(path)?)
    }

    /// Independent reader for an already open, migrated archive. No DDL or writer lock.
    /// The optional memory map is file-backed and released when the reader drops.
    pub fn open_read_only(path: &Path, map_bytes: u32) -> Result<Archive> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        if map_bytes > 0 {
            // Mapping is an optimisation only. SQLite can decline it on some systems.
            let _ = conn.pragma_update(None, "mmap_size", map_bytes);
        }
        Ok(Archive { conn })
    }

    /// Reader for a program that only visits the archive (`openply-mcp`): never creates, migrates,
    /// checkpoints or writes it, and refuses any schema but the one this build knows.
    pub fn open_visitor(path: &Path) -> Result<Archive> {
        let archive = Self::open_read_only(path, 0)?;
        archive.conn.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )?;
        archive.conn.pragma_update(None, "query_only", "ON")?;
        let found = archive.schema_version()?;
        if found > SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        if found < SCHEMA_VERSION {
            return Err(CoreError::Invalid(format!(
                "archive schema version {found} is older than this build reads ({SCHEMA_VERSION})"
            )));
        }
        Ok(archive)
    }

    /// Pin a read transaction immediately so parallel readers can verify they all
    /// started between the same two commits. Dropping the archive releases it.
    pub fn open_read_snapshot(path: &Path, map_bytes: u32) -> Result<Archive> {
        let archive = Self::open_read_only(path, map_bytes)?;
        // BEGIN alone is deferred until the first read.
        archive
            .conn
            .execute_batch("BEGIN; SELECT 1 FROM sqlite_schema LIMIT 1;")?;
        Ok(archive)
    }

    pub fn open_in_memory() -> Result<Archive> {
        Archive::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Archive> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // The per-game statements below are cached: compiling one, with the triggers it fires,
        // costs more than running it, and imports and archive scans run them for every game.
        conn.set_prepared_statement_cache_capacity(32);
        // `journal_mode` answers with a row; in-memory databases report "memory" instead of WAL.
        // Switching a new file to WAL while another process opens it can answer SQLITE_BUSY
        // without consulting the busy handler, so that one step is retried for the same budget.
        let started = std::time::Instant::now();
        loop {
            match conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
                row.get::<_, String>(0)
            }) {
                Ok(_mode) => break,
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if error.code == rusqlite::ErrorCode::DatabaseBusy
                        && started.elapsed() < BUSY_TIMEOUT =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.into()),
            }
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&conn)?;
        ensure_summary_indexes(&conn)?;
        // Tidying up: when it cannot run now, the next start tries again.
        let _ = clear_invented_think_times(&conn);
        let _ = separate_misfiled_chesscom_games(&conn);
        Ok(Archive { conn })
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Insert or merge a game. Dedupe matches on `id` and on every `alternate_ids` entry in both
    /// directions. On a match the stored record keeps its id and gains missing data.
    pub fn upsert_game(&self, game: &Game) -> Result<UpsertResult> {
        self.import_game(game, ImportMode::Manual)
    }

    /// Keep the check for a previous deletion in the same transaction as the insert.
    pub fn import_game(&self, game: &Game, mode: ImportMode) -> Result<UpsertResult> {
        // IMMEDIATE: this reads (dedupe) before it writes. A deferred transaction would fail with
        // SQLITE_BUSY_SNAPSHOT, without waiting, whenever another connection (the link host, the
        // practice store) committed in between.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let existing = self.find_existing(game)?;
        // An incoming mark applies to the record it merges into, even when nothing else changes.
        if self.is_local_only(game)? {
            provenance::record_game(&tx, game)?;
            if let Some(id) = &existing
                && let Some(stored) = self.load_game(id)?
            {
                provenance::record_game(&tx, &stored)?;
            }
        }
        let result = match existing {
            None => {
                let mut stored = normalize_for_insert(game);
                let incoming_kind = game_chesscom_kind(&stored);
                // If an existing legacy row occupies primary `games.id = chesscom:<digits>` with
                // the opposite kind (e.g. a legacy daily game when the live game with the same
                // number arrives), store this game under its typed id so both stay in the archive.
                if let Some((None, number)) = chesscom_typed_id(stored.id.as_str())
                    && self.primary_exists(stored.id.as_str())?
                {
                    let number = number.to_string();
                    let typed = match incoming_kind {
                        Some(ChessComGameKind::Daily) => format!("chesscom:daily-{number}"),
                        _ => format!("chesscom:live-{number}"),
                    };
                    stored.id = GameId(typed);
                    stored.alternate_ids.retain(|id| {
                        id != stored.id.as_str() && !is_bare_chesscom_number(id, &number)
                    });
                }
                if let Some(deleted) = self.deleted_identity(game)? {
                    if mode == ImportMode::Automatic {
                        return Ok(UpsertResult {
                            game_id: deleted,
                            outcome: UpsertOutcome::Duplicate,
                        });
                    }
                    // Restore the old aliases too, so another source will recognise this copy.
                    // If a pre-update tombstone matched only on a bare `chesscom:<n>` while its
                    // recorded `pgn:` content ids belong to another game (e.g. a deleted daily
                    // game before daily ids were separated), do not copy those foreign aliases
                    // onto this game and leave the other game's content/uuid tombstones intact.
                    let bare_self = bare_chesscom_alias(stored.id.as_str());
                    let stored_content = content_ids_for_game(&stored);
                    let mut aliases_stmt =
                        tx.prepare("SELECT id FROM deleted_game_ids WHERE game_id = ?1")?;
                    let deleted_aliases: Vec<String> = aliases_stmt
                        .query_map([deleted.as_str()], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    drop(aliases_stmt);
                    let has_tombstone_content =
                        deleted_aliases.iter().any(|id| id.starts_with("pgn:"));
                    let matches_content_or_alt = deleted_aliases.iter().any(|id| {
                        stored_content.iter().any(|c| c == id)
                            || (id != stored.id.as_str()
                                && stored.alternate_ids.iter().any(|a| a == id))
                    });
                    let foreign_bare_tombstone =
                        matches!(chesscom_typed_id(stored.id.as_str()), Some((None, _)))
                            && has_tombstone_content
                            && !matches_content_or_alt;
                    if foreign_bare_tombstone {
                        tx.execute(
                            "DELETE FROM deleted_game_ids WHERE id = ?1",
                            [stored.id.as_str()],
                        )?;
                    } else {
                        for alias in deleted_aliases {
                            if alias != stored.id.as_str()
                                && bare_self.as_deref() != Some(alias.as_str())
                                && !stored.alternate_ids.contains(&alias)
                            {
                                stored.alternate_ids.push(alias);
                            }
                        }
                        tx.execute(
                            "DELETE FROM deleted_game_ids WHERE game_id = ?1",
                            [deleted.as_str()],
                        )?;
                    }
                }
                // Earlier versions could file this game under another one with the same moves, or
                // merge a Chess.com live and daily game sharing the same number. Reclaim aliases
                // that belong to `stored` and not to the other row.
                let own = server_game(stored.id.as_str());
                let public = public_id(stored.id.as_str());
                let mut touched = std::collections::HashSet::new();
                for known in std::iter::once(&stored.id.0)
                    .chain(&public)
                    .chain(&stored.alternate_ids)
                {
                    let Some(wrong) = self.resolve_id_direct(known)? else {
                        continue;
                    };
                    if wrong == stored.id || !touched.insert(wrong.0.clone()) {
                        continue;
                    }
                    if let Some(mut other) = self.load_game(&wrong)? {
                        let other_content = content_ids_for_game(&other);
                        let before_len = other.alternate_ids.len();
                        other.alternate_ids.retain(|id| {
                            if id == stored.id.as_str() || (own.is_some() && server_game(id) == own)
                            {
                                return false;
                            }
                            if stored.alternate_ids.iter().any(|s| s == id)
                                && !other_content.iter().any(|c| c == id)
                            {
                                return false;
                            }
                            true
                        });
                        if other.alternate_ids.len() != before_len {
                            self.replace_row(&tx, &other)?;
                            self.replace_alternates(&tx, &other)?;
                        }
                    }
                }
                self.insert_game(&tx, &stored)?;
                UpsertResult {
                    game_id: stored.id.clone(),
                    outcome: UpsertOutcome::Inserted,
                }
            }
            Some(id) => {
                let mut stored = self
                    .load_game(&id)?
                    .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
                let before = stored.clone();
                let changed = if self.original_pgn(&id)?.is_some() {
                    // A local edit is authoritative, including fields the user explicitly cleared.
                    merge_alternates(&mut stored, game)
                } else {
                    merge_missing(&mut stored, game)
                };
                if !changed {
                    tx.commit()?;
                    return Ok(UpsertResult {
                        game_id: id,
                        outcome: UpsertOutcome::Duplicate,
                    });
                }
                stored.updated_at = stored.updated_at.max(game.updated_at);
                self.replace_row(&tx, &stored)?;
                self.replace_tags(&tx, &stored)?;
                self.replace_alternates(&tx, &stored)?;
                if !as_graded(&before).analysis_inputs_match(&as_graded(&stored)) {
                    // The merge filled in moves, clocks or ratings: the graded analysis no longer
                    // describes the game. Same rule as a PGN edit: drop the analysis, keep every
                    // evaluation of a position the merged game still reaches.
                    let edit = PositionEdit::between(&before, &stored);
                    tx.execute(
                        "DELETE FROM analyses WHERE game_id = ?1",
                        [stored.id.as_str()],
                    )?;
                    if !edit.unchanged {
                        self.retain_evals(&tx, &stored.id, &edit)?;
                    }
                }
                UpsertResult {
                    game_id: stored.id.clone(),
                    outcome: UpsertOutcome::Updated,
                }
            }
        };
        tx.commit()?;
        Ok(result)
    }

    pub fn get_game(&self, id: &GameId) -> Result<Option<Game>> {
        match self.resolve_id(id.as_str())? {
            Some(primary) => {
                let Some((mut game, owner_override)) = self.load_game_with_override(&primary)?
                else {
                    return Ok(None);
                };
                game.user_color = match self.owner_side_for_game(&game, owner_override)? {
                    OwnerSide::White => Some(Color::White),
                    OwnerSide::Black => Some(Color::Black),
                    OwnerSide::Both | OwnerSide::Neither => None,
                };
                Ok(Some(game))
            }
            None => Ok(None),
        }
    }

    /// Fetch both records for a primary id and owner already resolved by the game list.
    /// One statement keeps the pair consistent and avoids two alternate-id lookups and
    /// another owner query per analysed game.
    pub fn listed_game_analysis(
        &self,
        summary: &GameSummary,
    ) -> Result<(Option<Game>, Option<GameAnalysis>)> {
        let sql = format!(
            "SELECT g.game_json, (SELECT json FROM analyses WHERE game_id = g.id
              ORDER BY {BEST_ANALYSIS_ORDER} LIMIT 1) FROM games g WHERE g.id = ?1"
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        let mut rows = statement.query([summary.id.as_str()])?;
        let Some(row) = rows.next()? else {
            return Ok((None, None));
        };
        let mut game: Game = serde_json::from_str(&row.get::<_, String>(0)?)?;
        game.user_color = summary.user_color;
        let analysis = row
            .get::<_, Option<String>>(1)?
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        Ok((Some(game), analysis))
    }

    /// Explicitly mark which side the archive owner played for this game, or pass `None` to
    /// clear the override and return to automatic account matching. Returns the effective side.
    pub fn set_game_owner_override(
        &self,
        id: &GameId,
        side: Option<OwnerSide>,
    ) -> Result<OwnerSide> {
        let primary = self
            .resolve_id(id.as_str())?
            .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
        let raw = side.map(|s| enum_text(&s)).transpose()?;
        self.conn.execute(
            "UPDATE games SET owner_override = ?1 WHERE id = ?2",
            rusqlite::params![raw, primary.as_str()],
        )?;
        let Some((game, owner_override)) = self.load_game_with_override(&primary)? else {
            return Err(CoreError::NotFound(primary.0));
        };
        self.owner_side_for_game(&game, owner_override)
    }

    /// The explicit per-game owner override stored on this game, or `None` when automatic.
    pub fn get_game_owner_override(&self, id: &GameId) -> Result<Option<OwnerSide>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT owner_override FROM games WHERE id = ?1",
                [primary.as_str()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        raw.as_deref().map(enum_from_text).transpose()
    }

    /// The effective owner side for this game (explicit override when set, else derived).
    pub fn get_game_owner_side(&self, id: &GameId) -> Result<Option<OwnerSide>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let Some((game, owner_override)) = self.load_game_with_override(&primary)? else {
            return Ok(None);
        };
        Ok(Some(self.owner_side_for_game(&game, owner_override)?))
    }

    /// The PGN saved before the first local edit, addressed by the primary game id.
    pub fn original_pgn(&self, id: &GameId) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT pgn FROM original_game_pgns WHERE game_id = ?1")?
            .query_row([id.as_str()], |row| row.get(0))
            .optional()?)
    }

    /// Save a parsed edit and preserve the original in the same transaction. Returns whether the
    /// stored analysis was invalidated; [`Archive::save_game_pgn_with_outcome`] says what was kept.
    pub fn save_game_pgn(&self, previous: &Game, edited: &Game) -> Result<bool> {
        Ok(self
            .save_game_pgn_with_outcome(previous, edited)?
            .invalidated)
    }

    /// Save a parsed edit and preserve the original in the same transaction.
    ///
    /// When the edit invalidates the graded analysis, only the analysis is dropped outright. If
    /// every position is unchanged the evaluations stay where they are. Otherwise each stored
    /// evaluation of a position the edited game still reaches (the unchanged prefix, and later
    /// positions reached again by transposition) moves to the retained store, which seeds the
    /// next run (see [`Archive::get_retained_evals`]); the rest are discarded.
    pub fn save_game_pgn_with_outcome(
        &self,
        previous: &Game,
        edited: &Game,
    ) -> Result<PgnEditAnalysis> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let stored = self.stored_game(&previous.id)?;
        if stored.pgn != previous.pgn || stored.updated_at != previous.updated_at {
            return Err(CoreError::Invalid(
                "This game changed in the library. Reopen the PGN editor to load the latest version.".into(),
            ));
        }

        let mut game = edited.clone();
        game.id = stored.id;
        game.alternate_ids = stored.alternate_ids;
        game.tags = stored.tags;
        game.favourite = stored.favourite;
        game.user_color = stored.user_color;
        let analysis_invalidated = !previous.analysis_inputs_match(&game);
        tx.execute(
            "INSERT OR IGNORE INTO original_game_pgns (game_id, pgn) VALUES (?1, ?2)",
            rusqlite::params![game.id.as_str(), stored.pgn],
        )?;
        self.replace_row(&tx, &game)?;
        let mut outcome = PgnEditAnalysis {
            invalidated: analysis_invalidated,
            ..PgnEditAnalysis::default()
        };
        if analysis_invalidated {
            // `previous` is the stored version (checked above): the one the stored evals describe.
            let edit = PositionEdit::between(previous, &game);
            outcome.positions_unchanged = edit.unchanged;
            outcome.preserved_plies = edit.preserved_plies();
            tx.execute(
                "DELETE FROM analyses WHERE game_id = ?1",
                [game.id.as_str()],
            )?;
            if !edit.unchanged {
                outcome.retained_positions = self.retain_evals(&tx, &game.id, &edit)?;
            }
        }
        tx.commit()?;
        Ok(outcome)
    }

    /// Move the still-valid evaluations of an edited game from `evals` (and an earlier edit's
    /// retained store) into the retained store, dropping the rest. Returns how many were kept.
    fn retain_evals(&self, conn: &Connection, id: &GameId, edit: &PositionEdit) -> Result<usize> {
        let mut by_profile: Vec<(String, GameEvals)> = Vec::new();
        for (table, aligned) in [("evals", true), ("retained_evals", false)] {
            let mut statement = conn.prepare(&format!(
                "SELECT profile_id, json FROM {table} WHERE game_id = ?1 ORDER BY profile_id"
            ))?;
            let rows = statement.query_map([id.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (profile_id, json) = row?;
                let Ok(evals) = serde_json::from_str::<GameEvals>(&json) else {
                    continue;
                };
                let kept = edit.retain(&evals.positions, aligned);
                match by_profile
                    .iter_mut()
                    .find(|(stored, _)| *stored == profile_id)
                {
                    Some((_, existing)) => existing.positions.extend(kept),
                    None => by_profile.push((
                        profile_id,
                        GameEvals {
                            game_id: id.clone(),
                            profile: evals.profile,
                            positions: kept,
                        },
                    )),
                }
            }
        }
        conn.execute("DELETE FROM evals WHERE game_id = ?1", [id.as_str()])?;
        conn.execute(
            "DELETE FROM retained_evals WHERE game_id = ?1",
            [id.as_str()],
        )?;
        let mut retained = 0;
        for (profile_id, mut evals) in by_profile {
            evals.positions = deepest_per_position(evals.positions);
            if evals.positions.is_empty() {
                continue;
            }
            retained += evals.positions.len();
            conn.execute(
                "INSERT INTO retained_evals (game_id, profile_id, json) VALUES (?1, ?2, ?3)",
                rusqlite::params![id.as_str(), profile_id, serde_json::to_string(&evals)?],
            )?;
        }
        Ok(retained)
    }

    /// Evaluations kept from before a PGN edit that changed the moves, for every engine profile,
    /// shallowest first (so a consumer that lets the last match win takes the deepest). They are
    /// keyed by FEN, not by ply: positions the edited game reaches, in no particular game order.
    /// Empty once the game has been analysed again (storing evals clears them).
    pub fn get_retained_evals(&self, id: &GameId) -> Result<Vec<PositionEval>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(Vec::new());
        };
        let mut statement = self
            .conn
            .prepare("SELECT json FROM retained_evals WHERE game_id = ?1 ORDER BY profile_id")?;
        let rows = statement.query_map([primary.as_str()], |row| row.get::<_, String>(0))?;
        let mut positions = Vec::new();
        for json in rows {
            let evals: GameEvals = serde_json::from_str(&json?)?;
            positions.extend(evals.positions);
        }
        positions.sort_by_key(|position| position.depth);
        Ok(positions)
    }

    /// Resolve any known id (primary or alternate) to the stored primary id.
    ///
    /// Also bridges pre-separation bare `chesscom:<number>` ids and typed `chesscom:daily-<number>`
    /// / `chesscom:live-<number>` ids so existing links, archives and older browser extensions keep
    /// resolving without conflating a live game with a daily game of the same number.
    pub fn resolve_id(&self, any_id: &str) -> Result<Option<GameId>> {
        if let Some(primary) = self.resolve_id_direct(any_id)? {
            return Ok(Some(primary));
        }
        let Some((kind, number)) = chesscom_typed_id(any_id) else {
            return Ok(None);
        };
        match kind {
            Some(ChessComGameKind::Daily) => {
                let bare = format!("chesscom:{number}");
                if let Some(primary) = self.resolve_id_direct(&bare)?
                    && self.chesscom_kind_of_primary(&primary)? == Some(ChessComGameKind::Daily)
                {
                    return Ok(Some(primary));
                }
                Ok(None)
            }
            Some(ChessComGameKind::Live) => {
                let bare = format!("chesscom:{number}");
                if let Some(primary) = self.resolve_id_direct(&bare)?
                    && self.chesscom_kind_of_primary(&primary)? != Some(ChessComGameKind::Daily)
                {
                    return Ok(Some(primary));
                }
                Ok(None)
            }
            None => {
                for typed in [
                    format!("chesscom:live-{number}"),
                    format!("chesscom:daily-{number}"),
                ] {
                    if let Some(primary) = self.resolve_id_direct(&typed)? {
                        return Ok(Some(primary));
                    }
                }
                Ok(None)
            }
        }
    }

    fn primary_exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM games WHERE id = ?1")?
            .query_row([id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    fn resolve_id_direct(&self, any_id: &str) -> Result<Option<GameId>> {
        if let Some(id) = self
            .conn
            .prepare_cached("SELECT id FROM games WHERE id = ?1")?
            .query_row([any_id], |row| row.get::<_, String>(0))
            .optional()?
        {
            return Ok(Some(GameId(id)));
        }
        let alt: Option<String> = self
            .conn
            .prepare_cached("SELECT game_id FROM game_alt_ids WHERE alt_id = ?1")?
            .query_row([any_id], |row| row.get(0))
            .optional()?;
        Ok(alt.map(GameId))
    }

    fn chesscom_kind_of_primary(&self, primary: &GameId) -> Result<Option<ChessComGameKind>> {
        if let Some((Some(kind), _)) = chesscom_typed_id(primary.as_str()) {
            return Ok(Some(kind));
        }
        let row: Option<(Option<String>, Option<String>, Option<i64>)> = self
            .conn
            .prepare_cached("SELECT url, speed, daily_seconds FROM games WHERE id = ?1")?
            .query_row([primary.as_str()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        let Some((url, speed, daily_seconds)) = row else {
            return Ok(None);
        };
        Ok(chesscom_kind_from_fields(
            url.as_deref(),
            speed.as_deref(),
            daily_seconds,
        ))
    }

    fn is_other_chesscom_kind(
        &self,
        incoming_kind: Option<ChessComGameKind>,
        candidate: &GameId,
    ) -> Result<bool> {
        let Some(incoming_kind) = incoming_kind else {
            return Ok(false);
        };
        Ok(self
            .chesscom_kind_of_primary(candidate)?
            .is_some_and(|stored_kind| stored_kind != incoming_kind))
    }

    pub fn list_games(&self, query: &GameQuery) -> Result<Vec<GameSummary>> {
        let mut summaries = Vec::new();
        self.for_each_listed(query, "", |row| {
            summaries.push(read_summary(row)?);
            Ok(())
        })?;
        Ok(summaries)
    }

    /// [`Archive::list_games`] with each game's [`GameRevision`], read in the same query, so a
    /// cache of per-game derived facts can tell which games changed without loading them.
    pub fn list_games_with_revisions(
        &self,
        query: &GameQuery,
    ) -> Result<Vec<(GameSummary, GameRevision)>> {
        let mut listed = Vec::new();
        self.for_each_listed(query, ", g.revision, an.revision", |row| {
            let revision = GameRevision {
                game: row.get(25)?,
                analysis: row.get(26)?,
            };
            listed.push((read_summary(row)?, revision));
            Ok(())
        })?;
        Ok(listed)
    }

    fn list_query_sql(&self, query: &GameQuery, revisions: &str) -> Result<(String, Vec<Value>)> {
        let sort = query.sort.unwrap_or(GameSort::NewestFirst);
        let order = order_clause(sort);
        // A read-only connection cannot create the summary indexes, and SQLite refuses a hint that
        // names a missing one. The same query then reads the rows themselves.
        let hint = |index: &str| -> Result<String> {
            Ok(if index_exists(&self.conn, index)? {
                format!("INDEXED BY {index}")
            } else {
                String::new()
            })
        };
        let origin_index = hint("idx_games_origin")?;
        let summary_index = hint("idx_analyses_summary")?;
        // For paged queries whose sort does not read `analyses`, select the page's rowids first
        // from `games` (using the compact covering index in sort order when possible) before
        // fetching full rows and joining `analyses`/`review_progress`/`origin`. Full-view loads
        // (`limit: None` or huge limits like `loadView`) stay on the direct query to avoid
        // materializing and sorting every row twice.
        let use_page_cte =
            sort != GameSort::AccuracyFirst && query.limit.is_some_and(|n| n <= 10_000);
        let (sql, mut params) = if use_page_cte {
            let (filter, params) = filter_clause_inner(query, false);
            let review_join = if query.review_status.is_some() {
                "LEFT JOIN review_progress rp ON rp.game_id = g.id"
            } else {
                ""
            };
            let sql = format!(
                "WITH page AS MATERIALIZED (
                     SELECT g.rowid AS rid
                     FROM games g
                     {review_join}
                     WHERE {filter}
                     ORDER BY {order}
                     LIMIT ? OFFSET ?
                 )
                 SELECT {SUMMARY_COLUMNS},
                        (SELECT {ORIGIN_SQL} FROM games og {origin_index}
                         WHERE og.id = g.id AND {ORIGIN_SQL} IS NOT NULL),
                        {ACCURACY_SQL}, {OWNER_SIDE_SQL}, rp.status, rp.examined_plies, rp.key_moments_total,
                        an.depth{revisions}
                 FROM page
                 JOIN games g ON g.rowid = page.rid
                 LEFT JOIN analyses an {summary_index} ON an.game_id = g.id AND an.profile_id = (
                     SELECT a2.profile_id FROM analyses a2
                     WHERE a2.game_id = g.id
                     ORDER BY {BEST_ANALYSIS_ORDER_A2}
                     LIMIT 1
                 )
                 LEFT JOIN review_progress rp ON rp.game_id = g.id
                 ORDER BY {order}"
            );
            (sql, params)
        } else {
            let (filter, params) = filter_clause(query);
            let sql = format!(
                "SELECT {SUMMARY_COLUMNS},
                        (SELECT {ORIGIN_SQL} FROM games og {origin_index}
                         WHERE og.id = g.id AND {ORIGIN_SQL} IS NOT NULL),
                        {ACCURACY_SQL}, {OWNER_SIDE_SQL}, rp.status, rp.examined_plies, rp.key_moments_total,
                        an.depth{revisions}
                 FROM games g
                 LEFT JOIN analyses an {summary_index} ON an.game_id = g.id AND an.profile_id = (
                     SELECT a2.profile_id FROM analyses a2
                     WHERE a2.game_id = g.id
                     ORDER BY {BEST_ANALYSIS_ORDER_A2}
                     LIMIT 1
                 )
                 LEFT JOIN review_progress rp ON rp.game_id = g.id
                 WHERE {filter}
                 ORDER BY {order}
                 LIMIT ? OFFSET ?"
            );
            (sql, params)
        };

        params.push(Value::Integer(query.limit.map(i64::from).unwrap_or(-1)));
        params.push(Value::Integer(i64::from(query.offset.unwrap_or(0))));
        Ok((sql, params))
    }

    /// `revisions` is the extra columns to select: they sit behind each row's JSON, so a list that
    /// does not need them must not pay for walking past it.
    fn for_each_listed(
        &self,
        query: &GameQuery,
        revisions: &str,
        mut each: impl FnMut(&rusqlite::Row<'_>) -> Result<()>,
    ) -> Result<()> {
        let (sql, params) = self.list_query_sql(query, revisions)?;
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(params.iter()))?;
        while let Some(row) = rows.next()? {
            each(row)?;
        }
        Ok(())
    }

    /// Games whose stored record contains `placement` (the first field of a FEN), newest first.
    ///
    /// A cheap first pass for position lookups: every game that reaches the board is included, but
    /// the text may also come from elsewhere in the record, and side to move, castling and en
    /// passant are not compared, so the caller still has to match the positions. Every importer
    /// stores FENs in canonical form; pass the placement of a normalised FEN.
    pub fn games_containing_placement(&self, placement: &str) -> Result<Vec<GameId>> {
        let order = order_clause(GameSort::NewestFirst);
        let mut statement = self.conn.prepare(&format!(
            "SELECT g.id FROM games g WHERE instr(g.game_json, ?1) > 0 ORDER BY {order}"
        ))?;
        let ids = statement.query_map([placement], |row| Ok(GameId(row.get(0)?)))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    fn count_query_sql(&self, query: &GameQuery) -> (String, Vec<Value>) {
        // Fast path for the default unfiltered Library view (only excluding one tag, e.g. practice):
        // subtract the small tagged set from the total count instead of probing `tags` for every game.
        if let Some(tag) = only_excluded_tag(query) {
            return (
                "SELECT (SELECT COUNT(*) FROM games) - (
                     SELECT COUNT(DISTINCT t.game_id)
                     FROM tags t
                     JOIN games g ON g.id = t.game_id
                     WHERE lower(t.tag) = lower(?1)
                 )"
                .to_string(),
                vec![Value::Text(tag.to_string())],
            );
        }
        let (filter, values) = filter_clause_inner(query, false);
        let review_join = if query.review_status.is_some() {
            "LEFT JOIN review_progress rp ON rp.game_id = g.id"
        } else {
            ""
        };
        (
            format!("SELECT COUNT(*) FROM games g {review_join} WHERE {filter}"),
            values,
        )
    }

    pub fn count_games(&self, query: &GameQuery) -> Result<u64> {
        let (sql, values) = self.count_query_sql(query);
        let count: i64 = self
            .conn
            .query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(count.max(0) as u64)
    }

    pub fn set_favourite(&self, id: &GameId, favourite: bool) -> Result<()> {
        // The read-modify-write of the whole row runs in one IMMEDIATE transaction, so a
        // concurrent upsert in another connection cannot be overwritten by a stale copy.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_favourite(&tx, id, favourite)?;
        tx.commit()?;
        Ok(())
    }

    /// Set the same favourite state for the whole selection in one transaction.
    pub fn set_favourites(&self, ids: &[GameId], favourite: bool) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for id in ids {
            self.write_favourite(&tx, id, favourite)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove games, retaining just their ids to prevent automatic re-import. This deletes
    /// tags, evaluations, analyses, the original PGN, the review progress, the saved review
    /// positions, the decision-journal entries and the training results. Any id a game is known under is accepted; ids
    /// that match no game are skipped. Returns how many were deleted.
    pub fn delete_games(&self, ids: &[GameId]) -> Result<usize> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut deleted = 0;
        for id in ids {
            let Some(primary) = self.resolve_id(id.as_str())? else {
                continue;
            };
            // A legacy daily game stored as bare `chesscom:<n>` records its typed daily id so
            // deleting it does not block automatic import of a live game with the same number.
            let deleted_primary = match chesscom_typed_id(primary.as_str()) {
                Some((None, number))
                    if self.chesscom_kind_of_primary(&primary)?
                        == Some(ChessComGameKind::Daily) =>
                {
                    format!("chesscom:daily-{number}")
                }
                _ => primary.0.clone(),
            };
            tx.execute(
                "INSERT OR IGNORE INTO deleted_game_ids (id, game_id)
                 SELECT ?1, ?2
                 UNION ALL
                 SELECT alt_id, game_id FROM game_alt_ids
                 WHERE game_id = ?2 AND (?1 = ?2 OR alt_id != ?2)",
                rusqlite::params![deleted_primary, primary.as_str()],
            )?;
            tx.execute(
                "DELETE FROM review_progress WHERE game_id = ?1",
                [primary.as_str()],
            )?;
            // Bookmarks and journal entries have no foreign key (a bookmark survives a re-import)
            // and keep the game id as it was given, so match the alternate ids too. This has to
            // run before the game row is deleted, which deletes its `game_alt_ids` rows as well.
            for table in ["review_bookmarks", "decision_journal"] {
                tx.execute(
                    &format!(
                        "DELETE FROM {table} WHERE game_id = ?1
                            OR game_id IN (SELECT alt_id FROM game_alt_ids WHERE game_id = ?1)"
                    ),
                    [primary.as_str()],
                )?;
            }
            training::delete_for_game(&tx, primary.as_str())?;
            deleted += tx.execute("DELETE FROM games WHERE id = ?1", [primary.as_str()])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// The favourite write itself; the caller holds the transaction.
    fn write_favourite(&self, conn: &Connection, id: &GameId, favourite: bool) -> Result<()> {
        let mut game = self.stored_game(id)?;
        if game.favourite != favourite {
            game.favourite = favourite;
            self.replace_row(conn, &game)?;
        }
        Ok(())
    }

    /// Games whose opening was not classified by `book_version`, unnamed ones included. Answered in
    /// SQL so the check every launch makes does not load the whole library to find nothing to do.
    pub fn games_with_other_opening_book(&self, book_version: &str) -> Result<Vec<GameId>> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM games
             WHERE json_extract(game_json, '$.opening.book_version') IS NOT ?1",
        )?;
        let ids = statement.query_map([book_version], |row| Ok(GameId(row.get(0)?)))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    /// Replace one game's book classification without going through import dedupe. Returns false
    /// when the stored value was already identical, so book-versioned archive refreshes stay lazy.
    pub fn set_opening(&self, id: &GameId, opening: Option<Opening>) -> Result<bool> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut game = self.stored_game(id)?;
        if game.opening == opening {
            return Ok(false);
        }
        game.opening = opening;
        self.replace_row(&tx, &game)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn set_tags(&self, id: &GameId, tags: &[String]) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut game = self.stored_game(id)?;
        game.tags = unique(tags.iter().cloned());
        self.replace_row(&tx, &game)?;
        self.replace_tags(&tx, &game)?;
        tx.commit()?;
        Ok(())
    }

    /// Names available for filtering, using the same case-insensitive comparison as the query.
    pub fn library_tags(&self) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT MIN(tag) AS name FROM tags
             WHERE lower(tag) != 'practice' AND length(trim(tag)) > 0
             GROUP BY lower(tag) ORDER BY lower(name), name",
        )?;
        let tags = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(tags)
    }

    /// Add or remove one tag across a selection while preserving the other stored tags.
    pub fn edit_library_tag(&self, ids: &[GameId], tag: &str, add: bool) -> Result<()> {
        let tag = if add { tag.trim() } else { tag };
        if tag.trim().is_empty() || tag.eq_ignore_ascii_case("practice") {
            return Err(CoreError::Invalid("Enter a non-reserved tag name.".into()));
        }
        if add && (tag.chars().count() > 80 || tag.chars().any(char::is_control)) {
            return Err(CoreError::Invalid(
                "A tag must have at most 80 characters and cannot contain control characters."
                    .into(),
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for id in ids {
            let mut game = self.stored_game(id)?;
            let exists = game
                .tags
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(tag));
            if exists == add {
                continue;
            }
            if add {
                game.tags.push(tag.to_owned());
            } else {
                game.tags
                    .retain(|existing| !existing.eq_ignore_ascii_case(tag));
            }
            self.replace_row(&tx, &game)?;
            self.replace_tags(&tx, &game)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Named Library views in the archive settings. Filtering remains a UI-level preference.
    pub fn library_collections(&self) -> Result<BTreeMap<String, serde_json::Value>> {
        let mut statement = self.conn.prepare(
            "SELECT substr(key, length('library.collection.') + 1), value
             FROM settings WHERE key GLOB 'library.collection.*' ORDER BY key",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut collections = BTreeMap::new();
        for row in rows {
            let (name, filters) = row?;
            collections.insert(name, serde_json::from_str(&filters)?);
        }
        Ok(collections)
    }

    /// Save a collection, or remove it when filters are absent.
    pub fn save_library_collection(
        &self,
        name: &str,
        filters: Option<&serde_json::Value>,
    ) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(CoreError::Invalid(
                "Enter a collection name of 1–80 characters.".into(),
            ));
        }
        let key = format!("library.collection.{name}");
        if let Some(filters) = filters {
            if !filters.is_object() {
                return Err(CoreError::Invalid(
                    "Expected a Library filter object.".into(),
                ));
            }
            self.set_setting(&key, filters)?;
        } else {
            self.conn
                .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        }
        Ok(())
    }

    /// Store raw engine output. One row per (game, profile id); a deeper result replaces a
    /// shallower one for the same profile.
    pub fn put_evals(&self, evals: &GameEvals) -> Result<()> {
        // IMMEDIATE: this reads before it writes (see `upsert_game`).
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_evals(&tx, evals)?;
        tx.commit()?;
        Ok(())
    }

    /// The write of [`Archive::put_evals`]; the caller holds the transaction.
    fn write_evals(&self, conn: &Connection, evals: &GameEvals) -> Result<()> {
        let primary = self
            .resolve_id(evals.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(evals.game_id.0.clone()))?;
        let mut stored = evals.clone();
        stored.game_id = primary.clone();
        // Earlier versions stored depth 0 for every game that ends in mate or stalemate.
        let zero: Option<String> = conn
            .prepare_cached(
                "SELECT json FROM evals WHERE game_id = ?1 AND profile_id = ?2 AND depth = 0",
            )?
            .query_row(
                rusqlite::params![primary.as_str(), stored.profile.id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(json) = zero {
            conn.execute(
                "UPDATE evals SET depth = ?3 WHERE game_id = ?1 AND profile_id = ?2",
                rusqlite::params![primary.as_str(), stored.profile.id, depth_of_json(&json)],
            )?;
        }
        let json = serde_json::to_string(&stored)?;
        conn.execute(
            "INSERT INTO evals (game_id, profile_id, depth, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(game_id, profile_id) DO UPDATE SET
                 json = excluded.json,
                 depth = excluded.depth
             WHERE excluded.depth >= evals.depth",
            rusqlite::params![
                primary.as_str(),
                stored.profile.id,
                evals_depth(&stored.positions),
                json
            ],
        )?;
        // Full evals for the current moves supersede anything kept from before an edit.
        conn.execute(
            "DELETE FROM retained_evals WHERE game_id = ?1",
            [primary.as_str()],
        )?;
        Ok(())
    }

    /// Deepest stored evals for a game, optionally for one profile id.
    pub fn get_evals(&self, id: &GameId, profile_id: Option<&str>) -> Result<Option<GameEvals>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let json: Option<String> = match profile_id {
            Some(profile) => self
                .conn
                .prepare_cached(
                    "SELECT json FROM evals WHERE game_id = ?1 AND profile_id = ?2
                     ORDER BY depth DESC LIMIT 1",
                )?
                .query_row(rusqlite::params![primary.as_str(), profile], |row| {
                    row.get(0)
                })
                .optional()?,
            None => {
                let mut rows: Vec<(u16, String)> = self
                    .conn
                    .prepare_cached(
                        "SELECT depth, json FROM evals WHERE game_id = ?1 ORDER BY depth DESC",
                    )?
                    .query_map([primary.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                if rows.len() > 1 {
                    // A depth of 0 may only mean that the game ends in mate (see `write_evals`).
                    for (depth, json) in rows.iter_mut().filter(|(depth, _)| *depth == 0) {
                        *depth = depth_of_json(json);
                    }
                    rows.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
                }
                rows.into_iter().next().map(|(_, json)| json)
            }
        };
        match json {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Store a graded analysis (replaces the previous one for the same game + profile id).
    pub fn put_analysis(&self, analysis: &GameAnalysis) -> Result<()> {
        let primary = self
            .resolve_id(analysis.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(analysis.game_id.0.clone()))?;
        let mut stored = analysis.clone();
        stored.game_id = primary.clone();
        let json = serde_json::to_string(&stored)?;
        let status = enum_text(&stored.status)?;
        self.conn.execute(
            "INSERT INTO analyses (game_id, profile_id, status, depth, created_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(game_id, profile_id) DO UPDATE SET
                 status = excluded.status,
                 depth = excluded.depth,
                 created_at = excluded.created_at,
                 json = excluded.json",
            rusqlite::params![
                primary.as_str(),
                stored.profile.id,
                status,
                stored.depth,
                stored.created_at,
                json
            ],
        )?;
        Ok(())
    }

    /// Store raw evals and the graded analysis together in one transaction.
    pub fn put_evals_and_analysis(&self, evals: &GameEvals, analysis: &GameAnalysis) -> Result<()> {
        // IMMEDIATE: the id lookups read before the writes (see `upsert_game`).
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        self.write_evals(&tx, evals)?;
        let analysis_primary = self
            .resolve_id(analysis.game_id.as_str())?
            .ok_or_else(|| CoreError::NotFound(analysis.game_id.0.clone()))?;

        let mut stored_analysis = analysis.clone();
        stored_analysis.game_id = analysis_primary.clone();
        let analysis_json = serde_json::to_string(&stored_analysis)?;
        let status = enum_text(&stored_analysis.status)?;
        tx.execute(
            "INSERT INTO analyses (game_id, profile_id, status, depth, created_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(game_id, profile_id) DO UPDATE SET
                 status = excluded.status,
                 depth = excluded.depth,
                 created_at = excluded.created_at,
                 json = excluded.json",
            rusqlite::params![
                analysis_primary.as_str(),
                stored_analysis.profile.id,
                status,
                stored_analysis.depth,
                stored_analysis.created_at,
                analysis_json
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Store results from a job that may have overlapped a PGN edit or sync.
    /// Returns false if the job used stale inputs. Position evaluations can still be reused.
    pub fn put_game_analysis(
        &self,
        game: &Game,
        evals: &GameEvals,
        analysis: Option<&GameAnalysis>,
    ) -> Result<bool> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let stored = self.stored_game(&game.id)?;
        if !stored.analysis_inputs_match(game) && self.original_pgn(&stored.id)?.is_some() {
            return Ok(false);
        }
        // Whatever the provenance, results for a different sequence of positions (an import that
        // completed a truncated copy while the job ran) describe another game. Clocks
        // merged in meanwhile are tolerated here: a pushed copy routinely lacks them.
        if !PositionEdit::between(&stored, game).unchanged {
            return Ok(false);
        }
        self.write_evals(&tx, evals)?;
        if let Some(analysis) = analysis {
            // Sync can supply ratings while the engine runs. Keep the search, but
            // the grade must be recomputed with the current rating curves.
            if stored.white.rating != game.white.rating || stored.black.rating != game.black.rating
            {
                tx.commit()?;
                return Ok(false);
            }
            self.put_analysis(analysis)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Best stored analysis: the deepest Complete one, else the deepest Partial one.
    pub fn get_analysis(
        &self,
        id: &GameId,
        profile_id: Option<&str>,
    ) -> Result<Option<GameAnalysis>> {
        let Some(primary) = self.resolve_id(id.as_str())? else {
            return Ok(None);
        };
        let json: Option<String> = match profile_id {
            Some(profile) => self
                .conn
                .prepare_cached(
                    "SELECT json FROM analyses WHERE game_id = ?1 AND profile_id = ?2 LIMIT 1",
                )?
                .query_row(rusqlite::params![primary.as_str(), profile], |row| {
                    row.get(0)
                })
                .optional()?,
            None => self
                .conn
                .prepare_cached(&format!(
                    "SELECT json FROM analyses WHERE game_id = ?1
                         ORDER BY {BEST_ANALYSIS_ORDER} LIMIT 1"
                ))?
                .query_row([primary.as_str()], |row| row.get(0))
                .optional()?,
        };
        match json {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Games whose best stored analysis (the row [`Self::get_analysis`] and Insights read) was
    /// graded under a `rules_version` other than `current_rules_version`, newest games first.
    pub fn list_stale_analyses(
        &self,
        current_rules_version: &str,
    ) -> Result<Vec<StaleAnalysisRow>> {
        let sql = format!(
            "SELECT an.game_id, an.profile_id,
                    {RULES_VERSION_SQL} AS rules_version,
                    EXISTS(
                        SELECT 1 FROM evals e
                        WHERE e.game_id = an.game_id AND e.profile_id = an.profile_id
                    ) AS has_evals
             FROM analyses an
             JOIN games g ON g.id = an.game_id
             WHERE an.profile_id = (
                 SELECT a2.profile_id FROM analyses a2
                 WHERE a2.game_id = an.game_id
                 ORDER BY {BEST_ANALYSIS_ORDER_A2}
                 LIMIT 1
             )
             AND {RULES_VERSION_SQL} != ?1
             ORDER BY COALESCE(g.started_at, g.imported_at) DESC, an.game_id ASC"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([current_rules_version], |row| {
            Ok(StaleAnalysisRow {
                game_id: GameId(row.get(0)?),
                profile_id: row.get(1)?,
                rules_version: row.get(2)?,
                has_evals: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_accounts(&self) -> Result<Vec<LinkedAccount>> {
        let mut statement = self.conn.prepare(
            "SELECT platform, username, synced_until, last_sync_at, enabled, is_owner
             FROM accounts ORDER BY platform, username",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut accounts = Vec::new();
        for row in rows {
            let (platform, username, synced_until, last_sync_at, enabled, is_owner) = row?;
            accounts.push(LinkedAccount {
                platform: enum_from_text(&platform)?,
                username,
                synced_until,
                last_sync_at,
                enabled: enabled != 0,
                is_owner: is_owner != 0,
            });
        }
        Ok(accounts)
    }

    pub fn upsert_account(&self, account: &LinkedAccount) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts (platform, username, synced_until, last_sync_at, enabled, is_owner)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(platform, username COLLATE NOCASE) DO UPDATE SET
                 synced_until = COALESCE(excluded.synced_until, accounts.synced_until),
                 last_sync_at = COALESCE(excluded.last_sync_at, accounts.last_sync_at),
                 enabled = excluded.enabled",
            rusqlite::params![
                enum_text(&account.platform)?,
                account.username,
                account.synced_until,
                account.last_sync_at,
                i64::from(account.enabled),
                i64::from(account.is_owner)
            ],
        )?;
        Ok(())
    }

    /// Legacy accounts have no provider checkpoint and receive a one-time full scan.
    pub fn account_sync_checkpoint(
        &self,
        account: &LinkedAccount,
    ) -> Result<Option<AccountSyncCheckpoint>> {
        let checkpoint: Option<String> = self
            .conn
            .query_row(
                "SELECT sync_checkpoint FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
                rusqlite::params![enum_text(&account.platform)?, account.username],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        checkpoint
            .map(|json| serde_json::from_str(&json).map_err(Into::into))
            .transpose()
    }

    /// Keep a concurrent sync's checkpoint if it has already committed from the same base.
    /// A sync of an existing account also leaves account edits and removals intact.
    pub fn save_account_sync(
        &self,
        account: &LinkedAccount,
        existing: bool,
        previous: Option<&AccountSyncCheckpoint>,
        checkpoint: &AccountSyncCheckpoint,
    ) -> Result<()> {
        let platform = enum_text(&account.platform)?;
        let checkpoint = serde_json::to_string(checkpoint)?;
        if existing {
            let previous = previous.map(serde_json::to_string).transpose()?;
            self.conn.execute(
                "UPDATE accounts SET
                     synced_until = COALESCE(MAX(synced_until, ?3), synced_until, ?3),
                     last_sync_at = ?4,
                     sync_checkpoint = ?5
                 WHERE platform = ?1 AND username = ?2 COLLATE NOCASE AND sync_checkpoint IS ?6",
                rusqlite::params![
                    platform,
                    account.username,
                    account.synced_until,
                    account.last_sync_at,
                    checkpoint,
                    previous,
                ],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO accounts
                     (platform, username, synced_until, last_sync_at, enabled, is_owner, sync_checkpoint)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (
                     SELECT 1 FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE
                 )",
                rusqlite::params![
                    platform, account.username, account.synced_until, account.last_sync_at,
                    i64::from(account.enabled), i64::from(account.is_owner), checkpoint,
                ],
            )?;
        }
        Ok(())
    }

    pub fn set_account_owner(
        &self,
        platform: Platform,
        username: &str,
        is_owner: bool,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE accounts SET is_owner = ?3
             WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
            rusqlite::params![enum_text(&platform)?, username, i64::from(is_owner)],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("{platform:?}:{username}")));
        }
        Ok(())
    }

    pub fn remove_account(&self, platform: Platform, username: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
            rusqlite::params![enum_text(&platform)?, username],
        )?;
        Ok(())
    }

    /// Read a backend-specific cached evaluation answer for one position. The JSON shape belongs
    /// to the backend (a cloud hit/miss includes its fetch time); the archive only keys it by FEN.
    pub fn get_cached_position(&self, fen: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM position_cache WHERE fen = ?1",
                [fen],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|json| serde_json::from_str(&json).map_err(Into::into))
            .transpose()
    }

    /// Insert or replace the cached evaluation answer for one position.
    pub fn put_cached_position(&self, fen: &str, value: &serde_json::Value) -> Result<()> {
        let raw = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO position_cache (fen, json) VALUES (?1, ?2)
             ON CONFLICT(fen) DO UPDATE SET json = excluded.json",
            rusqlite::params![fen, raw],
        )?;
        Ok(())
    }

    /// Read many cached position answers in chunked queries rather than one query per FEN.
    pub fn get_cached_positions(
        &self,
        keys: &[String],
    ) -> Result<HashMap<String, serde_json::Value>> {
        let mut out = HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        const CHUNK: usize = 500;
        for chunk in keys.chunks(CHUNK) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("SELECT fen, json FROM position_cache WHERE fen IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params_from_iter(chunk.iter().map(String::as_str)), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
            for row in rows {
                let (key, raw) = row?;
                if let Ok(value) = serde_json::from_str(&raw) {
                    out.insert(key, value);
                }
            }
        }
        Ok(out)
    }

    /// Insert or replace many cached position answers in one transaction.
    pub fn put_cached_positions(&self, entries: &[(String, serde_json::Value)]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO position_cache (fen, json) VALUES (?1, ?2)
                 ON CONFLICT(fen) DO UPDATE SET json = excluded.json",
            )?;
            for (key, value) in entries {
                let raw = serde_json::to_string(value)?;
                stmt.execute(rusqlite::params![key, raw])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Settings are a flat key -> JSON value store (UI preferences, class labels, engine choice).
    pub fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        match raw {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    pub fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.set_settings(&[(key, value.clone())])
    }

    /// Commit a group of settings as one change, including when multiple clients share the archive.
    pub fn set_settings(&self, settings: &[(&str, serde_json::Value)]) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;
            for (key, value) in settings {
                upsert.execute(rusqlite::params![*key, serde_json::to_string(value)?])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Free-board studies, most recently edited first.
    pub fn analysis_studies(&self) -> Result<Vec<AnalysisStudy>> {
        let mut stmt = self
            .conn
            .prepare("SELECT study FROM analysis_studies ORDER BY updated_at DESC, id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn save_analysis_study(&self, study: &AnalysisStudy, now_ms: i64) -> Result<()> {
        if study.id.is_empty() || study.name.trim().is_empty() {
            return Err(CoreError::Invalid("study ID and name are required".into()));
        }
        if study.tree.selected > study.tree.moves.len()
            || study
                .tree
                .moves
                .iter()
                .enumerate()
                .any(|(i, node)| node.parent > i)
        {
            return Err(CoreError::Invalid("invalid study move tree".into()));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO analysis_studies (id, study, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET study = excluded.study, updated_at = excluded.updated_at",
            rusqlite::params![study.id, serde_json::to_string(study)?, now_ms],
        )?;
        provenance::record_study(&tx, study)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_analysis_study(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM analysis_studies WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every saved review position, in the order the user keeps them (newest first).
    pub fn review_bookmarks(&self) -> Result<Vec<ReviewBookmark>> {
        let mut statement = self.conn.prepare(
            "SELECT game_id, ply, position, game, note, branches FROM review_bookmarks
             ORDER BY sort_order, game_id, ply",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (game_id, ply, position, game, note, branches) = row?;
            let branches = match branches {
                Some(raw) => Some(serde_json::from_str(&raw)?),
                None => None,
            };
            out.push(ReviewBookmark {
                game_id,
                ply: ply.max(0) as u32,
                position,
                game,
                note,
                branches,
            });
        }
        Ok(out)
    }

    /// Replace the saved review positions with `items`, in one transaction. The UI edits the list
    /// as a whole, so the archive stores exactly what it was given; a later duplicate of the same
    /// game and ply wins over an earlier one.
    pub fn replace_review_bookmarks(&self, items: &[ReviewBookmark], now_ms: i64) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM review_bookmarks", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO review_bookmarks
                    (game_id, ply, sort_order, position, game, note, branches, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(game_id, ply) DO UPDATE SET
                    sort_order = excluded.sort_order, position = excluded.position,
                    game = excluded.game, note = excluded.note, branches = excluded.branches,
                    updated_at = excluded.updated_at",
            )?;
            for (order, item) in items.iter().enumerate() {
                let branches = match &item.branches {
                    Some(value) if !value.is_null() => Some(serde_json::to_string(value)?),
                    _ => None,
                };
                insert.execute(rusqlite::params![
                    item.game_id,
                    i64::from(item.ply),
                    order as i64,
                    item.position,
                    item.game,
                    item.note,
                    branches,
                    now_ms,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Return the persisted review session progress for one game, if any.
    pub fn get_review_progress(&self, game_id: &str) -> Result<Option<ReviewProgress>> {
        let row = self
            .conn
            .query_row(
                "SELECT game_id, status, key_moments_total, examined_plies, examined_variations,
                        examined_explanations, last_ply, updated_at
                 FROM review_progress
                 WHERE game_id = ?1",
                [game_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some(r) => Ok(Some(parse_review_progress(r)?)),
            None => Ok(None),
        }
    }

    /// Return all persisted review sessions, newest first.
    pub fn list_review_progress(&self) -> Result<Vec<ReviewProgress>> {
        let mut statement = self.conn.prepare(
            "SELECT game_id, status, key_moments_total, examined_plies, examined_variations,
                    examined_explanations, last_ply, updated_at
             FROM review_progress
             ORDER BY updated_at DESC, game_id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(parse_review_progress(row?)?);
        }
        Ok(out)
    }

    /// Persist or update one game's review session progress.
    pub fn save_review_progress(&self, progress: &ReviewProgress, now_ms: i64) -> Result<()> {
        let status = enum_text(&progress.status)?;
        let examined_plies = serde_json::to_string(&progress.examined_plies)?;
        let examined_variations = serde_json::to_string(&progress.examined_variations)?;
        let examined_explanations = serde_json::to_string(&progress.examined_explanations)?;
        let updated_at = if progress.updated_at > 0 {
            progress.updated_at
        } else {
            now_ms
        };
        self.conn.execute(
            "INSERT INTO review_progress
                (game_id, status, key_moments_total, examined_plies, examined_variations,
                 examined_explanations, last_ply, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(game_id) DO UPDATE SET
                status = excluded.status,
                key_moments_total = excluded.key_moments_total,
                examined_plies = excluded.examined_plies,
                examined_variations = excluded.examined_variations,
                examined_explanations = excluded.examined_explanations,
                last_ply = excluded.last_ply,
                updated_at = excluded.updated_at",
            rusqlite::params![
                progress.game_id,
                status,
                i64::from(progress.key_moments_total),
                examined_plies,
                examined_variations,
                examined_explanations,
                progress.last_ply.map(i64::from),
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// Delete persisted review progress for one game (resets it to unreviewed).
    pub fn delete_review_progress(&self, game_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM review_progress WHERE game_id = ?1", [game_id])?;
        Ok(())
    }

    /// Return persisted decision-journal entries (optionally filtered to one game), newest first.
    pub fn list_decision_entries(&self, game_id: Option<&str>) -> Result<Vec<DecisionEntry>> {
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<DecisionEntry> {
            let tags_raw: String = row.get(10)?;
            let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
            let matched_best: Option<i64> = row.get(20)?;
            let eval_accurate: Option<i64> = row.get(21)?;
            let missed_defense: i64 = row.get(22)?;
            Ok(DecisionEntry {
                id: row.get(0)?,
                game_id: row.get(1)?,
                ply: row.get::<_, i64>(2)?.max(0) as u32,
                fen: row.get(3)?,
                color: row.get(4)?,
                user_eval: row.get(5)?,
                candidate_uci: row.get(6)?,
                candidate_san: row.get(7)?,
                confidence: row.get::<_, i64>(8)?.clamp(1, 5) as u8,
                reasoning: row.get(9)?,
                tags,
                revealed_at: row.get(11)?,
                engine_best_uci: row.get(12)?,
                engine_best_san: row.get(13)?,
                engine_eval_cp: row.get::<_, Option<i64>>(14)?.map(|v| v as i32),
                engine_eval_label: row.get(15)?,
                played_uci: row.get(16)?,
                played_san: row.get(17)?,
                played_class: row.get(18)?,
                coach_summary: row.get(19)?,
                matched_best: matched_best.map(|v| v != 0),
                eval_accurate: eval_accurate.map(|v| v != 0),
                missed_defense: missed_defense != 0,
                created_at: row.get(23)?,
                updated_at: row.get(24)?,
            })
        };

        let mut out = Vec::new();
        if let Some(gid) = game_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                        confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                        engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                        coach_summary, matched_best, eval_accurate, missed_defense, created_at,
                        updated_at
                 FROM decision_journal
                 WHERE game_id = ?1
                 ORDER BY ply ASC, created_at DESC",
            )?;
            let rows = stmt.query_map([gid], map_row)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                        confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                        engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                        coach_summary, matched_best, eval_accurate, missed_defense, created_at,
                        updated_at
                 FROM decision_journal
                 ORDER BY created_at DESC, id ASC",
            )?;
            let rows = stmt.query_map([], map_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    /// Persist or update a decision-journal entry.
    pub fn save_decision_entry(&self, entry: &DecisionEntry, now_ms: i64) -> Result<()> {
        let tags = serde_json::to_string(&entry.tags)?;
        let created_at = if entry.created_at > 0 {
            entry.created_at
        } else {
            now_ms
        };
        let updated_at = if entry.updated_at > 0 {
            entry.updated_at
        } else {
            now_ms
        };
        self.conn.execute(
            "INSERT INTO decision_journal (
                id, game_id, ply, fen, color, user_eval, candidate_uci, candidate_san,
                confidence, reasoning, tags, revealed_at, engine_best_uci, engine_best_san,
                engine_eval_cp, engine_eval_label, played_uci, played_san, played_class,
                coach_summary, matched_best, eval_accurate, missed_defense, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19,
                ?20, ?21, ?22, ?23, ?24, ?25
             )
             ON CONFLICT(id) DO UPDATE SET
                game_id = excluded.game_id,
                ply = excluded.ply,
                fen = excluded.fen,
                color = excluded.color,
                user_eval = excluded.user_eval,
                candidate_uci = excluded.candidate_uci,
                candidate_san = excluded.candidate_san,
                confidence = excluded.confidence,
                reasoning = excluded.reasoning,
                tags = excluded.tags,
                revealed_at = excluded.revealed_at,
                engine_best_uci = excluded.engine_best_uci,
                engine_best_san = excluded.engine_best_san,
                engine_eval_cp = excluded.engine_eval_cp,
                engine_eval_label = excluded.engine_eval_label,
                played_uci = excluded.played_uci,
                played_san = excluded.played_san,
                played_class = excluded.played_class,
                coach_summary = excluded.coach_summary,
                matched_best = excluded.matched_best,
                eval_accurate = excluded.eval_accurate,
                missed_defense = excluded.missed_defense,
                updated_at = excluded.updated_at",
            rusqlite::params![
                entry.id,
                entry.game_id,
                i64::from(entry.ply),
                entry.fen,
                entry.color,
                entry.user_eval,
                entry.candidate_uci,
                entry.candidate_san,
                i64::from(entry.confidence.clamp(1, 5)),
                entry.reasoning,
                tags,
                entry.revealed_at,
                entry.engine_best_uci,
                entry.engine_best_san,
                entry.engine_eval_cp.map(i64::from),
                entry.engine_eval_label,
                entry.played_uci,
                entry.played_san,
                entry.played_class,
                entry.coach_summary,
                entry.matched_best.map(i64::from),
                entry.eval_accurate.map(i64::from),
                i64::from(entry.missed_defense),
                created_at,
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// Delete one decision-journal entry by id.
    pub fn delete_decision_entry(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM decision_journal WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---- internals -------------------------------------------------------------------------

    fn owner_side_for_game(
        &self,
        game: &Game,
        owner_override: Option<OwnerSide>,
    ) -> Result<OwnerSide> {
        if let Some(side) = owner_override {
            return Ok(side);
        }
        // A practice game is the archive owner's by construction; its stored colour is the
        // authority, not a linked account (the "You" player is not an account name).
        if game.platform == Platform::Practice {
            return Ok(match game.user_color {
                Some(Color::White) => OwnerSide::White,
                Some(Color::Black) => OwnerSide::Black,
                None => OwnerSide::Neither,
            });
        }
        let platform = enum_text(&game.platform)?;
        let white = game.white.name.to_lowercase();
        let black = game.black.name.to_lowercase();
        let mut statement = self.conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM accounts a
                            WHERE a.platform = ?1 AND a.is_owner = 1 AND lower(a.username) = ?2),
                    EXISTS (SELECT 1 FROM accounts a
                            WHERE a.platform = ?1 AND a.is_owner = 1 AND lower(a.username) = ?3)",
        )?;
        let (white, black) = statement
            .query_row(rusqlite::params![platform, white, black], |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?))
            })?;
        Ok(match (white, black) {
            (true, true) => OwnerSide::Both,
            (true, false) => OwnerSide::White,
            (false, true) => OwnerSide::Black,
            (false, false) => OwnerSide::Neither,
        })
    }

    fn stored_game(&self, id: &GameId) -> Result<Game> {
        let primary = self
            .resolve_id(id.as_str())?
            .ok_or_else(|| CoreError::NotFound(id.0.clone()))?;
        self.load_game(&primary)?
            .ok_or_else(|| CoreError::NotFound(primary.0))
    }

    fn load_game(&self, id: &GameId) -> Result<Option<Game>> {
        Ok(self.load_game_with_override(id)?.map(|(game, _)| game))
    }

    fn load_game_with_override(&self, id: &GameId) -> Result<Option<(Game, Option<OwnerSide>)>> {
        let row: Option<(String, Option<String>)> = self
            .conn
            .prepare_cached("SELECT game_json, owner_override FROM games WHERE id = ?1")?
            .query_row([id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        match row {
            Some((json, raw_override)) => {
                let game = serde_json::from_str(&json)?;
                let owner_override = raw_override
                    .as_deref()
                    .and_then(|value| enum_from_text::<OwnerSide>(value).ok());
                Ok(Some((game, owner_override)))
            }
            None => Ok(None),
        }
    }

    /// Primary id the incoming game dedupes to, checking its own id then every alternate in
    /// both directions (`games.id`, `game_alt_ids.alt_id`).
    /// Match the same incoming identities as find_existing. Do not infer extra matches
    /// from undated move sequences shared by distinct games between the same players.
    fn deleted_identity(&self, game: &Game) -> Result<Option<GameId>> {
        let mut lookup = self
            .conn
            .prepare_cached("SELECT game_id FROM deleted_game_ids WHERE id = ?1")?;
        let public = public_id(game.id.as_str());
        let incoming_kind = game_chesscom_kind(game);
        let typed = typed_chesscom_candidate(game.id.as_str(), incoming_kind);
        // A bare `chesscom:<n>` daily incoming (e.g. OpenSkak envelope) checks its typed daily id
        // and content/uuid aliases rather than bare `chesscom:<n>`, so deleting a live game never
        // blocks a daily game with the same number.
        let primary_probe = match (chesscom_typed_id(game.id.as_str()), incoming_kind) {
            (Some((None, _)), Some(ChessComGameKind::Daily)) => None,
            _ => Some(&game.id.0),
        };
        for id in primary_probe
            .into_iter()
            .chain(&typed)
            .chain(&public)
            .chain(&game.alternate_ids)
        {
            if let Some(deleted) = lookup
                .query_row([id], |row| row.get(0).map(GameId))
                .optional()?
                && !is_other_server_game(game, deleted.as_str(), &[])
            {
                return Ok(Some(deleted));
            }
        }
        self.under_longer_link(
            "SELECT game_id FROM deleted_game_ids
             WHERE id > ?1 AND id < ?1 || '{' AND length(id) = 20",
            game,
        )
    }

    /// A game stored under a player's own Lichess link by a version that did not add the public id
    /// to it. `sql` selects among ids that extend the public one by four characters.
    fn under_longer_link(&self, sql: &str, game: &Game) -> Result<Option<GameId>> {
        let id = game.id.as_str();
        if !id
            .strip_prefix("lichess:")
            .is_some_and(|number| number.len() == 8)
        {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached(sql)?
            .query_row([id], |row| row.get(0).map(GameId))
            .optional()?)
    }

    fn find_existing(&self, game: &Game) -> Result<Option<GameId>> {
        // A game stored under its public Lichess id also answers to a player's longer link; a
        // Chess.com game also checks its typed `daily-` / `live-` id when arriving with a bare id.
        let public = public_id(game.id.as_str());
        let incoming_kind = game_chesscom_kind(game);
        let typed = typed_chesscom_candidate(game.id.as_str(), incoming_kind);
        for known in std::iter::once(&game.id.0)
            .chain(&typed)
            .chain(&public)
            .chain(&game.alternate_ids)
        {
            let Some(id) = self.resolve_id(known)? else {
                continue;
            };
            if self.is_other_chesscom_kind(incoming_kind, &id)? {
                continue;
            }
            if id == game.id {
                return Ok(Some(id));
            }
            // Two games with the same players, moves and result share a content id, but a server
            // never gives two ids to one game.
            let aliases = match server_game(id.as_str()) {
                Some(_) => Vec::new(),
                None => self
                    .load_game(&id)?
                    .map(|stored| stored.alternate_ids)
                    .unwrap_or_default(),
            };
            if !is_other_server_game(game, id.as_str(), &aliases) {
                return Ok(Some(id));
            }
        }
        self.under_longer_link(
            "SELECT id FROM games WHERE id > ?1 AND id < ?1 || '{' AND length(id) = 20",
            game,
        )
    }

    fn insert_game(&self, tx: &Transaction<'_>, game: &Game) -> Result<()> {
        self.replace_row(tx, game)?;
        self.replace_tags(tx, game)?;
        self.replace_alternates(tx, game)?;
        Ok(())
    }

    fn replace_row(&self, conn: &Connection, game: &Game) -> Result<()> {
        let json = serde_json::to_string(game)?;
        let periods = serde_json::to_string(&game.time_control.periods)?;
        let sql = format!(
            "INSERT INTO games ({GAME_COLUMNS}) VALUES (
                 :id, :source, :platform, :external_id, :url,
                 :white_name, :white_l, :white_rating, :white_title,
                 :black_name, :black_l, :black_rating, :black_title,
                 :user_color, :result, :termination, :speed, :speed_origin,
                 :time_control_raw, :initial_ms, :increment_ms, :delay_ms, :delay_kind, :periods,
                 :daily_seconds, :rated, :started_at, :initial_fen, :ply_count,
                 :opening_eco, :opening_name, :opening_book_plies,
                 :pgn, :favourite, :imported_at, :updated_at, :game_json)
             ON CONFLICT(id) DO UPDATE SET
                 source = excluded.source,
                 platform = excluded.platform,
                 external_id = excluded.external_id,
                 url = excluded.url,
                 white_name = excluded.white_name,
                 white_l = excluded.white_l,
                 white_rating = excluded.white_rating,
                 white_title = excluded.white_title,
                 black_name = excluded.black_name,
                 black_l = excluded.black_l,
                 black_rating = excluded.black_rating,
                 black_title = excluded.black_title,
                 user_color = excluded.user_color,
                 result = excluded.result,
                 termination = excluded.termination,
                 speed = excluded.speed,
                 speed_origin = excluded.speed_origin,
                 time_control_raw = excluded.time_control_raw,
                 initial_ms = excluded.initial_ms,
                 increment_ms = excluded.increment_ms,
                 delay_ms = excluded.delay_ms,
                 delay_kind = excluded.delay_kind,
                 periods = excluded.periods,
                 daily_seconds = excluded.daily_seconds,
                 rated = excluded.rated,
                 started_at = excluded.started_at,
                 initial_fen = excluded.initial_fen,
                 ply_count = excluded.ply_count,
                 opening_eco = excluded.opening_eco,
                 opening_name = excluded.opening_name,
                 opening_book_plies = excluded.opening_book_plies,
                 pgn = excluded.pgn,
                 favourite = excluded.favourite,
                 imported_at = excluded.imported_at,
                 updated_at = excluded.updated_at,
                 game_json = excluded.game_json"
        );
        conn.prepare_cached(&sql)?.execute(named_params! {
            ":id": game.id.as_str(),
            ":source": enum_text(&game.source)?,
            ":platform": enum_text(&game.platform)?,
            ":external_id": game.external_id,
            ":url": game.url,
            ":white_name": game.white.name,
            ":white_l": game.white.name.to_lowercase(),
            ":white_rating": game.white.rating.map(i64::from),
            ":white_title": game.white.title,
            ":black_name": game.black.name,
            ":black_l": game.black.name.to_lowercase(),
            ":black_rating": game.black.rating.map(i64::from),
            ":black_title": game.black.title,
            ":user_color": game.user_color.map(|color| enum_text(&color)).transpose()?,
            ":result": enum_text(&game.result)?,
            ":termination": game.termination,
            ":speed": game.time_control.speed.map(|speed| enum_text(&speed)).transpose()?,
            ":speed_origin": enum_text(&game.time_control.speed_origin)?,
            ":time_control_raw": game.time_control.raw,
            ":initial_ms": as_i64(game.time_control.initial_ms),
            ":increment_ms": as_i64(game.time_control.increment_ms),
            ":delay_ms": as_i64(game.time_control.delay_ms),
            ":delay_kind": enum_text(&game.time_control.delay_kind)?,
            ":periods": periods,
            ":daily_seconds": game.time_control.daily_seconds_per_move.map(as_i64),
            ":rated": game.rated.map(i64::from),
            ":started_at": game.started_at,
            ":initial_fen": game.initial_fen,
            ":ply_count": i64::from(game.moves.len().min(usize::from(u16::MAX)) as u16),
            ":opening_eco": game.opening.as_ref().and_then(|opening| opening.eco.clone()),
            ":opening_name": game.opening.as_ref().map(|opening| opening.name.clone()),
            ":opening_book_plies": game
                .opening
                .as_ref()
                .and_then(|opening| opening.book_plies)
                .map(i64::from),
            ":pgn": game.pgn,
            ":favourite": i64::from(game.favourite),
            ":imported_at": game.imported_at,
            ":updated_at": game.updated_at,
            ":game_json": json,
        })?;
        provenance::record_if_local_only(conn, game)
    }

    fn replace_tags(&self, conn: &Connection, game: &Game) -> Result<()> {
        conn.prepare_cached("DELETE FROM tags WHERE game_id = ?1")?
            .execute([game.id.as_str()])?;
        let mut statement =
            conn.prepare_cached("INSERT OR IGNORE INTO tags (game_id, tag) VALUES (?1, ?2)")?;
        for tag in &game.tags {
            statement.execute(rusqlite::params![game.id.as_str(), tag])?;
        }
        Ok(())
    }

    fn replace_alternates(&self, conn: &Connection, game: &Game) -> Result<()> {
        conn.prepare_cached("DELETE FROM game_alt_ids WHERE game_id = ?1")?
            .execute([game.id.as_str()])?;
        let mut statement = conn.prepare_cached(
            "INSERT OR IGNORE INTO game_alt_ids (alt_id, game_id) VALUES (?1, ?2)",
        )?;
        for alt in &game.alternate_ids {
            if alt == game.id.as_str() {
                continue;
            }
            statement.execute(rusqlite::params![alt, game.id.as_str()])?;
        }
        Ok(())
    }
}

/// How a PGN edit changed a game's positions, for deciding which evaluations stay valid.
struct PositionEdit {
    /// Same start position and the same moves: every position is unchanged.
    unchanged: bool,
    /// Leading positions (index 0 = start, i = after ply i) identical in both games, or `None`
    /// when the start position changed.
    prefix: Option<usize>,
    /// Position keys of every position the edited game reaches.
    reached: std::collections::HashSet<String>,
}

impl PositionEdit {
    fn between(before: &Game, after: &Game) -> PositionEdit {
        let same_start = start_fen(before) == start_fen(after);
        let common = before
            .moves
            .iter()
            .zip(&after.moves)
            .take_while(|(old, new)| old.uci == new.uci)
            .count();
        let unchanged = same_start && common == before.moves.len() && common == after.moves.len();
        let reached = std::iter::once(start_fen(after))
            .chain(after.moves.iter().map(|record| record.fen_after.as_str()))
            .map(position_key)
            .collect();
        PositionEdit {
            unchanged,
            prefix: same_start.then_some(common),
            reached,
        }
    }

    fn preserved_plies(&self) -> u16 {
        self.prefix
            .map_or(0, |plies| u16::try_from(plies).unwrap_or(u16::MAX))
    }

    /// The evaluations in `positions` that still describe a position of the edited game.
    /// `aligned` evals are indexed like the pre-edit game, so the unchanged prefix is kept by
    /// index; every other position is kept when the edited game reaches the same position.
    /// Positions never analysed (no lines) carry nothing worth keeping.
    fn retain(&self, positions: &[PositionEval], aligned: bool) -> Vec<PositionEval> {
        positions
            .iter()
            .enumerate()
            .filter(|(index, eval)| {
                !eval.lines.is_empty()
                    && ((aligned && self.prefix.is_some_and(|prefix| *index <= prefix))
                        || self.reached.contains(&position_key(&eval.fen)))
            })
            .map(|(_, eval)| eval.clone())
            .collect()
    }
}

fn start_fen(game: &Game) -> &str {
    match game.initial_fen.trim() {
        "" => START_FEN,
        fen => fen,
    }
}

/// Depth every position of a game was searched to. A final mate or stalemate has nothing to search
/// and does not count; any other position without lines counts with the depth it carries (0).
fn evals_depth(positions: &[PositionEval]) -> u16 {
    positions
        .iter()
        .filter(|position| !(position.lines.is_empty() && is_game_end(&position.fen)))
        .map(|position| position.depth)
        .min()
        .unwrap_or(0)
}

/// [`evals_depth`] of a stored row. A row that cannot be read is worth nothing.
fn depth_of_json(json: &str) -> u16 {
    serde_json::from_str::<GameEvals>(json).map_or(0, |evals| evals_depth(&evals.positions))
}

fn is_game_end(fen: &str) -> bool {
    Fen::from_ascii(fen.trim().as_bytes())
        .ok()
        .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok())
        .is_some_and(|position| position.legal_moves().is_empty())
}

/// Placement, side to move, castling rights and en-passant square: what an engine evaluation of
/// a FEN depends on, short of the move counters. The analysis runner matches seeds with its own
/// (stricter) key, so a coarse match here can only keep an evaluation it then declines to use.
fn position_key(fen: &str) -> String {
    fen.split_ascii_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One evaluation per position (the deepest; on a tie the one with more lines), in a stable order.
fn deepest_per_position(positions: Vec<PositionEval>) -> Vec<PositionEval> {
    let mut best: Vec<PositionEval> = Vec::with_capacity(positions.len());
    let mut index: HashMap<String, usize> = HashMap::with_capacity(positions.len());
    for eval in positions {
        let key = eval.fen.trim().to_string();
        match index.get(&key) {
            Some(&slot) => {
                let existing = &best[slot];
                if eval.depth > existing.depth
                    || (eval.depth == existing.depth && eval.lines.len() > existing.lines.len())
                {
                    best[slot] = eval;
                }
            }
            None => {
                index.insert(key, best.len());
                best.push(eval);
            }
        }
    }
    best
}

/// Keep the spelling of the first link and combine progress across its case variants.
/// An unfinished Lichess game may be known to just one of the concurrent scans.
fn merge_account_variants(tx: &Transaction<'_>) -> Result<()> {
    let mut statement = tx.prepare(
        "SELECT MIN(rowid), MAX(synced_until), MAX(last_sync_at), MAX(enabled), MAX(is_owner),
                json_group_array(sync_checkpoint) FILTER (WHERE sync_checkpoint IS NOT NULL)
         FROM accounts GROUP BY platform, username COLLATE NOCASE HAVING COUNT(*) > 1",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let checkpoints: Vec<String> = serde_json::from_str(&row.get::<_, String>(5)?)?;
        let mut merged: Option<AccountSyncCheckpoint> = None;
        for json in checkpoints {
            let Ok(next) = serde_json::from_str::<AccountSyncCheckpoint>(&json) else {
                // A corrupt checkpoint must not prevent startup. Fall back to a full scan.
                merged = None;
                break;
            };
            if let Some(current) = &mut merged {
                current.through_ms = current.through_ms.max(next.through_ms);
                current.pending_game_ids.extend(next.pending_game_ids);
            } else {
                merged = Some(next);
            }
        }
        tx.execute(
            "UPDATE accounts SET synced_until = ?2, last_sync_at = ?3, enabled = ?4,
             is_owner = ?5, sync_checkpoint = ?6 WHERE rowid = ?1",
            rusqlite::params![
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
                merged
                    .map(|checkpoint| serde_json::to_string(&checkpoint))
                    .transpose()?
            ],
        )?;
    }
    tx.execute_batch(
        "DELETE FROM accounts WHERE rowid NOT IN
             (SELECT MIN(rowid) FROM accounts GROUP BY platform, username COLLATE NOCASE);
         CREATE UNIQUE INDEX IF NOT EXISTS accounts_identity
             ON accounts(platform, username COLLATE NOCASE);",
    )?;
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    let schema_version = |conn: &Connection| -> Result<i64> {
        let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if found > SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        Ok(found)
    };
    if schema_version(conn)? < SCHEMA_VERSION {
        // Several processes open the same archive (the app, the link host, the practice store).
        // Take the write lock first and read the version again under it: another process may have
        // migrated in the meantime, and several steps (`CREATE TABLE`, `ADD COLUMN`) cannot run
        // twice.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let found = schema_version(&tx)?;
        if found == SCHEMA_VERSION {
            return Ok(());
        }
        if found < 1 {
            tx.execute_batch(SCHEMA_V1)?;
        }
        if found < 2 {
            tx.execute_batch(SCHEMA_V2)?;
        }
        if found < 3 {
            tx.execute_batch(SCHEMA_V3)?;
        }
        if found < 4 {
            // A pre-archive database may have only accounts; there is nothing to fix without games.
            let has_games: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'games')",
                [],
                |row| row.get(0),
            )?;
            if has_games {
                tx.execute_batch(SCHEMA_V4)?;
            }
        }
        if found < 5 {
            tx.execute_batch(SCHEMA_V5)?;
        }
        if found < 6 {
            tx.execute_batch("ALTER TABLE accounts ADD COLUMN sync_checkpoint TEXT;")?;
        }
        if found < 7 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS original_game_pgns (
                    game_id TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                    pgn TEXT NOT NULL
                );",
            )?;
        }
        if found < 8 {
            let has_games: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'games')",
                [],
                |row| row.get(0),
            )?;
            let has_col: bool = if has_games {
                tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_table_info('games') WHERE name = 'owner_override')",
                    [],
                    |row| row.get(0),
                )?
            } else {
                true
            };
            if !has_col {
                tx.execute_batch("ALTER TABLE games ADD COLUMN owner_override TEXT;")?;
            }
        }
        if found < 9 {
            tx.execute_batch(SCHEMA_V9)?;
        }
        if found < 10 {
            tx.execute_batch(SCHEMA_V10)?;
        }
        if found < 11 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS analysis_studies (
                    id TEXT PRIMARY KEY NOT NULL,
                    study TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );",
            )?;
        }
        if found < 12 {
            for table in ["games", "analyses"] {
                if table_exists(&tx, table)? && !column_exists(&tx, table, "revision")? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE {table} ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;"
                    ))?;
                }
            }
            if table_exists(&tx, "games")? && table_exists(&tx, "analyses")? {
                tx.execute_batch(SCHEMA_V12_REVISIONS)?;
            }
        }
        if found < 13 {
            tx.execute_batch(SCHEMA_V13)?;
        }
        if found < 14 {
            tx.execute_batch(WOODPECKER_SCHEMA)?;
        }
        if found < 15 && table_exists(&tx, "accounts")? {
            merge_account_variants(&tx)?;
        }
        if found < 16 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS deleted_game_ids (
                    id TEXT PRIMARY KEY NOT NULL, game_id TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS deleted_game_lookup ON deleted_game_ids(game_id);",
            )?;
        }
        if found < 17 {
            tx.execute_batch(provenance::SCHEMA_V17)?;
            provenance::backfill(&tx)?;
        }
        if found < 18 {
            tx.execute_batch(training::SCHEMA_V18)?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(())
}

/// Indexes that answer the library list, the accuracy sort and the stale-grade check without
/// reading the JSON of any game or analysis. They hold derived data only, so they are not a schema
/// version: an older build opens the archive as before and keeps them up to date.
fn ensure_summary_indexes(conn: &Connection) -> Result<()> {
    let accuracy = ACCURACY_SQL.replace("an.", "");
    let rules_version = RULES_VERSION_SQL.replace("an.", "");
    let origin = ORIGIN_SQL.replace("og.", "");
    if table_exists(conn, "analyses")? {
        conn.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS idx_analyses_summary ON analyses(
                 game_id, status, depth, profile_id, {accuracy}, {rules_version});"
        ))?;
    }
    if table_exists(conn, "games")? {
        conn.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS idx_games_origin ON games(id, {origin})
             WHERE {origin} IS NOT NULL;"
        ))?;
        // Everything the Library's searches and newest-first list look at, ordered newest-first so
        // paged lists stop after `LIMIT` rows without sorting or reading the `games` table.
        // Changing `OPENING_FOLDS` needs a new index name, or this one no longer fits the query.
        let opening = folded_opening_sql().replace("g.", "");
        let search_sql = format!(
            "CREATE INDEX idx_games_search ON games(\n\
                 started_at DESC, id ASC, opening_eco, {opening}, white_rating, black_rating,\n\
                 white_l, black_l, platform, user_color, owner_override,\n\
                 speed, result, favourite)"
        );
        let search_matches = |conn: &Connection| -> Result<bool> {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_games_search'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(existing.as_deref() == Some(search_sql.as_str()))
        };
        if !search_matches(conn)? {
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            if !search_matches(&tx)? {
                tx.execute_batch(&format!(
                    "DROP INDEX IF EXISTS idx_games_search;\n{search_sql};"
                ))?;
            }
            tx.commit()?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_games_oldest ON games(
                 (started_at IS NULL), started_at ASC, id ASC);",
        )?;
    }
    if table_exists(conn, "tags")? {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_tags_lower_tag ON tags(lower(tag), game_id);",
        )?;
    }
    Ok(())
}

/// A game without a time of day is stored at midnight UTC of its date. A game that really began in
/// that second counts as one, which moves it by a day at most.
const DATE_ONLY_SQL: &str = "g.started_at % 86400000 = 0";

const THINK_TIMES_CLEARED: &str = "maintenance.invented_think_times_cleared";

/// Until 0.3.0-3, imports worked out think times from the clocks of correspondence games and of
/// games without a time control, where the clocks do not tell. Forget those once, in the games and
/// in their analyses; recorded think times stay. Data only, so not a schema version.
fn clear_invented_think_times(conn: &Connection) -> Result<()> {
    for table in ["settings", "games", "analyses"] {
        if !table_exists(conn, table)? {
            return Ok(());
        }
    }
    let done = |conn: &Connection| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)",
            [THINK_TIMES_CLEARED],
            |row| row.get(0),
        )?)
    };
    if done(conn)? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if done(&tx)? {
        return Ok(());
    }
    let ids: Vec<String> = tx
        .prepare(
            "SELECT id FROM games WHERE daily_seconds IS NOT NULL
                 OR speed IN ('daily', 'correspondence') OR (initial_ms = 0 AND increment_ms = 0)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let json: String =
            tx.query_row("SELECT game_json FROM games WHERE id = ?1", [&id], |row| {
                row.get(0)
            })?;
        let Ok(mut game) = serde_json::from_str::<Game>(&json) else {
            continue;
        };
        let control = &game.time_control;
        if control.is_known() && !control.is_correspondence() {
            continue;
        }
        let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
        let first = game.side_to_move_at_start();
        let as_if_from_zero = clock_differences(&clocks, first, 0, 0);
        let as_if_running =
            clock_differences(&clocks, first, control.initial_ms, control.increment_ms);
        let mut cleared: HashMap<u64, u64> = HashMap::new();
        for ((record, zero), running) in game
            .moves
            .iter_mut()
            .zip(as_if_from_zero)
            .zip(as_if_running)
        {
            if let Some(think) = record.think_ms
                && (record.think_ms == zero || record.think_ms == running)
            {
                cleared.insert(u64::from(record.ply), think);
                record.think_ms = None;
            }
        }
        if cleared.is_empty() {
            continue;
        }
        tx.execute(
            "UPDATE games SET game_json = ?1 WHERE id = ?2",
            rusqlite::params![serde_json::to_string(&game)?, id],
        )?;
        let analyses: Vec<(i64, String)> = tx
            .prepare("SELECT rowid, json FROM analyses WHERE game_id = ?1")?
            .query_map([&id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (row, json) in analyses {
            let Ok(mut analysis) = serde_json::from_str::<GameAnalysis>(&json) else {
                continue;
            };
            for ply in &mut analysis.plies {
                if ply.think_ms.is_some()
                    && ply.think_ms == cleared.get(&u64::from(ply.ply)).copied()
                {
                    ply.think_ms = None;
                }
            }
            tx.execute(
                "UPDATE analyses SET json = ?1 WHERE rowid = ?2",
                rusqlite::params![serde_json::to_string(&analysis)?, row],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'true')",
        [THINK_TIMES_CLEARED],
    )?;
    tx.commit()?;
    Ok(())
}

const CHESSCOM_GAMES_SEPARATED: &str = "maintenance.misfiled_chesscom_games_separated";

/// Until 0.3.0-4, the digits at the start of a Chess.com uuid were taken for a game number. Games
/// whose uuids start alike were filed as copies of one of them, or skipped as copies of a deleted
/// one. Forget the numbers that belong to other games once, and let the next sync read every month
/// again: it stores the games that are missing. Data only, so not a schema version.
fn separate_misfiled_chesscom_games(conn: &Connection) -> Result<()> {
    for table in ["settings", "games", "deleted_game_ids"] {
        if !table_exists(conn, table)? {
            return Ok(());
        }
    }
    let done = |conn: &Connection| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)",
            [CHESSCOM_GAMES_SEPARATED],
            |row| row.get(0),
        )?)
    };
    if done(conn)? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if done(&tx)? {
        return Ok(());
    }
    // Both ids are Chess.com game numbers, and not the same one.
    let other_number = |known: &str| {
        format!(
            "{known} GLOB 'chesscom:[0-9]*' AND substr({known}, 10) NOT GLOB '*[^0-9]*'
             AND game_id GLOB 'chesscom:[0-9]*' AND substr(game_id, 10) NOT GLOB '*[^0-9]*'
             AND {known} != game_id"
        )
    };
    let ids: Vec<String> = tx
        .prepare(&format!(
            "SELECT DISTINCT game_id FROM game_alt_ids WHERE {}",
            other_number("alt_id")
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut separated = tx.execute(
        &format!("DELETE FROM deleted_game_ids WHERE {}", other_number("id")),
        [],
    )?;
    for id in ids {
        let json: String =
            tx.query_row("SELECT game_json FROM games WHERE id = ?1", [&id], |row| {
                row.get(0)
            })?;
        let Ok(mut game) = serde_json::from_str::<Game>(&json) else {
            continue;
        };
        // Nothing tells which of the uuids and content ids came from another game. Its own follow
        // from the game, and the next sync adds its uuid.
        game.alternate_ids = unique(content_ids_for_game(&game));
        tx.execute(
            "UPDATE games SET game_json = ?1 WHERE id = ?2",
            rusqlite::params![serde_json::to_string(&game)?, id],
        )?;
        tx.execute("DELETE FROM game_alt_ids WHERE game_id = ?1", [&id])?;
        for alias in &game.alternate_ids {
            tx.execute(
                "INSERT OR IGNORE INTO game_alt_ids (alt_id, game_id) VALUES (?1, ?2)",
                [alias, &id],
            )?;
        }
        separated += 1;
    }
    if separated > 0 {
        tx.execute(
            "UPDATE accounts SET sync_checkpoint = NULL WHERE platform = ?1",
            [enum_text(&Platform::ChessCom)?],
        )?;
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'true')",
        [CHESSCOM_GAMES_SEPARATED],
    )?;
    tx.commit()?;
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )?)
}

fn index_exists(conn: &Connection, index: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
        [index],
        |row| row.get(0),
    )?)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |row| row.get(0),
    )?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ServerGame {
    ChessCom {
        kind: Option<ChessComGameKind>,
        number: String,
    },
    Lichess(String),
}

impl ServerGame {
    fn conflicts_with(&self, other: &ServerGame) -> bool {
        match (self, other) {
            (
                ServerGame::ChessCom {
                    kind: k1,
                    number: n1,
                },
                ServerGame::ChessCom {
                    kind: k2,
                    number: n2,
                },
            ) => n1 != n2 || matches!((k1, k2), (Some(a), Some(b)) if a != b),
            (ServerGame::Lichess(a), ServerGame::Lichess(b)) => a != b,
            _ => true,
        }
    }
}

/// The platform and game number of a server id. Content ids and Chess.com uuids have none.
fn server_game(id: &str) -> Option<ServerGame> {
    if let Some((kind, number)) = chesscom_typed_id(id) {
        return Some(ServerGame::ChessCom {
            kind,
            number: number.to_string(),
        });
    }
    let (platform, number) = id.split_once(':')?;
    match platform {
        // A player's own link carries four more characters than the public id.
        "lichess" if !number.is_empty() => Some(ServerGame::Lichess(
            number.chars().take(8).collect::<String>().to_lowercase(),
        )),
        _ => None,
    }
}

/// The public form of a server id that is written differently, such as a player's own Lichess link.
fn public_id(id: &str) -> Option<String> {
    match server_game(id) {
        Some(ServerGame::Lichess(number)) => {
            let public = format!("lichess:{number}");
            (public != id).then_some(public)
        }
        _ => None,
    }
}

fn chesscom_kind_from_fields(
    url: Option<&str>,
    speed: Option<&str>,
    daily_seconds: Option<i64>,
) -> Option<ChessComGameKind> {
    if let Some((kind, _)) = url.and_then(chesscom_typed_link) {
        return Some(kind);
    }
    if daily_seconds.is_some() || matches!(speed, Some("daily" | "correspondence")) {
        return Some(ChessComGameKind::Daily);
    }
    if matches!(
        speed,
        Some("ultrabullet" | "bullet" | "blitz" | "rapid" | "classical")
    ) {
        return Some(ChessComGameKind::Live);
    }
    None
}

fn game_chesscom_kind(game: &Game) -> Option<ChessComGameKind> {
    for id in std::iter::once(game.id.as_str()).chain(game.alternate_ids.iter().map(String::as_str))
    {
        if let Some((Some(kind), _)) = chesscom_typed_id(id) {
            return Some(kind);
        }
    }
    if let Some((kind, _)) = game.url.as_deref().and_then(chesscom_typed_link) {
        return Some(kind);
    }
    if game.platform == Platform::ChessCom || game.id.as_str().starts_with("chesscom:") {
        if game.time_control.is_correspondence() {
            return Some(ChessComGameKind::Daily);
        }
        if matches!(
            game.time_control.speed,
            Some(
                Speed::UltraBullet | Speed::Bullet | Speed::Blitz | Speed::Rapid | Speed::Classical
            )
        ) {
            return Some(ChessComGameKind::Live);
        }
    }
    None
}

/// For a bare `chesscom:<n>` incoming game whose kind is known, its typed `chesscom:daily-<n>`
/// or `chesscom:live-<n>` counterpart.
fn typed_chesscom_candidate(id: &str, kind: Option<ChessComGameKind>) -> Option<String> {
    let (None, number) = chesscom_typed_id(id)? else {
        return None;
    };
    Some(match kind? {
        ChessComGameKind::Daily => format!("chesscom:daily-{number}"),
        ChessComGameKind::Live => format!("chesscom:live-{number}"),
    })
}

/// If `id` is a typed `chesscom:daily-<n>` or `chesscom:live-<n>`, returns the bare `chesscom:<n>`
/// that must not be stored as an alternate id on a typed row (to keep live and daily apart).
fn bare_chesscom_alias(id: &str) -> Option<String> {
    let (Some(_), number) = chesscom_typed_id(id)? else {
        return None;
    };
    Some(format!("chesscom:{number}"))
}

fn is_bare_chesscom_number(id: &str, number: &str) -> bool {
    matches!(chesscom_typed_id(id), Some((None, n)) if n == number)
}

/// Whether the servers' own ids say that `game` is not the game stored as `id` and `aliases`.
fn is_other_server_game(game: &Game, id: &str, aliases: &[String]) -> bool {
    fn first(id: &str, aliases: &[String]) -> Option<ServerGame> {
        std::iter::once(id)
            .chain(aliases.iter().map(String::as_str))
            .find_map(server_game)
    }
    match (
        first(game.id.as_str(), &game.alternate_ids),
        first(id, aliases),
    ) {
        (Some(incoming), Some(stored)) => incoming.conflicts_with(&stored),
        _ => false,
    }
}

/// New records always carry the content ids OpenSkak would derive, so a later link-less paste
/// of the same game dedupes even when the original arrived with a server id.
fn normalize_for_insert(game: &Game) -> Game {
    let mut stored = game.clone();
    let bare_self = bare_chesscom_alias(stored.id.as_str());
    let alternates = stored
        .alternate_ids
        .iter()
        .cloned()
        .chain(public_id(game.id.as_str()))
        .chain(content_ids_for_game(game));
    stored.alternate_ids = unique(alternates)
        .into_iter()
        .filter(|id| id != stored.id.as_str() && bare_self.as_deref() != Some(id.as_str()))
        .collect();
    stored.tags = unique(stored.tags.iter().cloned());
    stored
}

fn merge_alternates(stored: &mut Game, incoming: &Game) -> bool {
    let bare_self = bare_chesscom_alias(stored.id.as_str());
    let mut alternates: Vec<String> = stored.alternate_ids.clone();
    alternates.extend(public_id(stored.id.as_str()));
    alternates.push(incoming.id.0.clone());
    alternates.extend(public_id(incoming.id.as_str()));
    alternates.extend(incoming.alternate_ids.iter().cloned());
    alternates.extend(content_ids_for_game(incoming));
    let merged = unique(alternates)
        .into_iter()
        .filter(|id| id != stored.id.as_str() && bare_self.as_deref() != Some(id.as_str()))
        .collect::<Vec<_>>();
    if merged == stored.alternate_ids {
        return false;
    }
    stored.alternate_ids = merged;
    true
}

/// Fills fields the stored copy lacks from the incoming copy. Returns whether anything changed.
fn merge_missing(stored: &mut Game, incoming: &Game) -> bool {
    let mut changed = merge_alternates(stored, incoming);

    // Moves are only ever taken from a copy that is recognisably the same game: an id match alone
    // comes from untrusted `[Link]`/`[Site]` headers or envelope ids.
    let same_game = same_game_frame(stored, incoming);
    let covers_stored = stored.moves.len() <= incoming.moves.len()
        && incoming
            .moves
            .iter()
            .take(stored.moves.len())
            .zip(stored.moves.iter())
            .all(|(new, old)| new.san == old.san);
    if same_game
        && covers_stored
        && stored.result == GameResult::Unknown
        && incoming.result != GameResult::Unknown
    {
        // A resignation or timeout can finish the game without adding a move.
        stored.result = incoming.result;
        changed = true;
    }
    if same_game && covers_stored && stored.moves.len() < incoming.moves.len() {
        // A truncated (or empty) copy gains the rest of the game; clocks come with the moves, and
        // so do the PGN text and the result, so the record stays self-consistent.
        let mut moves = incoming.moves.clone();
        for (new, old) in moves.iter_mut().zip(&stored.moves) {
            new.clock_ms = new.clock_ms.or(old.clock_ms);
            new.think_ms = new.think_ms.or(old.think_ms);
        }
        stored.moves = moves;
        if !incoming.pgn.trim().is_empty() {
            stored.pgn = incoming.pgn.clone();
        }
        changed = true;
    } else if !same_game {
        // Not provably the same game: keep the stored moves and clocks untouched.
    } else {
        for (index, old) in stored.moves.iter_mut().enumerate() {
            let Some(new) = incoming.moves.get(index) else {
                continue;
            };
            if new.san != old.san {
                // Later moves can have the same SAN in different positions.
                break;
            }
            if old.clock_ms.is_none() && new.clock_ms.is_some() {
                old.clock_ms = new.clock_ms;
                changed = true;
            }
            if old.think_ms.is_none() && new.think_ms.is_some() {
                old.think_ms = new.think_ms;
                changed = true;
            }
            if old.uci.is_empty() && !new.uci.is_empty() {
                old.uci = new.uci.clone();
                changed = true;
            }
            if old.fen_after.is_empty() && !new.fen_after.is_empty() {
                old.fen_after = new.fen_after.clone();
                changed = true;
            }
        }
    }

    // A copy that only knew the date was stored at midnight UTC: take the time of day. That date
    // may have been a local one, which is a day off in UTC for a game played around midnight.
    const DAY_MS: i64 = 86_400_000;
    if same_game
        && let (Some(old), Some(new)) = (stored.started_at, incoming.started_at)
        && old.rem_euclid(DAY_MS) == 0
        && new.rem_euclid(DAY_MS) != 0
        && (old - DAY_MS..old + 2 * DAY_MS).contains(&new)
    {
        stored.started_at = Some(new);
        changed = true;
    }

    if same_game {
        // Without its players or platform a game cannot be found by searching or filtering.
        let unnamed = |name: &str| matches!(name.trim(), "" | "?");
        for (old, new) in [
            (&mut stored.white, &incoming.white),
            (&mut stored.black, &incoming.black),
        ] {
            if unnamed(&old.name) && !unnamed(&new.name) {
                old.name = new.name.clone();
                changed = true;
            }
        }
        if stored.platform == Platform::Unknown
            && matches!(incoming.platform, Platform::ChessCom | Platform::Lichess)
        {
            stored.platform = incoming.platform;
            changed = true;
        }
        changed |= merge_time_control(stored, incoming);
    }

    if stored.white.rating.is_none() && incoming.white.rating.is_some() {
        stored.white.rating = incoming.white.rating;
        changed = true;
    }
    if stored.black.rating.is_none() && incoming.black.rating.is_some() {
        stored.black.rating = incoming.black.rating;
        changed = true;
    }
    if stored.white.title.is_none() && incoming.white.title.is_some() {
        stored.white.title = incoming.white.title.clone();
        changed = true;
    }
    if stored.black.title.is_none() && incoming.black.title.is_some() {
        stored.black.title = incoming.black.title.clone();
        changed = true;
    }
    if fill_option(&mut stored.url, &incoming.url)
        | fill_option(&mut stored.external_id, &incoming.external_id)
        | fill_option(&mut stored.termination, &incoming.termination)
        | fill_option(&mut stored.user_color, &incoming.user_color)
        | fill_option(&mut stored.started_at, &incoming.started_at)
        | fill_option(&mut stored.rated, &incoming.rated)
    {
        changed = true;
    }
    if stored.opening.is_none() && incoming.opening.is_some() {
        stored.opening = incoming.opening.clone();
        changed = true;
    } else if let Some(next) = incoming.opening.as_ref()
        && next.book_version.is_some()
        && stored
            .opening
            .as_ref()
            .and_then(|old| old.book_version.as_deref())
            != next.book_version.as_deref()
    {
        // A fresh classification is not "missing" data: it replaces empty legacy names and older
        // book revisions while leaving platform-header-only records untouched.
        stored.opening = incoming.opening.clone();
        changed = true;
    }
    if fill_option(&mut stored.origin, &incoming.origin) {
        changed = true;
    }
    if stored.pgn.trim().is_empty() && !incoming.pgn.trim().is_empty() {
        stored.pgn = incoming.pgn.clone();
        changed = true;
    }

    let tags = unique(
        stored
            .tags
            .iter()
            .cloned()
            .chain(incoming.tags.iter().cloned()),
    );
    if tags != stored.tags {
        stored.tags = tags;
        changed = true;
    }

    changed
}

/// The game as the grader sees it. It derives a missing think time from the clocks itself, and of
/// the speed it only asks whether the game was played by correspondence. Filling in either leaves
/// an analysis valid.
fn as_graded(game: &Game) -> Game {
    let mut graded = game.clone();
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let derived = think_times(&clocks, game.side_to_move_at_start(), &game.time_control);
    for (record, think) in graded.moves.iter_mut().zip(derived) {
        record.think_ms = record.think_ms.or(think);
    }
    graded.time_control.speed = game
        .time_control
        .is_correspondence()
        .then_some(Speed::Correspondence);
    graded.time_control.speed_origin = SpeedOrigin::Derived;
    graded
}

/// Take a control the stored copy does not know, and the platform's own speed over a derived one.
fn merge_time_control(stored: &mut Game, incoming: &Game) -> bool {
    let old = &stored.time_control;
    let new = &incoming.time_control;
    if !old.is_known() && new.is_known() {
        let mut control = new.clone();
        if old.speed.is_some() && old.speed_origin == SpeedOrigin::Platform {
            control.speed = old.speed;
            control.speed_origin = SpeedOrigin::Platform;
        } else if control.speed_origin == SpeedOrigin::Derived {
            control.speed = speed_for_platform(&control, stored.platform).or(new.speed);
        }
        stored.time_control = control;
        refresh_think_times(stored);
        return true;
    }
    // The extension's envelope has no word for these two and sends the nearest one.
    let coarser = matches!(
        (old.speed, new.speed),
        (Some(Speed::UltraBullet), Some(Speed::Bullet))
            | (Some(Speed::Correspondence), Some(Speed::Daily))
    );
    if new.speed.is_some()
        && new.speed_origin == SpeedOrigin::Platform
        && (old.speed.is_none() || old.speed_origin == SpeedOrigin::Derived)
        && matches!(incoming.platform, Platform::ChessCom | Platform::Lichess)
        && incoming.platform == stored.platform
        && !coarser
    {
        stored.time_control.speed = new.speed;
        stored.time_control.speed_origin = SpeedOrigin::Platform;
        return true;
    }
    false
}

/// Think times for a control that just became known. Recorded ones stay, except those that are what
/// earlier versions worked out from the clocks as if the game had started at 0:00.
fn refresh_think_times(game: &mut Game) {
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let first = game.side_to_move_at_start();
    let invented = clock_differences(&clocks, first, 0, 0);
    let derived = think_times(&clocks, first, &game.time_control);
    for ((record, think), invented) in game.moves.iter_mut().zip(derived).zip(invented) {
        if record.think_ms.is_none() || record.think_ms == invented {
            record.think_ms = think;
        }
    }
}

/// Whether `incoming` can be the same game as `stored` beyond sharing an id: the same start
/// position, the same players (case- and whitespace-insensitive; an unknown `?` name matches
/// anything) and compatible results (an unfinished `*` copy matches any result).
fn same_game_frame(stored: &Game, incoming: &Game) -> bool {
    fn start_key(game: &Game) -> String {
        start_fen(game)
            .split_ascii_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn same_player(a: &str, b: &str) -> bool {
        let norm = |name: &str| {
            name.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let (a, b) = (norm(a), norm(b));
        a.is_empty() || b.is_empty() || a == "?" || b == "?" || a == b
    }
    start_key(stored) == start_key(incoming)
        && same_player(&stored.white.name, &incoming.white.name)
        && same_player(&stored.black.name, &incoming.black.name)
        && (stored.result == incoming.result
            || stored.result == GameResult::Unknown
            || incoming.result == GameResult::Unknown)
}

fn fill_option<T: Clone>(target: &mut Option<T>, incoming: &Option<T>) -> bool {
    if target.is_none() && incoming.is_some() {
        *target = incoming.clone();
        true
    } else {
        false
    }
}

fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in values {
        if value.is_empty() {
            continue;
        }
        if seen.insert(value.clone()) {
            out.push(value);
        }
    }
    out
}

fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn enum_text<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(text) => Ok(text),
        other => Err(CoreError::Invalid(format!(
            "expected an enum string in the archive row, got {other}"
        ))),
    }
}

fn enum_from_text<T: DeserializeOwned>(text: &str) -> Result<T> {
    Ok(serde_json::from_value(serde_json::Value::String(
        text.to_string(),
    ))?)
}

/// SQL for the archive owner's accuracy on a row: the stored default-method accuracy of the one
/// owned side. Both and Neither keep the old unknown-side behaviour and use White. [`read_summary`]
/// applies the same fallback in Rust, so a row never ranks differently from the accuracy it shows.
const OWN_ACCURACY_SQL: &str = "CASE WHEN %OWNER_SIDE% = 'black' \
    THEN json_extract(%ACCURACY%, '$.black.overall') \
    ELSE json_extract(%ACCURACY%, '$.white.overall') END";

/// SQL for the archive owner's rating in a game. Both and Neither use White, matching the previous
/// unknown-side fallback rather than inventing an owner rating for an ambiguous game.
const OWN_RATING_SQL: &str =
    "CASE WHEN %OWNER_SIDE% = 'black' THEN g.black_rating ELSE g.white_rating END";

fn own_value_sql(template: &str) -> String {
    template
        .replace("%OWNER_SIDE%", OWNER_SIDE_SQL)
        .replace("%ACCURACY%", ACCURACY_SQL)
}

/// ORDER BY for a [`GameSort`]. Rows the sort cannot rank (no analysis, no rating, no date) go
/// last, then descend, then the id, so successive pages never repeat or drop a game.
/// In SQLite, `NULL` sorts smallest, so `DESC` places `NULL` last without a leading `IS NULL` term,
/// allowing `NewestFirst` to scan `idx_games_search` directly in order.
fn order_clause(sort: GameSort) -> String {
    let newest = "g.started_at DESC, g.id ASC";
    match sort {
        GameSort::NewestFirst => newest.to_string(),
        GameSort::OldestFirst => "(g.started_at IS NULL), g.started_at ASC, g.id ASC".to_string(),
        GameSort::AccuracyFirst => {
            let accuracy = own_value_sql(OWN_ACCURACY_SQL);
            format!("{accuracy} DESC, g.started_at DESC, g.id ASC")
        }
        GameSort::RatingFirst => {
            let rating = own_value_sql(OWN_RATING_SQL);
            format!("{rating} DESC, g.started_at DESC, g.id ASC")
        }
    }
}

/// Returns the excluded tag when `query` has no filter other than `exclude_tag`.
fn only_excluded_tag(query: &GameQuery) -> Option<&str> {
    let tag = query.exclude_tag.as_deref()?;
    let has_other_filter = query.platform.is_some()
        || query.speed.is_some()
        || query.user_color.is_some()
        || query.result.is_some()
        || query.owner_result.is_some()
        || query
            .player
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
        || query.opening_eco.as_deref().is_some_and(|e| !e.is_empty())
        || !opening_words(query.opening.as_deref().unwrap_or_default()).is_empty()
        || query.opponent_rating_min.is_some()
        || query.opponent_rating_max.is_some()
        || query.tag.as_deref().is_some_and(|t| !t.is_empty())
        || query.required_tags.iter().any(|t| !t.is_empty())
        || query.favourite_only
        || query.analysed_only
        || query.unanalysed_only
        || query.review_status.is_some()
        || query.started_after.is_some()
        || query.started_before.is_some();
    (!has_other_filter).then_some(tag)
}

/// WHERE clause plus bound values for every [`GameQuery`] filter.
fn filter_clause(query: &GameQuery) -> (String, Vec<Value>) {
    filter_clause_inner(query, true)
}

/// When `wrap_search` is true, search clauses run in a `rowid IN (...)` subquery so outer queries
/// that also read non-indexed columns from `games` still evaluate search conditions on
/// `idx_games_search` alone. When false (for `count_games` and the `page` CTE), `g` only needs
/// indexed columns so clauses apply directly and can scan `idx_games_search` in order.
fn filter_clause_inner(query: &GameQuery, wrap_search: bool) -> (String, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(platform) = query.platform {
        clauses.push("g.platform = ?".into());
        values.push(Value::Text(enum_text(&platform).unwrap_or_default()));
    }
    if let Some(speed) = query.speed {
        clauses.push("g.speed = ?".into());
        values.push(Value::Text(enum_text(&speed).unwrap_or_default()));
    }
    if let Some(color) = query.user_color {
        clauses.push(format!("{OWNER_SIDE_SQL} = ?"));
        values.push(Value::Text(match color {
            Color::White => "white".into(),
            Color::Black => "black".into(),
        }));
    }
    if let Some(result) = query.result {
        clauses.push("g.result = ?".into());
        values.push(Value::Text(result.as_pgn().to_string()));
    }
    if let Some(result) = query.owner_result {
        let clause = match result {
            OwnerResult::Win => format!(
                "(({OWNER_SIDE_SQL} = 'white' AND g.result = '1-0') OR \
                  ({OWNER_SIDE_SQL} = 'black' AND g.result = '0-1'))"
            ),
            OwnerResult::Loss => format!(
                "(({OWNER_SIDE_SQL} = 'white' AND g.result = '0-1') OR \
                  ({OWNER_SIDE_SQL} = 'black' AND g.result = '1-0'))"
            ),
            OwnerResult::Draw => format!(
                "(({OWNER_SIDE_SQL} = 'white' OR {OWNER_SIDE_SQL} = 'black') \
                  AND g.result = '1/2-1/2')"
            ),
            OwnerResult::Both => format!("{OWNER_SIDE_SQL} = 'both'"),
            OwnerResult::Neither => format!("{OWNER_SIDE_SQL} = 'neither'"),
            OwnerResult::Mine => format!("{OWNER_SIDE_SQL} IN ('white', 'black', 'both')"),
        };
        clauses.push(clause);
    }
    if let Some(player) = query
        .player
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let pattern = format!("%{}%", escape_like(&player.to_lowercase()));
        clauses.push("(g.white_l LIKE ? ESCAPE '\\' OR g.black_l LIKE ? ESCAPE '\\')".into());
        values.push(Value::Text(pattern.clone()));
        values.push(Value::Text(pattern));
    }
    if let Some(eco) = query.opening_eco.as_deref().filter(|eco| !eco.is_empty()) {
        clauses.push("upper(g.opening_eco) = upper(?)".into());
        values.push(Value::Text(eco.to_string()));
    }
    for tag in query
        .tag
        .iter()
        .chain(&query.required_tags)
        .filter(|tag| !tag.is_empty())
    {
        clauses.push("g.id IN (SELECT t.game_id FROM tags t WHERE lower(t.tag) = lower(?))".into());
        values.push(Value::Text(tag.clone()));
    }
    if let Some(tag) = &query.exclude_tag {
        clauses.push(
            "g.id NOT IN (SELECT t.game_id FROM tags t WHERE lower(t.tag) = lower(?) AND t.game_id IS NOT NULL)"
                .into(),
        );
        values.push(Value::Text(tag.to_string()));
    }
    if query.favourite_only {
        clauses.push("g.favourite = 1".into());
    }
    if query.analysed_only {
        clauses.push("EXISTS (SELECT 1 FROM analyses a WHERE a.game_id = g.id)".into());
    }
    if query.unanalysed_only {
        clauses.push("NOT EXISTS (SELECT 1 FROM analyses a WHERE a.game_id = g.id)".into());
    }
    if let Some(status) = query.review_status {
        match status {
            ReviewStatus::Unreviewed => {
                clauses.push("(rp.status IS NULL OR rp.status = 'unreviewed')".into());
            }
            ReviewStatus::InReview => {
                clauses.push("rp.status = 'in_review'".into());
            }
            ReviewStatus::Reviewed => {
                clauses.push("rp.status = 'reviewed'".into());
            }
        }
    }
    let (mut search, mut search_values) = search_clauses(query);
    // The dates go wherever the search is, or alone to the date index.
    let (dates, date_values) = if !wrap_search || search.is_empty() {
        (&mut clauses, &mut values)
    } else {
        (&mut search, &mut search_values)
    };
    if let Some(after) = query.started_after {
        let day = query.date_only_from.unwrap_or(after);
        // The first bound is the wider one, for the index.
        dates.push(format!(
            "g.started_at >= ? AND g.started_at >= CASE WHEN {DATE_ONLY_SQL} THEN ? ELSE ? END"
        ));
        date_values.extend([after.min(day), day, after].map(Value::Integer));
    }
    if let Some(before) = query.started_before {
        let day = query.date_only_to.unwrap_or(before);
        dates.push(format!(
            "g.started_at <= ? AND g.started_at <= CASE WHEN {DATE_ONLY_SQL} THEN ? ELSE ? END"
        ));
        date_values.extend([before.max(day), day, before].map(Value::Integer));
    }
    if !search.is_empty() {
        if wrap_search {
            // Found in idx_games_search alone, so only the rows of matching games are read.
            clauses.push(format!(
                "g.rowid IN (SELECT g.rowid FROM games g WHERE {})",
                search.join(" AND ")
            ));
        } else {
            clauses.append(&mut search);
        }
        values.append(&mut search_values);
    }

    let filter = if clauses.is_empty() {
        "1 = 1".to_string()
    } else {
        clauses.join(" AND ")
    };
    (filter, values)
}

/// Spellings that make no difference in an opening search: the accents used in opening names, both
/// apostrophes, and Defence for Defense. Applied to the lower-case name and the search text alike.
const OPENING_FOLDS: [(&str, &str); 12] = [
    ("'", ""),
    ("\u{2019}", ""),
    ("ü", "u"),
    ("ö", "o"),
    ("ó", "o"),
    ("ø", "o"),
    ("ä", "a"),
    ("á", "a"),
    ("é", "e"),
    ("ć", "c"),
    ("č", "c"),
    ("defence", "defense"),
];

/// The words of an opening search: letters and digits only, so none needs escaping in a LIKE.
fn opening_words(text: &str) -> Vec<String> {
    let folded = OPENING_FOLDS
        .iter()
        .fold(text.to_lowercase(), |text, (from, to)| {
            text.replace(from, to)
        });
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn folded_opening_sql() -> String {
    OPENING_FOLDS
        .iter()
        .fold("lower(g.opening_name)".to_string(), |sql, (from, to)| {
            format!("replace({sql}, '{}', '{to}')", from.replace('\'', "''"))
        })
}

fn is_eco_prefix(word: &str) -> bool {
    matches!(word.as_bytes(), [b'a'..=b'e', digits @ ..]
        if matches!(digits.len(), 1 | 2) && digits.iter().all(u8::is_ascii_digit))
}

/// The opening and opponent rating searches: conditions on columns of `idx_games_search` only.
fn search_clauses(query: &GameQuery) -> (Vec<String>, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    for word in opening_words(query.opening.as_deref().unwrap_or_default()) {
        let name = format!("{} LIKE ?", folded_opening_sql());
        values.push(Value::Text(format!("%{word}%")));
        if is_eco_prefix(&word) {
            clauses.push(format!("({name} OR g.opening_eco LIKE ?)"));
            values.push(Value::Text(format!("{word}%")));
        } else {
            clauses.push(name);
        }
    }
    if query.opponent_rating_min.is_some() || query.opponent_rating_max.is_some() {
        let within = |column: &str| {
            let min = query.opponent_rating_min.unwrap_or(0);
            let max = query.opponent_rating_max.unwrap_or(u16::MAX);
            format!("{column} BETWEEN {min} AND {max}")
        };
        let (white, black) = (within("g.white_rating"), within("g.black_rating"));
        // If both sides are within range (or neither is), owner derivation is skipped altogether.
        clauses.push(format!(
            "(({white} AND {black}) OR (({white} OR {black}) AND CASE {OWNER_SIDE_SQL} \
             WHEN 'white' THEN {black} WHEN 'black' THEN {white} ELSE 1 END))"
        ));
    }
    (clauses, values)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

#[allow(clippy::type_complexity)]
fn parse_review_progress(
    row: (
        String,
        String,
        i64,
        String,
        String,
        String,
        Option<i64>,
        i64,
    ),
) -> Result<ReviewProgress> {
    let (
        game_id,
        status_raw,
        key_moments_total,
        examined_plies_raw,
        examined_variations_raw,
        examined_explanations_raw,
        last_ply,
        updated_at,
    ) = row;
    let status = enum_from_text::<ReviewStatus>(&status_raw).unwrap_or(ReviewStatus::Unreviewed);
    let examined_plies: Vec<u32> = serde_json::from_str(&examined_plies_raw).unwrap_or_default();
    let examined_variations: Vec<String> =
        serde_json::from_str(&examined_variations_raw).unwrap_or_default();
    let examined_explanations: Vec<u32> =
        serde_json::from_str(&examined_explanations_raw).unwrap_or_default();
    Ok(ReviewProgress {
        game_id,
        status,
        key_moments_total: key_moments_total.max(0) as u32,
        examined_plies,
        examined_variations,
        examined_explanations,
        last_ply: last_ply.map(|p| p.max(0) as u32),
        updated_at,
    })
}

fn read_summary(row: &rusqlite::Row<'_>) -> Result<GameSummary> {
    let platform: String = row.get(1)?;
    let white_rating: Option<i64> = row.get(3)?;
    let white_title: Option<String> = row.get(4)?;
    let black_rating: Option<i64> = row.get(6)?;
    let black_title: Option<String> = row.get(7)?;
    let _stored_user_color: Option<String> = row.get(8)?;
    let result: String = row.get(9)?;
    let speed: Option<String> = row.get(10)?;
    let ply_count: i64 = row.get(13)?;
    let opening_eco: Option<String> = row.get(14)?;
    let opening_name: Option<String> = row.get(15)?;
    let opening_book_plies: Option<i64> = row.get(16)?;
    let favourite: i64 = row.get(17)?;
    let origin_json: Option<String> = row.get(18)?;
    let accuracy_json: Option<String> = row.get(19)?;
    let owner_side: String = row.get(20)?;
    let review_status_raw: Option<String> = row.get(21)?;
    let examined_plies_raw: Option<String> = row.get(22)?;
    let key_moments_total: Option<i64> = row.get(23)?;
    let analysis_depth: Option<u16> = row.get(24)?;

    let owner_side: OwnerSide = enum_from_text(&owner_side)?;
    let user_color = match owner_side {
        OwnerSide::White => Some(Color::White),
        OwnerSide::Black => Some(Color::Black),
        OwnerSide::Both | OwnerSide::Neither => None,
    };
    let opening = opening_name.map(|name| {
        Opening::new(
            opening_eco,
            name,
            opening_book_plies.map(|plies| plies.clamp(0, i64::from(u16::MAX)) as u16),
        )
    });

    // An analysis whose accuracy cannot be read is listed as not analysed.
    let report = accuracy_json.and_then(|json| serde_json::from_str::<AccuracyReport>(&json).ok());
    let accuracy = report.as_ref().and_then(|report| {
        let side = match user_color.unwrap_or(Color::White) {
            Color::White => report.white,
            Color::Black => report.black,
        };
        side.overall
    });

    let review_status = review_status_raw
        .as_deref()
        .and_then(|raw| enum_from_text::<ReviewStatus>(raw).ok())
        .unwrap_or(ReviewStatus::Unreviewed);
    let review_examined_count = examined_plies_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Vec<u32>>(raw).ok())
        .map(|plies| plies.len() as u32)
        .unwrap_or(0);
    let review_total_count = key_moments_total.unwrap_or(0).max(0) as u32;

    Ok(GameSummary {
        id: GameId(row.get(0)?),
        platform: enum_from_text(&platform)?,
        white: Player {
            name: row.get(2)?,
            rating: white_rating.map(|rating| rating.clamp(0, i64::from(u16::MAX)) as u16),
            title: white_title,
        },
        black: Player {
            name: row.get(5)?,
            rating: black_rating.map(|rating| rating.clamp(0, i64::from(u16::MAX)) as u16),
            title: black_title,
        },
        user_color,
        owner_side,
        result: GameResult::from_pgn(&result),
        speed: speed.map(|speed| enum_from_text(&speed)).transpose()?,
        time_control_raw: row.get(11)?,
        started_at: row.get(12)?,
        ply_count: ply_count.clamp(0, i64::from(u16::MAX)) as u16,
        opening,
        origin: origin_json.and_then(|raw| serde_json::from_str::<GameOrigin>(&raw).ok()),
        favourite: favourite != 0,
        accuracy,
        analysis_depth: report.and(analysis_depth),
        review_status,
        review_examined_count,
        review_total_count,
    })
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failed_batch_preserves_previous_settings_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();
        archive.set_setting("theme", &json!("dark")).unwrap();
        archive
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_voice BEFORE INSERT ON settings WHEN NEW.key = 'voice'
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        assert!(
            archive
                .set_settings(&[("theme", json!("light")), ("voice", json!(true))])
                .is_err()
        );
        drop(archive);

        let archive = Archive::open(&path).unwrap();
        assert_eq!(archive.get_setting("theme").unwrap(), Some(json!("dark")));
        assert_eq!(archive.get_setting("voice").unwrap(), None);
    }

    fn query_plan(conn: &Connection, sql: &str, params: &[Value]) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(params_from_iter(params.iter()), |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .map(std::result::Result::unwrap)
        .collect()
    }

    #[test]
    fn paged_newest_oldest_and_search_queries_use_covering_indexes_without_sorting_games() {
        let archive = Archive::open_in_memory().unwrap();
        let default_library = GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::NewestFirst),
            limit: Some(100),
            offset: Some(0),
            ..GameQuery::default()
        };
        let (sql, params) = archive.list_query_sql(&default_library, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "expected idx_games_search in page plan: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "paged newest-first must not sort all games: {page_plan:?}"
        );

        let oldest = GameQuery {
            sort: Some(GameSort::OldestFirst),
            ..default_library.clone()
        };
        let (sql, params) = archive.list_query_sql(&oldest, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_oldest")),
            "expected idx_games_oldest in oldest page plan: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "paged oldest-first must not sort all games: {page_plan:?}"
        );

        let broad_rating = GameQuery {
            opponent_rating_min: Some(1100),
            opponent_rating_max: Some(2300),
            ..default_library.clone()
        };
        let (sql, params) = archive.list_query_sql(&broad_rating, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "expected idx_games_search for broad rating page: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "broad rating page must stream in index order: {page_plan:?}"
        );

        let (count_sql, count_params) = archive.count_query_sql(&default_library);
        let count_plan = query_plan(&archive.conn, &count_sql, &count_params);
        assert!(
            count_plan
                .iter()
                .any(|step| step.contains("idx_tags_lower_tag")),
            "default library count should subtract tagged rows via idx_tags_lower_tag: {count_plan:?}"
        );
        assert!(
            !count_plan
                .iter()
                .any(|step| step.contains("review_progress")),
            "count without review_status must not join review_progress: {count_plan:?}"
        );

        let (rating_count_sql, rating_count_params) = archive.count_query_sql(&broad_rating);
        let rating_count_plan = query_plan(&archive.conn, &rating_count_sql, &rating_count_params);
        assert!(
            rating_count_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "broad rating count should stay on idx_games_search: {rating_count_plan:?}"
        );
        assert!(
            !rating_count_plan
                .iter()
                .any(|step| step.contains("INTEGER PRIMARY KEY")),
            "broad rating count must not look up games table rows: {rating_count_plan:?}"
        );
    }

    #[test]
    fn reopening_archive_does_not_rebuild_search_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();
        let schema_v1: i64 = archive
            .conn
            .query_row("PRAGMA schema_version", [], |row| row.get(0))
            .unwrap();
        drop(archive);

        let reopened = Archive::open(&path).unwrap();
        let schema_v2: i64 = reopened
            .conn
            .query_row("PRAGMA schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(schema_v1, schema_v2, "reopening must not alter schema");
    }
}
