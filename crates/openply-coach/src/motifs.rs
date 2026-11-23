//! Tactical motif detection on a position + line: fork, pin, skewer, discovered attack,
//! hanging piece, back-rank weakness, mate threat, trapped piece, overloaded defender,
//! promotion threat. Returns stable string ids used in `PlyAnalysis::motifs`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motif {
    pub id: &'static str,
    /// Squares involved (attacker first), for arrows.
    pub squares: Vec<String>,
}

/// Motifs created by playing `line` (UCI) from `fen`; looks at most `max_plies` deep.
pub fn detect(fen: &str, line: &[String], max_plies: usize) -> Vec<Motif> {
    let _ = (fen, line, max_plies);
    unimplemented!("lane C")
}
