//! Private shakmaty helpers shared by the engine modules: FEN parsing/rendering, applying a UCI
//! move, and terminal-position detection. Nothing here talks to an engine.

use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

/// Parse a FEN into a standard-chess position.
pub(crate) fn parse(fen: &str) -> Result<Chess, String> {
    let fen = Fen::from_ascii(fen.trim().as_bytes()).map_err(|e| e.to_string())?;
    Chess::from_setup(fen.into_setup(), CastlingMode::Standard).map_err(|e| e.to_string())
}

/// Canonical FEN of a position (en-passant square emitted only when the capture is legal, which is
/// what PGNs and platforms use).
pub(crate) fn to_fen(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Apply a UCI move string to a position.
pub(crate) fn apply_uci(pos: &Chess, uci: &str) -> Result<Chess, String> {
    let parsed: UciMove = uci.parse().map_err(|_| format!("bad uci move: {uci}"))?;
    let mv = parsed
        .to_move(pos)
        .map_err(|_| format!("illegal move {uci} in {}", to_fen(pos)))?;
    pos.clone().play(mv).map_err(|e| e.to_string())
}

/// A position no engine (or grader) can search further: checkmate or stalemate.
pub(crate) fn is_terminal(pos: &Chess) -> bool {
    pos.is_checkmate() || pos.is_stalemate()
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn round_trips_the_start_position() {
        let pos = parse(START).unwrap();
        assert_eq!(to_fen(&pos), START);
    }

    #[test]
    fn applies_uci_moves() {
        let pos = parse(START).unwrap();
        let pos = apply_uci(&pos, "e2e4").unwrap();
        assert!(to_fen(&pos).starts_with("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq"));
        // Castling is rendered as a king move in UCI.
        let pos = parse("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        let castled = apply_uci(&pos, "e1g1").unwrap();
        assert!(to_fen(&castled).starts_with("r3k2r/8/8/8/8/8/8/R4RK1"));
    }

    #[test]
    fn rejects_illegal_and_malformed_moves() {
        let pos = parse(START).unwrap();
        assert!(apply_uci(&pos, "e2e5").is_err());
        assert!(apply_uci(&pos, "notamove").is_err());
    }

    #[test]
    fn rejects_bad_fens() {
        assert!(parse("not a fen").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn detects_terminal_positions() {
        // Fool's mate.
        let mate = parse("rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3").unwrap();
        assert!(is_terminal(&mate));
        let stale = parse("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert!(is_terminal(&stale));
        assert!(!is_terminal(&parse(START).unwrap()));
    }
}
