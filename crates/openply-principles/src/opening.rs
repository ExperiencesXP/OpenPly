//! The three opening principles: develop, centre, castle.
//!
//! All three look at the first eight moves of a side (or the grading's opening phase when it is
//! longer). A move is only called a violation when the grading marked it an inaccuracy or worse
//! and the board shows the specific pattern; fianchetto, hypermodern and flank set-ups stay legal.

use shakmaty::attacks::pawn_attacks;
use shakmaty::san::SanPlus;
use shakmaty::{CastlingSide, Color, File, Position, Role, Square};

use crate::board::{
    CENTRE, centre_control, centre_covered, centre_pawns, file_letter, is_home_square, no_own_pawn,
    pieces, relative_rank, role_name, threatened, undeveloped,
};
use crate::replay::Step;
use crate::text::{pieces_on, squares, violation, with_best};
use crate::{Outcome, PrincipleId};

fn own<'a, 'b>(steps: &'a [Step<'b>], side: Color) -> impl Iterator<Item = &'a Step<'b>> {
    steps.iter().filter(move |s| s.side == side)
}

/// The move leaves a rook-file, queen or already developed piece "busy" instead of developing.
pub(crate) fn develop(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side).filter(|s| s.in_opening()) {
        let board = s.before.board();
        let home = undeveloped(board, side);
        if home.is_empty() || s.mv.is_castle() {
            continue;
        }
        let (Some(from), role) = (s.mv.from(), s.mv.role()) else {
            continue;
        };
        if is_home_square(side, role, from) {
            if s.sound() {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if s.mv.is_capture()
            || s.after.is_check()
            || s.before.is_check()
            || s.best_reply_wins_material()
            || home.len() < 2
        {
            continue;
        }
        let to = s.mv.to();
        let n = home.len();
        let list = pieces_on(&home);
        let first = home[0];
        let develop_hint = format!("Develop the {} on {} first.", role_name(first.1), first.0);
        let hit = match role {
            Role::Queen if relative_rank(side, to) >= 2 => Some((
                "Queen out before the minor pieces",
                format!(
                    "{} brings the queen from {from} to {to} while {n} of 4 minor pieces still stand at home ({list}).",
                    s.label()
                ),
            )),
            Role::Knight | Role::Bishop if !threatened(board, from, side) => Some((
                "Second move with the same piece",
                format!(
                    "{} moves the {} from {from} to {to} again while {n} of 4 minor pieces still stand at home ({list}).",
                    s.label(),
                    role_name(role)
                ),
            )),
            Role::Pawn
                if matches!(from.file(), File::A | File::H)
                    && !(pawn_attacks(side, to)
                        & s.after.board().by_color(side.other())
                        & !s.after.board().pawns())
                    .any() =>
            {
                Some((
                    "Rim pawn before development",
                    format!(
                        "{} pushes the {}-pawn to {to} while {n} of 4 minor pieces still stand at home ({list}) and the pawn attacks nothing.",
                        s.label(),
                        file_letter(from)
                    ),
                ))
            }
            Role::Rook => Some((
                "Rook move before development",
                format!(
                    "{} moves the rook from {from} to {to} while {n} of 4 minor pieces still stand at home ({list}).",
                    s.label()
                ),
            )),
            _ => None,
        };
        if let Some((title, explanation)) = hit {
            let advice = with_best(
                s,
                format!("{develop_hint} Move a different piece only when something forces it."),
            );
            out.violations.push(violation(
                s,
                PrincipleId::Develop,
                severity,
                title,
                explanation,
                advice,
            ));
        }
    }
    out
}

/// Flank pawn moves (a, h; b and g unless they are the one-step fianchetto push), queen, rook and
/// king moves are the ones that can ignore the centre.
fn ignores_centre(s: &Step<'_>, side: Color) -> bool {
    let from = match s.mv.from() {
        Some(from) => from,
        None => return false,
    };
    match s.mv.role() {
        Role::Pawn => {
            let file = from.file();
            if matches!(file, File::A | File::H) {
                return true;
            }
            if matches!(file, File::B | File::G) {
                // b3 / g3 (b6 / g6): the fianchetto push is a legal system, not a flank move.
                let one_step =
                    relative_rank(side, from) == 1 && relative_rank(side, s.mv.to()) == 2;
                return !one_step;
            }
            false
        }
        Role::Queen | Role::Rook | Role::King => true,
        _ => false,
    }
}

pub(crate) fn centre(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side).filter(|s| s.in_opening()) {
        if s.mv.is_castle() {
            continue;
        }
        let before = centre_control(s.before.board(), side);
        let after = centre_control(s.after.board(), side);
        if s.sound()
            && after > before
            && matches!(
                s.mv.role(),
                Role::Pawn | Role::Knight | Role::Bishop | Role::Queen
            )
        {
            out.kept += 1;
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if s.mv.is_capture()
            || s.after.is_check()
            || s.before.is_check()
            || s.best_reply_wins_material()
        {
            continue;
        }
        if !ignores_centre(s, side) || after > before {
            continue;
        }
        let theirs = centre_control(s.after.board(), side.other());
        if after + 2 > theirs || !centre_pawns(s.after.board(), side).is_empty() {
            continue;
        }
        let from = s.mv.from().map(|f| f.to_string()).unwrap_or_default();
        let their_pawns = centre_pawns(s.after.board(), side.other());
        let holders = if their_pawns.is_empty() {
            "their pieces aim at the centre".to_string()
        } else {
            format!("their pawns hold {}", squares(&their_pawns))
        };
        let covered = centre_covered(s.after.board(), side);
        let their_covered = centre_covered(s.after.board(), side.other());
        let explanation = format!(
            "{} moves {from}-{} away from the centre: you cover {covered} of the four centre squares, they cover {their_covered}; {holders}, and none of your pawns stands on d4, e4, d5 or e5.",
            s.label(),
            s.mv.to()
        );
        let suggestion = s
            .before
            .legal_moves()
            .into_iter()
            .find(|m| m.role() == Role::Pawn && !m.is_capture() && CENTRE.contains(&m.to()))
            .map(|m| SanPlus::from_move(s.before.clone(), m).to_string());
        let advice = match suggestion {
            Some(san) => format!(
                "Claim the centre with a pawn ({san} was available) or aim a piece at it before a flank move."
            ),
            None => "Aim a piece or a pawn at d4, e4, d5 or e5 before a flank move.".to_string(),
        };
        out.violations.push(violation(
            s,
            PrincipleId::Centre,
            severity,
            "Flank move while the opponent takes the centre",
            explanation,
            with_best(s, advice),
        ));
    }
    out
}

pub(crate) fn castle(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side).filter(|s| s.in_opening()) {
        if s.mv.is_castle() {
            if s.sound() {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if s.before.is_check()
            || s.mv.is_capture()
            || s.after.is_check()
            || s.best_reply_wins_material()
        {
            continue;
        }
        let board = s.before.board();
        let queens = board.queens().count();

        // 1. A king move that throws away every remaining right while queens are on.
        if s.mv.role() == Role::King
            && queens >= 2
            && (s.before.castles().has(side, CastlingSide::KingSide)
                || s.before.castles().has(side, CastlingSide::QueenSide))
        {
            let from = s.mv.from().map(|f| f.to_string()).unwrap_or_default();
            out.violations.push(violation(
                s,
                PrincipleId::Castle,
                severity,
                "King move gives up castling",
                format!(
                    "{} moves the king from {from} to {} with both queens on the board, which ends your right to castle.",
                    s.label(),
                    s.mv.to()
                ),
                with_best(s, "Keep castling in hand and tuck the king away with it instead.".to_string()),
            ));
            continue;
        }

        // 2. Castling was legal, the pieces were out, the e-file was open, and the king stayed.
        let king_home = if side == Color::White {
            Square::E1
        } else {
            Square::E8
        };
        let castling: Vec<String> = s
            .before
            .legal_moves()
            .into_iter()
            .filter(|m| m.is_castle())
            .map(|m| SanPlus::from_move(s.before.clone(), m).to_string())
            .collect();
        if s.ply >= 9
            && board.king_of(side) == Some(king_home)
            && !castling.is_empty()
            && undeveloped(board, side).len() <= 2
            && no_own_pawn(board, side, File::E)
            && pieces(board, side.other(), Role::Rook).any()
        {
            out.violations.push(violation(
                s,
                PrincipleId::Castle,
                severity,
                "Castling was available but the king stayed",
                format!(
                    "{} leaves the king on {king_home} although {} was legal, at least two minor pieces are out and you have no pawn left on the e-file.",
                    s.label(),
                    castling.join(" or ")
                ),
                with_best(s, format!("Castle with {} before the e-file is used against the king.", castling[0])),
            ));
        }
    }
    out
}
