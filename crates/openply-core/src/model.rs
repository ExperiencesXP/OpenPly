//! Game model. Every source (chess.com, Lichess, PGN, OpenSkak push) normalizes into [`Game`].

use serde::{Deserialize, Serialize};

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Stable primary key. Same derivation as OpenSkak (`src/core/ids.ts`): `chesscom:<id>`,
/// `lichess:<id>` when the server id is known, else `pgn:<96-bit content hash>`. See [`crate::ids`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GameId(pub String);

impl GameId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for GameId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Color {
    #[serde(rename = "w")]
    White,
    #[serde(rename = "b")]
    Black,
}

impl Color {
    pub fn other(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[serde(rename = "chesscom")]
    ChessCom,
    Lichess,
    Pgn,
    /// Pushed by the OpenSkak extension over Ply Link. The game keeps its platform identity in
    /// [`Game::platform`]; this records how it arrived.
    #[serde(rename = "openskak")]
    OpenSkak,
}

/// Where the game was played, independent of how it arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    #[serde(rename = "chesscom")]
    ChessCom,
    Lichess,
    Otb,
    Unknown,
    /// Played inside OpenPly against the built-in engine (practice and review play-outs).
    Practice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameResult {
    #[serde(rename = "1-0")]
    WhiteWins,
    #[serde(rename = "0-1")]
    BlackWins,
    #[serde(rename = "1/2-1/2")]
    Draw,
    #[serde(rename = "*")]
    Unknown,
}

impl GameResult {
    pub fn from_pgn(s: &str) -> GameResult {
        match s.trim() {
            "1-0" => GameResult::WhiteWins,
            "0-1" => GameResult::BlackWins,
            "1/2-1/2" => GameResult::Draw,
            _ => GameResult::Unknown,
        }
    }
    pub fn as_pgn(self) -> &'static str {
        match self {
            GameResult::WhiteWins => "1-0",
            GameResult::BlackWins => "0-1",
            GameResult::Draw => "1/2-1/2",
            GameResult::Unknown => "*",
        }
    }
}

/// Speed category. Stored as the platform states it whenever the platform states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    UltraBullet,
    Bullet,
    Blitz,
    Rapid,
    Classical,
    Daily,
    Correspondence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedOrigin {
    /// Taken verbatim from the platform API (`time_class` on chess.com, `speed` on Lichess).
    Platform,
    /// Derived by OpenPly from the control with the platform's own formula.
    Derived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DelayKind {
    None,
    Fischer,
    Simple,
    Bronstein,
}

/// One period of a multi-stage control, e.g. 40 moves in 90 minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    /// `None` = the rest of the game.
    pub moves: Option<u32>,
    pub seconds: u32,
}

/// Time control as a record (spec section 5, R4 section A). `raw` keeps the original header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeControl {
    pub raw: String,
    pub initial_ms: u64,
    /// Fischer increment per move.
    pub increment_ms: u64,
    pub delay_ms: u64,
    pub delay_kind: DelayKind,
    /// Extra periods after the first (classical multi-stage); empty for online games.
    pub periods: Vec<Period>,
    /// Daily/correspondence: seconds allowed per move (`1/86400` → 86400).
    pub daily_seconds_per_move: Option<u64>,
    pub speed: Option<Speed>,
    pub speed_origin: SpeedOrigin,
}

impl TimeControl {
    /// Whether it states a clock or a daily allowance. `-`, `?` and unreadable controls do not.
    pub fn is_known(&self) -> bool {
        self.initial_ms > 0 || self.increment_ms > 0 || self.daily_seconds_per_move.is_some()
    }

    pub fn is_correspondence(&self) -> bool {
        self.daily_seconds_per_move.is_some()
            || matches!(self.speed, Some(Speed::Daily) | Some(Speed::Correspondence))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub rating: Option<u16>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveRecord {
    /// 1-based ply index within the game (1 = first move played from `initial_fen`).
    pub ply: u16,
    pub san: String,
    pub uci: String,
    pub fen_after: String,
    /// Remaining clock of the mover after this move, as recorded (`%clk`).
    pub clock_ms: Option<u64>,
    /// Time the mover spent on this move, derived PER COLOUR (see `timecontrol::think_times`).
    pub think_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    pub eco: Option<String>,
    pub name: String,
    /// Opening family: the part before the first colon, or the whole name for a family-level line.
    #[serde(default)]
    pub family: String,
    /// Everything after the first colon. `None` when this is a family-level opening.
    #[serde(default)]
    pub variation: Option<String>,
    /// Number of plies that are in the opening book, when known.
    pub book_plies: Option<u16>,
    /// Embedded-book revision that produced this classification. Old archives have `None` and are
    /// recomputed when the desktop shell opens them.
    #[serde(default)]
    pub book_version: Option<String>,
}

impl Opening {
    pub fn new(eco: Option<String>, name: String, book_plies: Option<u16>) -> Opening {
        let (family, variation) = match name.split_once(':') {
            Some((family, variation)) => {
                let variation = variation.trim();
                (
                    family.trim().to_string(),
                    (!variation.is_empty()).then(|| variation.to_string()),
                )
            }
            None => (name.trim().to_string(), None),
        };
        Opening {
            eco,
            name,
            family,
            variation,
            book_plies,
            book_version: None,
        }
    }

    pub fn with_book_version(mut self, version: &str) -> Opening {
        self.book_version = Some(version.to_string());
        self
    }
}

/// Where a game began when it was started from a position inside another game's review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameOrigin {
    /// The source game, as the review route knows it.
    pub game_id: GameId,
    /// Plies played in the source game before this game began (`0` = its start position).
    pub ply: u16,
    /// Source game title when it was created (`"White vs Black"`), kept for lists that do not
    /// load the source game.
    pub label: String,
    /// The opponent in the source game, for a compact row that cannot fit the full title. `None`
    /// when the source game's owner side is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: GameId,
    /// Other ids the same game may have been stored under (content ids, OpenSkak ids).
    pub alternate_ids: Vec<String>,
    pub source: Source,
    pub platform: Platform,
    /// Server-side id on the platform (`123456789` on chess.com, `AbCdEfGh` on Lichess).
    pub external_id: Option<String>,
    pub url: Option<String>,
    pub white: Player,
    pub black: Player,
    /// Which side the archive owner played, when known (matched against linked accounts).
    pub user_color: Option<Color>,
    pub result: GameResult,
    pub termination: Option<String>,
    pub time_control: TimeControl,
    pub rated: Option<bool>,
    /// Unix milliseconds (UTC) when the game started, when known.
    pub started_at: Option<i64>,
    pub initial_fen: String,
    pub moves: Vec<MoveRecord>,
    pub opening: Option<Opening>,
    /// Set when the game was started from a position in another game (practice/play-out).
    /// Absent on imported and ordinary games, including archives written before this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<GameOrigin>,
    /// The active PGN text, including headers and comments.
    pub pgn: String,
    pub tags: Vec<String>,
    pub favourite: bool,
    pub imported_at: i64,
    pub updated_at: i64,
}

impl Game {
    /// Whether existing analysis can still describe this version of the game.
    pub fn analysis_inputs_match(&self, other: &Self) -> bool {
        self.initial_fen == other.initial_fen
            && self.moves == other.moves
            && self.time_control == other.time_control
            && self.white.rating == other.white.rating
            && self.black.rating == other.black.rating
    }

    pub fn side_to_move_at_start(&self) -> Color {
        if self.initial_fen.split_whitespace().nth(1) == Some("b") {
            Color::Black
        } else {
            Color::White
        }
    }
    /// Colour that played ply `ply` (1-based).
    pub fn mover_of(&self, ply: u16) -> Color {
        let first = self.side_to_move_at_start();
        if ply % 2 == 1 { first } else { first.other() }
    }
}

/// A linked platform account that OpenPly synchronizes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedAccount {
    pub platform: Platform,
    pub username: String,
    /// Start time of the newest game imported, in Unix milliseconds.
    pub synced_until: Option<i64>,
    pub last_sync_at: Option<i64>,
    pub enabled: bool,
    /// Whether games played by this account count as the archive owner's games.
    /// Existing accounts deserialize as owned for backwards compatibility.
    #[serde(default = "default_is_owner")]
    pub is_owner: bool,
}

fn default_is_owner() -> bool {
    true
}
