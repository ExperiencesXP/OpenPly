//! Find a usable engine binary: explicit setting, then a bundled sidecar next to the executable,
//! then common install locations and PATH (`stockfish`, `stockfish.exe`). Every candidate is
//! probed with a `uci` handshake before it is offered.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub name: String,
}

pub async fn discover(explicit: Option<&Path>, exe_dir: Option<&Path>) -> Vec<Candidate> {
    let _ = (explicit, exe_dir);
    unimplemented!("lane E")
}
