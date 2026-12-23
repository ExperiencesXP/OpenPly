use openply_core::{BlunderCause, Color, MoveClass, Speed};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PuzzleSpeedFilter {
    #[default]
    Any,
    RapidClassical,
    Blitz,
    Bullet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleTimeControl {
    pub raw: String,
    pub initial_ms: u64,
    pub increment_ms: u64,
    pub speed: Option<Speed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PuzzleSource {
    LichessStarter,
    Lichess,
    Game,
}

impl PuzzleSource {
    pub fn is_lichess(self) -> bool {
        matches!(self, Self::LichessStarter | Self::Lichess)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PuzzleConvention {
    /// The FEN precedes the opponent's setup move (`moves[0]`). Lichess's CSV convention.
    OpponentFirst,
    /// The FEN is already the solver's position (`moves[0]` belongs to the solver).
    SolverFirst,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleOrigin {
    pub game_id: String,
    /// The analysed game ply on which the original mistake was played.
    pub ply: u16,
    pub opponent: String,
    pub player_color: Color,
    pub mistake_class: MoveClass,
    /// Added later; old archive rows may not carry it, new generated rows always do.
    #[serde(default)]
    pub time_control: Option<PuzzleTimeControl>,
    /// The cause the analysis recorded for this Blunder when the puzzle was built. `None` for
    /// other classes, for rows stored before this field, and for a cause this build does not know.
    /// A stored row can outlive a reanalysis, so select by cause with
    /// [`crate::generate::generate_for_cause`], not from stored rows.
    #[serde(
        default,
        deserialize_with = "known_cause",
        skip_serializing_if = "Option::is_none"
    )]
    pub blunder_cause: Option<BlunderCause>,
}

/// A newer build's cause reads as no cause, so the rest of the puzzle stays usable.
fn known_cause<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BlunderCause>, D::Error> {
    let stored = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(stored.and_then(|value| serde_json::from_value(value).ok()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub fen: String,
    pub moves: Vec<String>,
    pub convention: PuzzleConvention,
    pub rating: i32,
    pub rating_deviation: i32,
    pub popularity: i32,
    pub plays: u64,
    pub themes: Vec<String>,
    pub game_url: Option<String>,
    pub opening_tags: Vec<String>,
    pub source: PuzzleSource,
    pub origin: Option<PuzzleOrigin>,
    /// Additional first moves proved winning by the stored Multi-PV evaluation.
    pub accepted_moves: Vec<String>,
    pub daily_date: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleQuery {
    pub id: Option<String>,
    /// Leave scheduled puzzles to the due queue.
    #[serde(default)]
    pub unscheduled: bool,
    pub source: Option<PuzzleSource>,
    pub theme: Option<String>,
    pub min_rating: Option<i32>,
    pub max_rating: Option<i32>,
    /// Only rows whose review is due by this Unix-ms timestamp.
    pub due_before: Option<i64>,
    /// Also consider game-derived puzzles that have never been attempted.
    #[serde(default)]
    pub include_unseen: bool,
    #[serde(default)]
    pub speed_filter: PuzzleSpeedFilter,
    pub limit: usize,
}

impl Default for PuzzleQuery {
    fn default() -> Self {
        Self {
            id: None,
            unscheduled: false,
            source: None,
            theme: None,
            min_rating: None,
            max_rating: None,
            due_before: None,
            include_unseen: false,
            speed_filter: PuzzleSpeedFilter::Any,
            limit: 50,
        }
    }
}

impl Puzzle {
    /// 0 = rapid/classical (and slower), 1 = blitz, 2 = bullet, 3 = database/unknown.
    pub fn speed_rank(&self) -> i32 {
        let Some(time_control) = self
            .origin
            .as_ref()
            .and_then(|origin| origin.time_control.as_ref())
        else {
            return 3;
        };
        match time_control.speed {
            Some(Speed::Rapid | Speed::Classical | Speed::Daily | Speed::Correspondence) => 0,
            Some(Speed::Blitz) => 1,
            Some(Speed::Bullet | Speed::UltraBullet) => 2,
            None if time_control.initial_ms >= 600_000 => 0,
            None if time_control.initial_ms >= 180_000 => 1,
            None => 2,
        }
    }
}

impl PuzzleSpeedFilter {
    pub fn matches(self, speed_rank: i32) -> bool {
        match self {
            Self::Any => true,
            Self::RapidClassical => speed_rank == 0,
            Self::Blitz => speed_rank == 1,
            Self::Bullet => speed_rank == 2,
        }
    }
}
