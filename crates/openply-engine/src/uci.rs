//! Pure UCI parsing. No I/O.

use openply_core::Score;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoLine {
    pub depth: Option<u16>,
    pub seldepth: Option<u16>,
    pub multipv: u16,
    pub score: Option<Score>,
    /// `lowerbound` / `upperbound` lines are reported but must not be stored as final scores.
    pub bound: Option<Bound>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub time_ms: Option<u64>,
    pub pv: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    Lower,
    Upper,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineMessage {
    Id {
        name: String,
        value: String,
    },
    Option {
        name: String,
        kind: String,
        default: Option<String>,
        min: Option<i64>,
        max: Option<i64>,
    },
    UciOk,
    ReadyOk,
    Info(InfoLine),
    BestMove {
        uci: String,
        ponder: Option<String>,
    },
    /// `info string ...` and anything unrecognized.
    Other(String),
}

pub fn parse_line(line: &str) -> EngineMessage {
    let _ = line;
    unimplemented!("lane E")
}
