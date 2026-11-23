//! The archive of record: one SQLite file (WAL mode) shared by the desktop app and the
//! `openply-link` native host, which may both have it open at once.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{
    Color, Game, GameAnalysis, GameEvals, GameId, GameResult, LinkedAccount, Platform, Result,
    Speed,
};

/// Archive schema version written by this build. Migrations are forward-only.
pub const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpsertOutcome {
    Inserted,
    /// Same game already stored, nothing new.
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
}

/// Filter for the game list. All fields are optional and combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameQuery {
    pub platform: Option<Platform>,
    pub speed: Option<Speed>,
    pub user_color: Option<Color>,
    pub result: Option<GameResult>,
    /// Case-insensitive match on either player's name.
    pub player: Option<String>,
    pub opening_eco: Option<String>,
    pub tag: Option<String>,
    pub favourite_only: bool,
    pub analysed_only: bool,
    pub started_after: Option<i64>,
    pub started_before: Option<i64>,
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
    pub user_color: Option<Color>,
    pub result: GameResult,
    pub speed: Option<Speed>,
    pub time_control_raw: String,
    pub started_at: Option<i64>,
    pub ply_count: u16,
    pub opening: Option<crate::Opening>,
    pub favourite: bool,
    /// Accuracy (default method) of the user's side, or white's when unknown, if analysed.
    pub accuracy: Option<f64>,
    pub analysis_depth: Option<u16>,
}

pub struct Archive {
    conn: rusqlite::Connection,
}

impl Archive {
    /// Open (creating and migrating if needed) the archive at `path`. Enables WAL and a busy
    /// timeout so the app and the link host can share it.
    pub fn open(path: &Path) -> Result<Archive> {
        let _ = path;
        unimplemented!("lane A")
    }

    pub fn open_in_memory() -> Result<Archive> {
        unimplemented!("lane A")
    }

    pub fn schema_version(&self) -> Result<i64> {
        let _ = &self.conn;
        unimplemented!("lane A")
    }

    /// Insert or merge a game. Dedupe matches on `id` and on every `alternate_ids` entry in both
    /// directions. On a match the stored record keeps its id and gains missing data.
    pub fn upsert_game(&self, game: &Game) -> Result<UpsertResult> {
        let _ = game;
        unimplemented!("lane A")
    }

    pub fn get_game(&self, id: &GameId) -> Result<Option<Game>> {
        let _ = id;
        unimplemented!("lane A")
    }

    /// Resolve any known id (primary or alternate) to the stored primary id.
    pub fn resolve_id(&self, any_id: &str) -> Result<Option<GameId>> {
        let _ = any_id;
        unimplemented!("lane A")
    }

    pub fn list_games(&self, query: &GameQuery) -> Result<Vec<GameSummary>> {
        let _ = query;
        unimplemented!("lane A")
    }

    pub fn count_games(&self, query: &GameQuery) -> Result<u64> {
        let _ = query;
        unimplemented!("lane A")
    }

    pub fn set_favourite(&self, id: &GameId, favourite: bool) -> Result<()> {
        let _ = (id, favourite);
        unimplemented!("lane A")
    }

    pub fn set_tags(&self, id: &GameId, tags: &[String]) -> Result<()> {
        let _ = (id, tags);
        unimplemented!("lane A")
    }

    /// Store raw engine output. One row per (game, profile id); a deeper result replaces a
    /// shallower one for the same profile.
    pub fn put_evals(&self, evals: &GameEvals) -> Result<()> {
        let _ = evals;
        unimplemented!("lane A")
    }

    /// Deepest stored evals for a game, optionally for one profile id.
    pub fn get_evals(&self, id: &GameId, profile_id: Option<&str>) -> Result<Option<GameEvals>> {
        let _ = (id, profile_id);
        unimplemented!("lane A")
    }

    /// Store a graded analysis (replaces the previous one for the same game + profile id).
    pub fn put_analysis(&self, analysis: &GameAnalysis) -> Result<()> {
        let _ = analysis;
        unimplemented!("lane A")
    }

    /// Best stored analysis: the deepest Complete one, else the deepest Partial one.
    pub fn get_analysis(
        &self,
        id: &GameId,
        profile_id: Option<&str>,
    ) -> Result<Option<GameAnalysis>> {
        let _ = (id, profile_id);
        unimplemented!("lane A")
    }

    pub fn list_accounts(&self) -> Result<Vec<LinkedAccount>> {
        unimplemented!("lane A")
    }

    pub fn upsert_account(&self, account: &LinkedAccount) -> Result<()> {
        let _ = account;
        unimplemented!("lane A")
    }

    pub fn remove_account(&self, platform: Platform, username: &str) -> Result<()> {
        let _ = (platform, username);
        unimplemented!("lane A")
    }

    /// Settings are a flat key -> JSON value store (UI preferences, class labels, engine choice).
    pub fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let _ = key;
        unimplemented!("lane A")
    }

    pub fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        let _ = (key, value);
        unimplemented!("lane A")
    }
}
