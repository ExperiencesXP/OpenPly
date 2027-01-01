//! Why a Blunder lost: the cause tag behind "Why the blunders happen".
//!
//! A Blunder costs material or allows mate, and the stored engine line shows how. This module finds
//! the first opponent move in that line that wins material for good, then names the way it was won
//! from the board alone. It needs no new search, and it never changes a grade.

use openply_core::{BlunderCause, Game, GameAnalysis, MoveClass, Phase, Score};
use shakmaty::uci::UciMove;
use shakmaty::{Bitboard, Board, Chess, Color, Move, Position, Role, Square, attacks};

use crate::material;
use crate::see::{is_trapped, role_value};

/// The least a piece can cost: a rook for a minor piece, in pawn units.
pub(crate) const EXCHANGE: i32 = 2;

/// The cause of a Blunder that went from `before` along `line`: the played move, then the engine's
/// best play. `mate_allowed` says the best reply forces mate.
///
/// `Other` is left for a line that is too short to read or that loses no material.
pub fn blunder_cause(
    before: &Chess,
    line: &[String],
    phase: Phase,
    mate_allowed: bool,
) -> BlunderCause {
    if mate_allowed {
        return BlunderCause::Mate;
    }
    let steps = replay(before, line);
    let [played, reply, ..] = steps.as_slice() else {
        return BlunderCause::Other;
    };
    let mover = before.turn();
    // Material given up on the way to a mate is not lost.
    if steps
        .iter()
        .any(|step| step.after.is_checkmate() && step.before.turn() == mover)
    {
        return BlunderCause::Other;
    }
    // A capture with check that gets taken back was given up, not left hanging.
    if played.mv.is_capture()
        && played.after.is_check()
        && reply.mv.to() == played.mv.to()
        && material::balance(&reply.after, mover) < material::balance(before, mover)
    {
        return BlunderCause::MiscountedExchange;
    }
    // A reply that only takes back what the move just captured is an even trade: the loss is later.
    if takes_an_undefended_piece(reply)
        && material::balance(&reply.after, mover) < material::balance(before, mover)
    {
        return BlunderCause::HungPiece;
    }
    let Some(at) = losing_move(before, &steps, mover, 1) else {
        return BlunderCause::Other;
    };
    let win = &steps[at];
    if win.mv.is_promotion() {
        return BlunderCause::AllowedPromotion;
    }
    let Some(victim) = win.mv.capture() else {
        return BlunderCause::Other;
    };
    let square = win.mv.to();
    let traded = steps
        .get(at + 1)
        .is_some_and(|next| next.mv.is_capture() && next.mv.to() == square);
    let started_by_mover = played.mv.is_capture() && played.mv.to() == square;
    if at == 1 && traded && started_by_mover {
        return BlunderCause::MiscountedExchange;
    }
    if victim == Role::Pawn {
        return if phase == Phase::Endgame {
            BlunderCause::EndgameTechnique
        } else {
            BlunderCause::LostPawn
        };
    }
    if at == 1 {
        // Losing a queen to a bishop is a hung queen even if the bishop is taken. An even swap that
        // still loses material was lost by the captures that follow.
        let outvalued = role_value(victim) > role_value(win.mv.role());
        return if traded && !outvalued {
            BlunderCause::MiscountedExchange
        } else {
            BlunderCause::HungPiece
        };
    }
    // The opponent needed a move to set the win up; that move carries the pattern.
    named_tactic(&steps[at - 2], win).unwrap_or(BlunderCause::Combination)
}

/// The played move, then the engine's best play against it. A source that stores only the best move
/// and no continuation still gives the reply.
pub(crate) fn refutation(played: &str, best_uci: Option<&str>, best_pv: &[String]) -> Vec<String> {
    let mut line = vec![played.to_string()];
    if best_pv.is_empty() {
        line.extend(best_uci.map(str::to_string));
    } else {
        line.extend(best_pv.iter().cloned());
    }
    line
}

/// Bring the causes of a stored analysis up to date without its raw evals. The line after a move is
/// the next ply's stored best line, so only the last move of a game cannot be read again.
///
/// Only `Other` is reconsidered: an analysis stored before the finer causes existed holds every
/// Blunder that was neither a mate nor an undefended piece there. Returns whether anything changed.
pub fn refresh_blunder_causes(game: &Game, analysis: &mut GameAnalysis) -> bool {
    let unexplained = |ply: &openply_core::PlyAnalysis| {
        ply.class == MoveClass::Blunder && ply.blunder_cause == Some(BlunderCause::Other)
    };
    let Some(last) = analysis.plies.iter().rposition(unexplained) else {
        return false;
    };
    let Ok(mut position) = crate::start_position(game) else {
        return false;
    };
    let mut changed = false;
    for index in 0..=last {
        let Some(mv) = game
            .moves
            .get(index)
            .filter(|record| record.uci == analysis.plies[index].uci)
            .and_then(|record| record.uci.parse::<UciMove>().ok())
            .and_then(|uci| uci.to_move(&position).ok())
        else {
            break;
        };
        if unexplained(&analysis.plies[index])
            && let Some(next) = analysis.plies.get(index + 1)
        {
            let line = refutation(
                &analysis.plies[index].uci,
                next.best_uci.as_deref(),
                &next.best_pv,
            );
            let mate_allowed = matches!(next.score_before, Score::Mate(m) if m > 0);
            let cause = blunder_cause(&position, &line, analysis.plies[index].phase, mate_allowed);
            changed |= cause != BlunderCause::Other;
            analysis.plies[index].blunder_cause = Some(cause);
        }
        position.play_unchecked(mv);
    }
    changed
}

/// One move of the line with the positions on either side of it.
pub(crate) struct Step {
    pub(crate) before: Chess,
    pub(crate) mv: Move,
    pub(crate) after: Chess,
}

/// The legal prefix of `line`, no longer than the window the material rule reads.
pub(crate) fn replay(start: &Chess, line: &[String]) -> Vec<Step> {
    let mut position = start.clone();
    let mut steps = Vec::with_capacity(material::WINDOW);
    for uci in line.iter().take(material::WINDOW) {
        let Some(mv) = uci
            .parse::<UciMove>()
            .ok()
            .and_then(|uci| uci.to_move(&position).ok())
        else {
            break;
        };
        let mut after = position.clone();
        after.play_unchecked(mv);
        steps.push(Step {
            before: position,
            mv,
            after: after.clone(),
        });
        position = after;
    }
    steps
}

/// The reply captures a piece (not just a pawn) that nothing defends.
pub(crate) fn takes_an_undefended_piece(reply: &Step) -> bool {
    let board = reply.after.board();
    reply
        .mv
        .capture()
        .is_some_and(|role| role_value(role) >= role_value(Role::Knight))
        && board
            .attacks_to(reply.mv.to(), reply.after.turn(), board.occupied())
            .is_empty()
}

/// Index of the opponent move that costs `loser`: the first that wins the exchange or more, else
/// the first that wins a pawn. Later losses follow from it. `None` when `loser` never ends an
/// exchange worse off than it already was. `first` is the opponent's first move in the line.
pub(crate) fn losing_move(
    before: &Chess,
    steps: &[Step],
    loser: Color,
    first: usize,
) -> Option<usize> {
    let start = material::balance(before, loser);
    // The loser's balance after the move at `index` and every recapture on the same square.
    let settled = |index: usize| {
        let first = steps.get(index)?;
        let recaptures = steps[index + 1..]
            .iter()
            .take_while(|next| {
                first.mv.is_capture() && next.mv.is_capture() && next.mv.to() == first.mv.to()
            })
            .count();
        Some(material::balance(&steps[index + recaptures].after, loser) - start)
    };
    let mut pawn = None;
    let mut lowest = 0;
    for index in (first..steps.len()).step_by(2) {
        // As in `material::shed`: a loss the side wins straight back elsewhere is not a loss.
        let left = settled(index)?.max(settled(index + 1).unwrap_or(i32::MIN));
        let cost = lowest - left;
        if cost >= EXCHANGE {
            return Some(index);
        }
        if cost > 0 && pawn.is_none() {
            pawn = Some(index);
        }
        lowest = lowest.min(left);
    }
    pawn
}

/// The pattern `setup` created that lets `win` take a piece one move later.
pub(crate) fn named_tactic(setup: &Step, win: &Step) -> Option<BlunderCause> {
    let board = setup.after.board();
    let victim = win.mv.to();
    let taker = win.mv.from()?;
    let landed = setup.mv.to();

    if taker == landed && is_fork(&setup.after, landed) {
        // A forking piece that could be taken lives off the second check behind it.
        let takeable = board
            .attacks_to(landed, setup.after.turn(), board.occupied())
            .any();
        return Some(if setup.after.checkers().count() > 1 && takeable {
            BlunderCause::DiscoveredAttack
        } else {
            BlunderCause::AllowedFork
        });
    }
    if taker != landed && uncovers(setup, taker, victim) {
        return Some(BlunderCause::DiscoveredAttack);
    }
    // The piece that falls has to be the one that was attacked, still on its square.
    let stood_there = board.piece_at(victim).is_some()
        && board.piece_at(victim) == win.before.board().piece_at(victim);
    if stood_there && setup.mv.is_capture() && guards(setup.before.board(), landed, victim) {
        return Some(BlunderCause::RemovedDefender);
    }
    if is_skewered(board, taker, victim) || is_pinned(board, victim) {
        return Some(BlunderCause::PinOrSkewer);
    }
    // A piece that cannot move because its king is in check is stuck, not trapped.
    if stood_there && taker == landed && !setup.after.is_check() && is_trapped(&setup.after, victim)
    {
        return Some(BlunderCause::TrappedPiece);
    }
    None
}

/// The piece on `from` attacks two targets worth taking: the king, a piece worth more than itself,
/// or a piece nothing defends.
fn is_fork(position: &Chess, from: Square) -> bool {
    let board = position.board();
    let Some(attacker) = board.piece_at(from) else {
        return false;
    };
    let them = attacker.color.other();
    let targets = board.attacks_from(from) & board.by_color(them) & !board.pawns();
    targets
        .into_iter()
        .filter(|&square| {
            board.role_at(square).is_some_and(|role| {
                role == Role::King
                    || (attacker.role != Role::King && role_value(role) > role_value(attacker.role))
                    || board.attacks_to(square, them, board.occupied()).is_empty()
            })
        })
        .count()
        >= 2
}

/// The piece on `from` defends `target`: a piece pinned to its king guards only along the pin.
fn guards(board: &Board, from: Square, target: Square) -> bool {
    let Some(piece) = board.piece_at(from) else {
        return false;
    };
    if !board.attacks_from(from).contains(target) {
        return false;
    }
    let Some(king) = board.king_of(piece.color) else {
        return true;
    };
    let sliders = board.by_color(piece.color.other()) & board.sliders();
    !sliders.into_iter().any(|slider| {
        board
            .role_at(slider)
            .is_some_and(|role| only_blocker(board, slider, role, king) == Some(from))
            && !attacks::ray(slider, king).contains(target)
    })
}

/// Moving away opened a line for the piece on `slider` onto the piece that falls, or onto the king
/// or a more valuable piece that had to be saved first.
fn uncovers(setup: &Step, slider: Square, victim: Square) -> bool {
    let (before, after) = (setup.before.board(), setup.after.board());
    let Some(piece) = after.piece_at(slider) else {
        return false;
    };
    if before.piece_at(slider) != Some(piece) {
        return false;
    }
    let opened = after.attacks_from(slider) & !before.attacks_from(slider);
    let value = after.role_at(victim).map_or(0, role_value);
    (opened & after.by_color(piece.color.other()) & !after.pawns())
        .into_iter()
        .any(|target| {
            target == victim
                || after
                    .role_at(target)
                    .is_some_and(|role| role == Role::King || role_value(role) > value)
        })
}

/// A slider on `from` attacks through a piece worth at least as much (or the king) to the piece on
/// `behind`.
fn is_skewered(board: &Board, from: Square, behind: Square) -> bool {
    let (Some(slider), Some(rear)) = (board.piece_at(from), board.piece_at(behind)) else {
        return false;
    };
    let Some(front) = only_blocker(board, from, slider.role, behind) else {
        return false;
    };
    board.piece_at(front).is_some_and(|piece| {
        piece.color == rear.color
            && piece.color != slider.color
            && (piece.role == Role::King || role_value(piece.role) >= role_value(rear.role))
    })
}

/// An enemy slider holds the piece on `square` against its king, or against a more valuable piece
/// that the slider would win.
fn is_pinned(board: &Board, square: Square) -> bool {
    let Some(victim) = board.piece_at(square) else {
        return false;
    };
    let shielded = (board.by_color(victim.color) & !board.pawns())
        .into_iter()
        .filter(|&behind| {
            board.role_at(behind).is_some_and(|role| {
                role == Role::King || role_value(role) > role_value(victim.role)
            })
        });
    let sliders = board.by_color(victim.color.other()) & board.sliders();
    let without = board.occupied().without(square);
    shielded.into_iter().any(|behind| {
        let Some(shielded_role) = board.role_at(behind) else {
            return false;
        };
        let loose = shielded_role == Role::King
            || board.attacks_to(behind, victim.color, without).is_empty();
        sliders.into_iter().any(|from| {
            board.role_at(from).is_some_and(|role| {
                only_blocker(board, from, role, behind) == Some(square)
                    && (loose || role_value(shielded_role) > role_value(role))
            })
        })
    })
}

/// The single piece between a slider and `target` on a line the slider moves along.
fn only_blocker(board: &Board, from: Square, role: Role, target: Square) -> Option<Square> {
    let reach = match role {
        Role::Bishop => attacks::bishop_attacks(from, Bitboard::EMPTY),
        Role::Rook => attacks::rook_attacks(from, Bitboard::EMPTY),
        Role::Queen => attacks::queen_attacks(from, Bitboard::EMPTY),
        _ => return None,
    };
    if !reach.contains(target) {
        return None;
    }
    (attacks::between(from, target) & board.occupied()).single_square()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;

    fn cause_in(fen: &str, line: &str, phase: Phase) -> BlunderCause {
        let position: Chess = fen
            .parse::<Fen>()
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap();
        let line: Vec<String> = line.split(' ').map(str::to_string).collect();
        assert_eq!(
            replay(&position, &line).len(),
            line.len().min(material::WINDOW),
            "the whole line is legal"
        );
        blunder_cause(&position, &line, phase, false)
    }

    fn cause(fen: &str, line: &str) -> BlunderCause {
        cause_in(fen, line, Phase::Middlegame)
    }

    // The positions come from rated amateur games, with Stockfish's refutation of the move played.

    #[test]
    fn a_fork_is_named_when_the_forking_piece_takes_a_target() {
        assert_eq!(
            cause(
                "4r1k1/pQ3pp1/3B3p/7n/8/3q3P/PP3PP1/2R3K1 w - - 0 22",
                "c1c7 d3d1 g1h2 d1d6 g2g3 h5g3 f2g3",
            ),
            BlunderCause::AllowedFork,
            "Qd1+ hits the king and the bishop"
        );
        assert_eq!(
            cause(
                "r1bqkb1r/ppp2ppp/5n2/3pn3/8/1B1P3P/PPP1NPP1/RNBQK2R b KQkq - 2 7",
                "f8c5 d3d4 c5b6 d4e5 f6e4 e1g1 d8h4",
            ),
            BlunderCause::AllowedFork,
            "a pawn forks as well as a knight does"
        );
    }

    #[test]
    fn a_name_needs_more_than_the_right_shape() {
        assert_eq!(
            cause("5r1k/6pp/8/6N1/8/1Q6/8/6K1 w - - 0 1", "b3g8 f8g8 g5f7"),
            BlunderCause::Other,
            "a queen given up for mate is not hung"
        );
        assert_eq!(
            cause(
                "6k1/5ppp/8/8/8/5N2/2B2PPP/3Q2K1 w - - 0 1",
                "c2h7 g8h7 f3g5",
            ),
            BlunderCause::MiscountedExchange,
            "a bishop given for a pawn with check is not left hanging"
        );
        assert_eq!(
            cause(
                "4k3/1pp5/8/b7/6K1/8/B7/R6n b - - 0 1",
                "b7b6 a2b3 c7c6 a1h1",
            ),
            BlunderCause::Combination,
            "the line opened onto a5, the knight on h1 was attacked before"
        );
        assert_ne!(
            cause(
                "7k/p7/8/8/1p6/2r5/1n6/Q1B4K b - - 0 1",
                "a7a6 h1g1 a6a5 c1b2",
            ),
            BlunderCause::PinOrSkewer,
            "a queen does not pin a knight to a guarded rook"
        );
        assert_ne!(
            cause(
                "4k3/p3p3/5n2/5NB1/8/8/8/4R1K1 b - - 0 1",
                "a7a6 e1e7 e8d8 g5f6",
            ),
            BlunderCause::RemovedDefender,
            "the pawn on e7 was pinned and never guarded f6"
        );
        assert_eq!(
            cause("4k3/p2N4/8/1B1n4/8/8/8/K7 b - - 0 1", "a7a6 d7f6 e8e7 f6d5"),
            BlunderCause::DiscoveredAttack,
            "only the second check stops Nxf6"
        );
    }

    #[test]
    fn a_pin_and_a_skewer_share_a_cause() {
        assert_eq!(
            cause(
                "1r6/5R1p/k7/pqp5/3p4/PP3B2/2P3PP/2K1R3 b - - 0 27",
                "a5a4 f3e2 a4b3 e2b5 a6b5 c2b3 b5c6",
            ),
            BlunderCause::PinOrSkewer,
            "Be2 pins the queen to the king"
        );
        assert_eq!(
            cause(
                "4brk1/1pq1b1p1/p6p/2pp4/1P1PpPP1/P3P2P/1B2Q3/5RRK w - - 0 31",
                "b4c5 e8b5 e2d1 b5f1 g1f1 c7c6 d1b3",
            ),
            BlunderCause::PinOrSkewer,
            "Bb5 hits the queen with the rook behind it"
        );
    }

    #[test]
    fn a_discovered_attack_is_made_by_the_piece_behind() {
        assert_eq!(
            cause(
                "1k1r3r/ppp5/2n1qN2/4p2p/6n1/P1PP1Q2/1P4PP/R1B2RK1 b - - 0 24",
                "h8f8 f6d7 e6d7 f3f8 c6d4 c1g5 d4e6",
            ),
            BlunderCause::DiscoveredAttack
        );
    }

    #[test]
    fn a_trapped_piece_has_no_safe_square() {
        assert_eq!(
            cause(
                "r1bqkbnr/pppp1ppp/2n5/3Pp3/4P3/8/PPP2PPP/RNBQKBNR b KQkq - 0 3",
                "c6d4 c2c3 g8f6 c3d4 f6e4 f1d3 f8b4",
            ),
            BlunderCause::TrappedPiece
        );
        assert_eq!(
            cause(
                "8/pp6/1p2Bn1k/6R1/5K2/1P1r4/5P2/8 w - - 4 42",
                "f4f5 d3f3 f5e5 h6g5 e6c8 f3f2 e5d6",
            ),
            BlunderCause::Combination,
            "the rook only stands still because its king is in check"
        );
    }

    #[test]
    fn taking_the_guard_first_removes_the_defender() {
        // Bxc6 bxc6 is an even trade, but the knight was guarding the bishop on e5.
        assert_eq!(
            cause(
                "4k3/1p4p1/2n5/4b3/8/5B2/4R3/4K3 b - - 0 1",
                "g7g6 f3c6 b7c6 e2e5 e8f7",
            ),
            BlunderCause::RemovedDefender,
            "the bishop was pinned all along; what changed is its guard"
        );
    }

    #[test]
    fn an_even_trade_first_does_not_make_the_later_loss_a_hung_piece() {
        // Nxd5 Qxd5 trades knights, then Qe5+ forks the king and the rook on b2.
        assert_eq!(
            cause(
                "3qk3/8/8/3n4/8/2N5/PR6/4K3 w - - 0 1",
                "c3d5 d8d5 a2a3 d5e5 e1d2 e5b2",
            ),
            BlunderCause::AllowedFork
        );
        // Taking a pawn first does not pay for the knight.
        assert_eq!(
            cause(
                "3qk3/8/8/3p4/8/2N5/PR6/4K3 w - - 0 1",
                "c3d5 d8d5 a2a3 d5e5 e1d2 e5b2",
            ),
            BlunderCause::HungPiece
        );
    }

    #[test]
    fn an_exchange_that_does_not_add_up_is_not_a_hung_piece() {
        assert_eq!(
            cause(
                "r1bq1rk1/ppp3pp/1bn5/3np3/2BP4/2P2N2/PP4PP/RNBQR1K1 w - - 2 11",
                "e1e5 c6e5 f3e5 c7c5 d1b3 c8e6 b1d2",
            ),
            BlunderCause::MiscountedExchange,
            "rook for knight, started by the mover"
        );
        assert_eq!(
            cause(
                "3rr3/k4R1p/8/pqp3B1/3p4/P4B2/1PP3PP/2KR4 b - - 0 24",
                "a7a6 g5d8 e8d8 f7b7 b5e8 b7h7 d8b8",
            ),
            BlunderCause::HungPiece,
            "a rook lost to a bishop was en prise, even if the bishop is taken"
        );
    }

    #[test]
    fn a_lost_pawn_is_endgame_technique_only_in_an_endgame() {
        let fen = "5rk1/2p5/7p/p1pR2p1/8/PP3P1P/2P3K1/8 b - - 1 28";
        let line = "f8e8 d5c5 a5a4 c5c7 e8e2 g2g3 e2e1";
        assert_eq!(cause(fen, line), BlunderCause::LostPawn);
        assert_eq!(
            cause_in(fen, line, Phase::Endgame),
            BlunderCause::EndgameTechnique
        );
    }

    #[test]
    fn a_queen_trade_on_the_way_does_not_hide_the_pawn() {
        assert_eq!(
            cause(
                "r1bqkb1r/ppp1pppp/5n2/3pP3/8/4B3/PPP1PPPP/RN1QKB1R b KQkq - 0 5",
                "f6e4 f2f3 d5d4 d1d4 d8d4 e3d4 e4g5",
            ),
            BlunderCause::LostPawn
        );
    }

    #[test]
    fn a_promotion_is_named_whether_or_not_it_captures() {
        assert_eq!(
            cause(
                "5q2/2PK4/6pk/7p/8/8/5PPP/8 b - - 15 48",
                "f8c5 c7c8q c5d4 d7c7 d4f2 c8h8 h6g5",
            ),
            BlunderCause::AllowedPromotion
        );
        assert_eq!(
            cause(
                "r1bqk2r/1pp2ppp/p3p3/4P3/1b2P3/N1p2P2/PP4PP/R2QKB1R w KQkq - 0 13",
                "d1c2 c3b2 e1e2 b2a1q c2a4 b7b5 a4b4",
            ),
            BlunderCause::AllowedPromotion
        );
    }

    #[test]
    fn mate_comes_first_and_an_unreadable_line_stays_other() {
        let start = Chess::default();
        let line = |moves: &[&str]| moves.iter().map(|m| (*m).to_string()).collect::<Vec<_>>();
        let cause =
            |moves: &[&str], mate| blunder_cause(&start, &line(moves), Phase::Opening, mate);
        assert_eq!(cause(&["f2f3"], true), BlunderCause::Mate);
        assert_eq!(cause(&["f2f3"], false), BlunderCause::Other, "no reply");
        assert_eq!(cause(&["f2f3", "a1a1"], false), BlunderCause::Other);
        assert_eq!(
            cause(&["f2f3", "e7e5", "a2a3", "d7d5"], false),
            BlunderCause::Other,
            "nothing is lost"
        );
    }

    #[test]
    fn a_source_without_a_continuation_still_gives_the_reply() {
        assert_eq!(refutation("e2e4", Some("e7e5"), &[]), ["e2e4", "e7e5"]);
        let pv = ["c7c5".to_string(), "g1f3".to_string()];
        assert_eq!(
            refutation("e2e4", Some("c7c5"), &pv),
            ["e2e4", "c7c5", "g1f3"]
        );
    }
}
