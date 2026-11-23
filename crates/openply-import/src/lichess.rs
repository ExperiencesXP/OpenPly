//! Lichess export API: `GET /api/games/user/{user}` as NDJSON with `pgnInJson=true`,
//! `clocks=true`, `opening=true`. Keeps `speed` as the platform speed.

use openply_core::Game;

use crate::Result;
use crate::chesscom::SyncOptions;

pub struct LichessClient {
    _private: (),
}

impl LichessClient {
    pub fn new() -> LichessClient {
        unimplemented!("lane I")
    }

    pub fn with_base_url(base: &str) -> LichessClient {
        let _ = base;
        unimplemented!("lane I")
    }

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
