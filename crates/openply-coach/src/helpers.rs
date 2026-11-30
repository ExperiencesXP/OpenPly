//! Small chess helpers shared by the coach copy: names, SAN, eval formatting and the two
//! lookups the notes need beyond the stored analysis (the opponent's punishing reply and the
//! mover's own loose piece).

use openply_core::Score;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{Chess, Color, Move, Position, Role, Square};

/// Lichess's win-percentage logistic constant (research R3 §3.3), used only to print an
/// expected-points value in the eval notation the rest of the review uses.
const LICHESS_K: f64 = 0.00368208;

pub(crate) fn piece_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

pub(crate) fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

/// The core colour as the position library states it.
pub(crate) fn shakmaty_color(color: openply_core::Color) -> Color {
    match color {
        openply_core::Color::White => Color::White,
        openply_core::Color::Black => Color::Black,
    }
}

/// UCI string of a move, standard castling encoding (`e1g1`).
pub(crate) fn uci_of(mv: Move) -> String {
    UciMove::from_standard(mv).to_string()
}

/// The SAN of `uci` in `pos`, paired with the UCI itself.
pub(crate) fn san_of(pos: &Chess, uci: &str) -> Option<(String, String)> {
    let parsed = UciMove::from_ascii(uci.as_bytes()).ok()?;
    let mv = parsed.to_move(pos).ok()?;
    let san = SanPlus::from_move(pos.clone(), mv).to_string();
    Some((san, uci.to_string()))
}

/// Engine score as the review prints it: `+1.4`, `-0.6`, `M3`, `-M2`.
pub(crate) fn score_text(score: Score) -> String {
    match score {
        Score::Cp(cp) => format_decimal(cp),
        Score::Mate(moves) if moves >= 0 => format!("M{moves}"),
        Score::Mate(moves) => format!("-M{}", -moves),
    }
}

fn format_decimal(centipawns: i32) -> String {
    let pawns = f64::from(centipawns) / 100.0;
    if centipawns > 0 {
        format!("+{pawns:.1}")
    } else {
        format!("{pawns:.1}")
    }
}

/// Expected points expressed in the eval notation, so "your score would have been +1.4" reads the
/// same as the eval bar. The inversion of the documented Lichess win-percentage curve is a display
/// convenience only; the stored EP itself is never rounded.
pub(crate) fn ep_eval_text(ep: f64) -> String {
    let ep = ep.clamp(0.001, 0.999);
    let edge = 2.0 * ep - 1.0;
    let centipawns = ((1.0 + edge) / (1.0 - edge)).ln() / LICHESS_K;
    format_decimal(centipawns.clamp(-1000.0, 1000.0).round() as i32)
}

/// The cheapest capture (or mate) the side to move has, in SAN: what "the punishment that existed"
/// names on a Miss, and what a blunder allowed.
pub(crate) fn punishing_reply(pos: &Chess) -> Option<(String, String)> {
    let punisher = pos.turn();
    let mut best: Option<(i32, Move)> = None;
    for mv in pos.legal_moves() {
        let Some(next) = pos.clone().play(mv).ok() else {
            continue;
        };
        let uci = uci_of(mv);
        if next.is_checkmate() {
            let san = san_of(pos, &uci)?.0;
            return Some((san, uci));
        }
        let Some(captured) = mv.capture() else {
            continue;
        };
        let to = mv.to();
        let defended = next
            .board()
            .attacks_to(to, punisher.other(), next.board().occupied())
            .any();
        let gain = value(captured) - if defended { value(mv.role()) } else { 0 };
        if gain > 0 && best.is_none_or(|(best_gain, _)| gain > best_gain) {
            best = Some((gain, mv));
        }
    }
    let (_, mv) = best?;
    let uci = uci_of(mv);
    let san = san_of(pos, &uci)?.0;
    Some((san, uci))
}

/// A move that mates at once for the side to move, in SAN: read off the board, so it never depends
/// on the engine's mate distance.
pub(crate) fn mating_reply(pos: &Chess) -> Option<(String, String)> {
    for mv in pos.legal_moves() {
        let Some(next) = pos.clone().play(mv).ok() else {
            continue;
        };
        if next.is_checkmate() {
            let uci = uci_of(mv);
            return san_of(pos, &uci);
        }
    }
    None
}

/// The side to move's first legal capture on `square`, in SAN: the move that takes the piece a
/// sentence just called loose.
pub(crate) fn capture_on(pos: &Chess, square: Square) -> Option<(String, String)> {
    for mv in pos.legal_moves() {
        if mv.to() != square || !mv.is_capture() {
            continue;
        }
        let uci = uci_of(mv);
        return san_of(pos, &uci);
    }
    None
}

/// A piece of `owner` that is attacked and not adequately defended after the move: the piece the
/// player just left hanging. Returns the piece, its square and the square of the cheapest attacker.
pub(crate) fn loose_piece(
    pos: &Chess,
    owner: openply_core::Color,
) -> Option<(Role, Square, Square)> {
    let owner = shakmaty_color(owner);
    let board = pos.board();
    let occupied = board.occupied();
    let mut worst: Option<(i32, Role, Square, Square)> = None;
    for (square, piece) in board.iter() {
        if piece.color != owner || value(piece.role) < 3 {
            continue;
        }
        let attackers = board.attacks_to(square, owner.other(), occupied);
        if attackers.is_empty() {
            continue;
        }
        let defenders = board.attacks_to(square, owner, occupied);
        let Some((attacker_square, attacker_role)) = attackers
            .into_iter()
            .map(|s| (s, board.role_at(s)))
            .min_by_key(|(_, role)| role.map(value).unwrap_or(100))
        else {
            continue;
        };
        let Some(attacker_role) = attacker_role else {
            continue;
        };
        let insufficient = defenders.is_empty()
            || (attackers.count() > defenders.count() && value(attacker_role) < value(piece.role));
        if !insufficient {
            continue;
        }
        let weight = value(piece.role);
        if worst.is_none_or(|(w, ..)| weight > w) {
            worst = Some((weight, piece.role, square, attacker_square));
        }
    }
    worst.map(|(_, role, square, attacker)| (role, square, attacker))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;

    fn parse(fen: &str) -> Chess {
        Fen::from_ascii(fen.as_bytes())
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap()
    }

    #[test]
    fn scores_print_like_the_review_eval() {
        assert_eq!(score_text(Score::Cp(40)), "+0.4");
        assert_eq!(score_text(Score::Cp(-120)), "-1.2");
        assert_eq!(score_text(Score::Cp(0)), "0.0");
        assert_eq!(score_text(Score::Mate(3)), "M3");
        assert_eq!(score_text(Score::Mate(-2)), "-M2");
    }

    #[test]
    fn expected_points_invert_to_the_eval_notation() {
        assert_eq!(ep_eval_text(0.5), "0.0");
        // 0.626 EP is roughly +1.4 under the Lichess curve.
        assert_eq!(ep_eval_text(0.626), "+1.4");
        assert!(ep_eval_text(0.7).starts_with('+'));
        assert!(ep_eval_text(0.3).starts_with('-'));
        // Clamped instead of overflowing into a fake mate score.
        assert_eq!(ep_eval_text(1.0), "+10.0");
    }

    #[test]
    fn san_of_a_uci_move() {
        let pos = parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(
            san_of(&pos, "g1f3"),
            Some(("Nf3".to_string(), "g1f3".to_string()))
        );
        assert_eq!(san_of(&pos, "e1e5"), None);
    }

    #[test]
    fn punishing_reply_prefers_mate_then_the_cheapest_capture() {
        // Black to move: Qxb2 is available and the b2 pawn is undefended.
        let pos = parse("4k3/8/8/8/7K/8/1P6/1q6 b - - 0 1");
        let (san, uci) = punishing_reply(&pos).expect("punishment");
        assert_eq!(uci, "b1b2");
        assert_eq!(san, "Qxb2");
    }

    #[test]
    fn loose_piece_finds_the_undefended_knight() {
        let pos = parse("4k3/8/8/8/4n3/8/8/4R1K1 w - - 0 1");
        let (role, square, attacker) =
            loose_piece(&pos, openply_core::Color::Black).expect("loose knight");
        assert_eq!(role, Role::Knight);
        assert_eq!(square.to_string(), "e4");
        assert_eq!(attacker.to_string(), "e1");
    }

    #[test]
    fn loose_piece_ignores_a_defended_piece() {
        let pos = parse("4k3/8/8/3p4/2n5/1B6/8/4K3 w - - 0 1");
        assert!(loose_piece(&pos, openply_core::Color::Black).is_none());
    }
}
