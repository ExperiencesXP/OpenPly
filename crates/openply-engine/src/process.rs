//! One supervised UCI engine process.

use std::path::PathBuf;

use openply_core::PositionEval;

use crate::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    pub path: PathBuf,
    pub threads: u16,
    pub hash_mb: u32,
    /// Extra `setoption` pairs (e.g. `EvalFile`).
    pub options: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineIdentity {
    /// `id name` reported by the engine, e.g. "Stockfish 18".
    pub name: String,
    pub author: String,
    /// Hash of the network file if the engine reports one via `EvalFile`, else of the binary.
    pub weights_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchLimit {
    Depth(u16),
    MoveTimeMs(u64),
    Nodes(u64),
}

pub struct Engine {
    _private: (),
}

impl Engine {
    /// Spawn, `uci` handshake (timeout 10 s), apply threads/hash/options, `isready`.
    /// On Windows the child is created with CREATE_NO_WINDOW.
    pub async fn start(config: EngineConfig) -> Result<Engine> {
        let _ = config;
        unimplemented!("lane E")
    }

    pub fn identity(&self) -> &EngineIdentity {
        unimplemented!("lane E")
    }

    /// Analyse one position (FEN) to the limit with `multipv` lines. Scores are from the side to
    /// move. Bound-only scores are never returned as final. `ucinewgame` is NOT sent between
    /// positions of the same game, so the hash carries over (faster game analysis).
    pub async fn analyse(
        &mut self,
        fen: &str,
        limit: SearchLimit,
        multipv: u16,
    ) -> Result<PositionEval> {
        let _ = (fen, limit, multipv);
        unimplemented!("lane E")
    }

    /// Start of a new, unrelated game: `ucinewgame` + `isready`.
    pub async fn new_game(&mut self) -> Result<()> {
        unimplemented!("lane E")
    }

    /// `stop` the current search; the pending `analyse` resolves with Cancelled.
    pub fn stop(&mut self) {
        unimplemented!("lane E")
    }

    /// `quit`, then kill after 2 s.
    pub async fn shutdown(self) -> Result<()> {
        unimplemented!("lane E")
    }
}
