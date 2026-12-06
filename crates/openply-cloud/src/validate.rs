//! Checks on what a cloud provider answered, before it can seed local analysis.
//!
//! A cloud answer is remote data: it is only used when it describes the position that was asked
//! for, and only the legal prefix of each principal variation is kept. A provider (or anything
//! between it and us) that answers for another position, or with moves that cannot be played,
//! must not be able to put a bogus "best move" into a review.

use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

/// Deepest search depth a cloud answer may claim. Stockfish cannot search past `MAX_PLY` (246),
/// and Lichess's deepest stored entries (mates) report 245; anything larger is not a real depth.
pub const MAX_CLOUD_DEPTH: u32 = 250;

/// A standard-chess position from a FEN, or `None`.
pub(crate) fn position(fen: &str) -> Option<Chess> {
    let parsed = Fen::from_ascii(fen.trim().as_bytes()).ok()?;
    parsed.into_position(CastlingMode::Standard).ok()
}

/// The FEN fields that identify a position (board, side to move, castling rights and a *legal*
/// en-passant square). Move counters and an unusable en-passant square are ignored: providers
/// normalise both differently (Lichess echoes `g3` where no capture is possible).
fn identity(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal)
        .to_string()
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ")
}

/// True when both FENs describe the same position (see [`identity`]).
pub(crate) fn same_position(asked: &Chess, answered_fen: &str) -> bool {
    position(answered_fen).is_some_and(|answered| identity(asked) == identity(&answered))
}

/// How many leading moves of `moves` are legal UCI moves when played from `pos` in order.
pub(crate) fn legal_prefix(pos: &Chess, moves: &[String]) -> usize {
    let mut current = pos.clone();
    for (index, token) in moves.iter().enumerate() {
        let Ok(uci) = token.parse::<UciMove>() else {
            return index;
        };
        let Ok(mv) = uci.to_move(&current) else {
            return index;
        };
        current.play_unchecked(mv);
    }
    moves.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn legal_prefix_stops_at_the_first_illegal_move() {
        let pos = position(START).unwrap();
        let moves: Vec<String> = ["e2e4", "e7e5", "e1e3", "g1f3"]
            .iter()
            .map(|m| m.to_string())
            .collect();
        assert_eq!(legal_prefix(&pos, &moves), 2);
        assert_eq!(legal_prefix(&pos, &["junk".to_string()]), 0);
        assert_eq!(legal_prefix(&pos, &[]), 0);
    }

    #[test]
    fn king_to_rook_castling_is_legal() {
        // Lichess writes castling as the king taking its rook (`e1h1`).
        let pos =
            position("r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 3 3").unwrap();
        assert_eq!(legal_prefix(&pos, &["e1h1".to_string()]), 1);
        assert_eq!(legal_prefix(&pos, &["e1g1".to_string()]), 1);
    }

    #[test]
    fn positions_compare_without_counters_or_an_unusable_en_passant_square() {
        let asked =
            position("rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2").unwrap();
        assert!(same_position(
            &asked,
            "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2"
        ));
        assert!(same_position(
            &asked,
            "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 7 40"
        ));
        assert!(!same_position(&asked, START));
        assert!(!same_position(&asked, "not a fen"));
    }
}
