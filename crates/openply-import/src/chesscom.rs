//! chess.com Published-Data API: `/pub/player/{user}/games/archives` then each monthly archive.
//! Serial requests only (the API rate-limits parallel requests with 429). Keeps `time_class` as
//! the platform speed, `url` as the link, `uuid`/numeric id as external id.

use openply_core::Game;

use crate::Result;

pub struct ChessComClient {
    _private: (),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOptions {
    /// Only games that started at or after this Unix ms.
    pub since_ms: Option<i64>,
    /// Stop after this many games (newest first). None = all.
    pub max_games: Option<usize>,
}

impl ChessComClient {
    pub fn new() -> ChessComClient {
        unimplemented!("lane I")
    }

    /// Override the API base URL (tests point it at a local fixture server).
    pub fn with_base_url(base: &str) -> ChessComClient {
        let _ = base;
        unimplemented!("lane I")
    }

    /// Newest-first games for `username`, calling `on_batch` after each monthly archive so the
    /// caller can store progressively.
    pub async fn fetch_games(
        &self,
        username: &str,
        options: &SyncOptions,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<usize> {
        let _ = (username, options, now_ms, on_batch);
        unimplemented!("lane I")
    }
}
