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

/// Terminal outcome for a position with no legal moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerminalOutcome {
    Checkmate,
    Stalemate,
}

/// A position no engine (or grader) can search further: checkmate or stalemate.
pub(crate) fn is_terminal(pos: &Chess) -> bool {
    terminal_outcome(pos).is_some()
}

pub(crate) fn terminal_outcome(pos: &Chess) -> Option<TerminalOutcome> {
    if pos.is_checkmate() {
        Some(TerminalOutcome::Checkmate)
    } else if pos.is_stalemate() {
        Some(TerminalOutcome::Stalemate)
    } else {
        None
    }
}

pub(crate) fn legal_move_count(pos: &Chess) -> usize {
    pos.legal_moves().len()
}

/// Halfmove clock at or above which the 50-move draw horizon can affect search scores at
/// analysis depths (24 plies from halfmove 50 is 74 < 100, leaving generous margin).
const FIFTY_MOVE_KEY_THRESHOLD: u16 = 50;

/// Position key for evaluation reuse across transpositions, repetitions, and games.
///
/// Fullmove count never affects an evaluation, and halfmove count only matters near the 50-move
/// draw rule. Positions below the threshold share a 4-field EPD key; high-halfmove positions keep
/// their halfmove clock so draw-horizon evaluations are never conflated.
pub(crate) fn position_cache_key_from_canonical(canonical_fen: &str) -> String {
    let mut parts = canonical_fen.split_ascii_whitespace();
    let (Some(board), Some(turn), Some(castling), Some(ep)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return canonical_fen.trim().to_string();
    };
    let halfmove = parts.next();
    let include_halfmove = halfmove
        .and_then(|s| s.parse::<u16>().ok())
        .is_some_and(|clock| clock >= FIFTY_MOVE_KEY_THRESHOLD);
    if include_halfmove {
        format!("{board} {turn} {castling} {ep} {}", halfmove.unwrap_or("0"))
    } else {
        format!("{board} {turn} {castling} {ep}")
    }
}

/// Canonicalize `fen` and return its reusable position cache key.
pub fn position_cache_key(fen: &str) -> String {
    match parse(fen) {
        Ok(position) => position_cache_key_from_canonical(&to_fen(&position)),
        Err(_) => position_cache_key_from_canonical(fen.trim()),
    }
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
        assert_eq!(terminal_outcome(&mate), Some(TerminalOutcome::Checkmate));
        let stale = parse("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert!(is_terminal(&stale));
        assert_eq!(terminal_outcome(&stale), Some(TerminalOutcome::Stalemate));
        assert!(!is_terminal(&parse(START).unwrap()));
        assert_eq!(legal_move_count(&parse(START).unwrap()), 20);
    }

    #[test]
    fn position_cache_key_ignores_move_counters_below_fifty_move_horizon() {
        let a = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        let b = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 4 12";
        assert_eq!(position_cache_key(a), position_cache_key(b));
        assert_eq!(
            position_cache_key(a),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -"
        );

        let late_a = "8/8/8/8/8/5k2/4r3/6K1 w - - 60 80";
        let late_b = "8/8/8/8/8/5k2/4r3/6K1 w - - 85 92";
        assert_ne!(position_cache_key(late_a), position_cache_key(late_b));
        assert_eq!(
            position_cache_key(late_a),
            "8/8/8/8/8/5k2/4r3/6K1 w - - 60"
        );
    }
}
