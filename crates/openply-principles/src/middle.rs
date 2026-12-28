//! The five principles that apply after the opening: activity, king safety, trades, rooks, pawns.
//!
//! Each rule needs two things before it speaks: the grading marked the move an inaccuracy or
//! worse, and the board shows the structural or tactical pattern the rule is about. A move whose
//! loss the grading attributes to a hung piece or a one-move tactic is left to the tactic.

use openply_analysis::see::capture_gain;
use openply_core::BlunderCause;
use shakmaty::san::SanPlus;
use shakmaty::{Color, File, Move, Position, Role, Square};

use crate::board::{
    file_letter, king_attackers, material, mobility, no_own_pawn, on_seventh, pawn_attack_set,
    pieces, relative_rank, role_name, shield, structure, threatened, value,
};
use crate::replay::Step;
use crate::text::{points, squares, violation, with_best};
use crate::{Outcome, PrincipleId};

fn own<'a, 'b>(steps: &'a [Step<'b>], side: Color) -> impl Iterator<Item = &'a Step<'b>> {
    steps.iter().filter(move |s| s.side == side && s.in_rest())
}

/// The grading explains the loss with a tactic, not with the structure. A mate, a lost pawn and an
/// endgame slip can still be the structure's fault, so they do not count.
fn tactical_loss(s: &Step<'_>) -> bool {
    s.grade.is_some_and(|g| {
        matches!(
            g.blunder_cause,
            Some(
                BlunderCause::HungPiece
                    | BlunderCause::OneMoveTactic
                    | BlunderCause::MiscountedExchange
                    | BlunderCause::AllowedFork
                    | BlunderCause::PinOrSkewer
                    | BlunderCause::DiscoveredAttack
                    | BlunderCause::TrappedPiece
                    | BlunderCause::RemovedDefender
                    | BlunderCause::Combination
                    | BlunderCause::AllowedPromotion
            )
        ) || s.best_reply_wins_material()
    })
}

// ---------------------------------------------------------------------------------------------
// Active pieces
// ---------------------------------------------------------------------------------------------

/// A quiet knight, bishop or rook move that leaves the piece with clearly less room.
pub(crate) fn activity(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side) {
        let role = s.mv.role();
        if !matches!(role, Role::Knight | Role::Bishop | Role::Rook)
            || s.mv.is_capture()
            || s.mv.is_castle()
            || s.before.is_check()
        {
            continue;
        }
        let (Some(from), to) = (s.mv.from(), s.mv.to()) else {
            continue;
        };
        let was = mobility(s.before.board(), from, side);
        let now = mobility(s.after.board(), to, side);
        if s.sound() {
            if now >= was + 2 {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if s.after.is_check()
            || tactical_loss(s)
            || now + 3 > was
            || threatened(s.before.board(), from, side)
        {
            continue;
        }
        out.violations.push(violation(
            s,
            PrincipleId::Activity,
            severity,
            "Piece loses its room",
            format!(
                "{} takes the {} from {from}, where it reached {was} safe squares, to {to}, where it reaches only {now}.",
                s.label(),
                role_name(role)
            ),
            with_best(
                s,
                format!(
                    "Keep the {} where it has room, or put it on a square with more than {now} exits.",
                    role_name(role)
                ),
            ),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// King safety
// ---------------------------------------------------------------------------------------------

/// A pawn or king move that removes part of the shelter while enemy pieces already aim at the
/// king's neighbourhood and the enemy queen is still on the board.
pub(crate) fn king_safety(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side) {
        let board_before = s.before.board();
        let board_after = s.after.board();
        if pieces(board_after, side.other(), Role::Queen).is_empty()
            || board_before.king_of(side).is_none()
            || s.mv.is_castle()
        {
            continue;
        }
        let king_rank = board_before
            .king_of(side)
            .map_or(0, |k| relative_rank(side, k));
        if king_rank > 2 {
            continue; // a king far from its back rank is an endgame or a walk: out of scope
        }
        let attackers_before = king_attackers(board_before, side);
        let attackers_after = king_attackers(board_after, side);
        let shield_before = shield(board_before, side);
        let shield_after = shield(board_after, side);
        if s.sound() {
            if attackers_before.len() >= 2 && shield_after.len() >= shield_before.len() {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        let removes_shield = matches!(s.mv.role(), Role::Pawn | Role::King)
            && !s.mv.is_capture()
            && shield_after.len() < shield_before.len();
        if !removes_shield || s.before.is_check() || attackers_after.len() < 2 || tactical_loss(s) {
            continue;
        }
        let king = board_after
            .king_of(side)
            .map_or_else(String::new, |k| k.to_string());
        let aimed: Vec<String> = attackers_after
            .iter()
            .map(|(sq, role)| format!("{} on {sq}", role_name(*role)))
            .collect();
        let moved =
            s.mv.from()
                .map(|f| format!("{f}-{}", s.mv.to()))
                .unwrap_or_default();
        out.violations.push(violation(
            s,
            PrincipleId::KingSafety,
            severity,
            "Shelter removed under pressure",
            format!(
                "{} ({moved}) leaves {} of the {} shield pawns in front of the king on {king} while the enemy {} already aim at it.",
                s.label(),
                shield_after.len(),
                shield_before.len(),
                crate::text::join_and(&aimed)
            ),
            with_best(
                s,
                "Keep the pawns in front of the king while enemy pieces aim at it, or trade the attackers first.".to_string(),
            ),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Trades
// ---------------------------------------------------------------------------------------------

fn is_recapture(steps: &[Step<'_>], s: &Step<'_>) -> bool {
    s.ply
        .checked_sub(2)
        .and_then(|i| steps.get(i as usize))
        .is_some_and(|prev| prev.mv.is_capture() && prev.mv.to() == s.mv.to())
}

/// Exchanges judged with static exchange evaluation: a capture that loses material, and an even
/// trade of pieces while the side is behind. Recaptures and pawn captures are never reported.
pub(crate) fn trades(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side) {
        if !s.mv.is_capture() || s.mv.is_en_passant() {
            continue;
        }
        let recapture = is_recapture(steps, s);
        if s.sound() {
            out.kept += 1;
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if recapture || s.mv.role() == Role::Pawn || s.before.is_check() {
            continue;
        }
        let gain = capture_gain(&s.before, s.mv);
        let captured = s.mv.capture().unwrap_or(Role::Pawn);
        let behind = material(s.before.board(), side) - material(s.before.board(), side.other());
        let from = s.mv.from().map(|f| f.to_string()).unwrap_or_default();
        let to = s.mv.to();
        let mover = role_name(s.mv.role());
        let (title, explanation, advice) = if gain < 0 {
            (
                "Capture that loses material",
                format!(
                    "{} takes the {} on {to} with the {mover} from {from}, but the exchange on {to} loses {} once they recapture.",
                    s.label(),
                    role_name(captured),
                    points(-gain)
                ),
                "Count attackers and defenders on the square before you capture.".to_string(),
            )
        } else if gain == 0 && behind <= -2 && value(captured) >= 3 {
            (
                "Trading down while behind",
                format!(
                    "{} trades the {mover} for a {} on {to} (an even exchange) while you are {} behind in material.",
                    s.label(),
                    role_name(captured),
                    points(-behind)
                ),
                "When you are behind, keep pieces on: trades make the extra material count more."
                    .to_string(),
            )
        } else {
            continue;
        };
        out.violations.push(violation(
            s,
            PrincipleId::Trades,
            severity,
            title,
            explanation,
            with_best(s, advice),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Rooks
// ---------------------------------------------------------------------------------------------

fn rook_target(s: &Step<'_>, side: Color) -> Option<(Move, File)> {
    let from = s.mv.from()?;
    let board = s.before.board();
    let enemy_pawns = pawn_attack_set(board, side.other());
    s.before
        .legal_moves()
        .into_iter()
        .filter(|m| m.role() == Role::Rook && m.from() == Some(from) && !m.is_capture())
        .filter(|m| {
            let to = m.to();
            no_own_pawn(board, side, to.file())
                && !enemy_pawns.contains(to)
                && !board.attacks_to(to, side.other(), board.occupied()).any()
        })
        .map(|m| (m, m.to().file()))
        .next()
}

/// A quiet rook move onto a file blocked by the side's own pawn, while a file without its own
/// pawns could have been used safely.
pub(crate) fn rooks(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side) {
        if s.mv.role() != Role::Rook || s.mv.is_capture() || s.before.is_check() {
            continue;
        }
        let (Some(from), to) = (s.mv.from(), s.mv.to()) else {
            continue;
        };
        let board_after = s.after.board();
        let open_now = no_own_pawn(board_after, side, to.file());
        if s.sound() {
            if open_now && from.file() != to.file() {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if open_now
            || s.after.is_check()
            || on_seventh(side, to)
            || tactical_loss(s)
            || threatened(s.before.board(), from, side)
        {
            continue;
        }
        let Some((alt, file)) = rook_target(s, side) else {
            continue;
        };
        let blocker = pieces(board_after, side, Role::Pawn)
            .into_iter()
            .filter(|p| p.file() == to.file())
            .min_by_key(|p| p.rank().distance(to.rank()))
            .map(|p| p.to_string())
            .unwrap_or_default();
        let alt_san = SanPlus::from_move(s.before.clone(), alt).to_string();
        let kind = if crate::board::fully_open(board_after, file) {
            "open"
        } else {
            "half-open"
        };
        out.violations.push(violation(
            s,
            PrincipleId::Rooks,
            severity,
            "Rook on a closed file",
            format!(
                "{} puts the rook on the {}-file, where your own pawn on {blocker} blocks it, although the {kind} {}-file was available ({alt_san}).",
                s.label(),
                file_letter(to),
                (b'a' + u32::from(file) as u8) as char
            ),
            with_best(
                s,
                format!("Aim the rook at a file without your own pawns, such as {alt_san}."),
            ),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Pawns
// ---------------------------------------------------------------------------------------------

/// A pawn move or capture that creates a new isolated pawn, new doubled pawns or a new pawn
/// island. Pawn moves that improve the chain or phalanx count as followed.
pub(crate) fn pawns(steps: &[Step<'_>], side: Color) -> Outcome {
    let mut out = Outcome::default();
    for s in own(steps, side) {
        if s.mv.role() != Role::Pawn || s.mv.promotion().is_some() {
            continue;
        }
        let before = structure(s.before.board(), side);
        let after = structure(s.after.board(), side);
        let worse_isolated = after.isolated.len() > before.isolated.len();
        let worse_doubled = after.doubled.len() > before.doubled.len();
        let worse_islands = after.islands > before.islands;
        let worse = worse_isolated || worse_doubled || worse_islands;
        if s.sound() {
            let better = after.supported > before.supported
                || after.islands < before.islands
                || after.isolated.len() < before.isolated.len()
                || !after.isolated.contains(&s.mv.to());
            if !worse && better {
                out.kept += 1;
            }
            continue;
        }
        let Some(severity) = s.lossy() else { continue };
        if !worse || tactical_loss(s) || s.before.is_check() {
            continue;
        }
        let (title, detail) = if worse_doubled {
            let new: Vec<Square> = after
                .doubled
                .iter()
                .copied()
                .filter(|q| !before.doubled.contains(q))
                .collect();
            (
                "Doubled pawns",
                format!(
                    "doubles your pawns on the {}-file ({})",
                    file_letter(new[0]),
                    squares(&new)
                ),
            )
        } else if worse_isolated {
            let new: Vec<Square> = after
                .isolated
                .iter()
                .copied()
                .filter(|q| !before.isolated.contains(q))
                .collect();
            (
                "Isolated pawn",
                format!(
                    "leaves a pawn on {} with no friendly pawn on a neighbouring file",
                    squares(&new)
                ),
            )
        } else {
            (
                "Pawns split into more islands",
                format!(
                    "splits your pawns into {} islands (it was {})",
                    after.islands, before.islands
                ),
            )
        };
        out.violations.push(violation(
            s,
            PrincipleId::Pawns,
            severity,
            title,
            format!("{} {detail}.", s.label()),
            with_best(
                s,
                "Keep pawns side by side or in a chain unless the exchange wins something concrete."
                    .to_string(),
            ),
        ));
    }
    out
}
