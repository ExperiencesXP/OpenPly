//! Material a move costs, read along the engine's refutation (rules `openply-grading-15`).
//!
//! An evaluation says how much worse a position got, not why. Chess.com's labels depend on the why:
//! a big loss is a Blunder when it drops material and a Mistake when it does not. This module
//! answers that one question from the stored line, so no new search is needed.

use shakmaty::uci::UciMove;
use shakmaty::{Chess, Color, Position};

/// Plies of the line that are read: the played move, then three moves each. A longer window starts
/// counting the ordinary attrition of a bad position, a shorter one misses a two-step win of a
/// piece (both measured worse on the development games).
pub(crate) const WINDOW: usize = 7;

/// A check, capture or promotion on either turn can start a forcing sequence.
/// A short or invalid line cannot establish that both moves were quiet.
pub(crate) fn quiet_reply_and_answer(after: &Chess, pv: &[String]) -> bool {
    let Some(pair) = pv.get(..2) else {
        return false;
    };
    let mut position = after.clone();
    for uci in pair {
        let Some(mv) = uci
            .parse::<UciMove>()
            .ok()
            .and_then(|u| u.to_move(&position).ok())
        else {
            return false;
        };
        if mv.capture().is_some() || mv.promotion().is_some() {
            return false;
        }
        position.play_unchecked(mv);
        if position.is_check() {
            return false;
        }
    }
    true
}

/// Net pawn units the mover is down once the exchanges started by `pv` have settled, compared with
/// `before`. `pv` starts with the played move and continues with the engine's best play.
///
/// A deficit counts only if it survives the mover's own answer: after `Rxe5` the rook is gone, but
/// if `dxe5` follows, only the difference was lost. The worst such settled balance in the window is
/// returned, zero when the mover never stays behind. `None` when the line has no reply to read.
pub fn shed(before: &Chess, pv: &[String]) -> Option<u32> {
    let mover = before.turn();
    let start = balance(before, mover);
    let mut position = before.clone();
    let mut balances = Vec::with_capacity(WINDOW);
    for uci in pv.iter().take(WINDOW) {
        let Some(next) = uci
            .parse::<UciMove>()
            .ok()
            .and_then(|uci| uci.to_move(&position).ok())
            .and_then(|mv| position.clone().play(mv).ok())
        else {
            break;
        };
        position = next;
        balances.push(balance(&position, mover) - start);
    }
    if balances.len() < 2 {
        return None;
    }
    // balances[1] is the balance after the first reply. A line that stops there has no answer.
    let worst = balances[1..]
        .windows(2)
        .map(|pair| pair[0].max(pair[1]))
        .min()
        .unwrap_or(balances[1]);
    Some(u32::try_from(-worst).unwrap_or(0))
}

/// Compare both continuations after the mover's first answer. A deficit
/// against a level alternative is fresh damage. If best play wins material
/// instead, the opponent may have offered a concrete chance to miss.
pub(crate) fn new_deficit(
    before: &Chess,
    after: &Chess,
    best: &[String],
    reply: &[String],
) -> bool {
    let mover = before.turn();
    let start = balance(before, mover);
    let settled = |board: &Chess, line: &[String], plies| {
        let mut position = board.clone();
        for uci in line.get(..plies)? {
            let mv = uci.parse::<UciMove>().ok()?.to_move(&position).ok()?;
            position.play_unchecked(mv);
        }
        Some(balance(&position, mover))
    };
    settled(after, reply, 2).is_some_and(|value| value < start)
        && settled(before, best, 3) == Some(start)
}

/// Material balance in pawn units from `side`'s point of view (kings count nothing).
pub(crate) fn balance(position: &Chess, side: Color) -> i32 {
    position
        .board()
        .iter()
        .map(|(_, piece)| {
            let value = i32::try_from(crate::material_value(piece.role)).unwrap_or(0);
            if piece.color == side { value } else { -value }
        })
        .sum()
}

/// In an exchange already under way, the best move can concede just as
/// much. Require a capture and a legal answer in both continuations before
/// comparing costs over the usual window.
pub(crate) fn shared_capture_loss(
    before: &Chess,
    after: &Chess,
    best: &[String],
    reply: &[String],
    lost: u32,
) -> bool {
    fn answered_capture(board: &Chess, line: &[String], reply_index: usize) -> bool {
        let Some(moves) = line.get(..reply_index + 2) else {
            return false;
        };
        let mut position = board.clone();
        for (i, uci) in moves.iter().enumerate() {
            let Some(mv) = uci
                .parse::<UciMove>()
                .ok()
                .and_then(|u| u.to_move(&position).ok())
            else {
                return false;
            };
            if i == reply_index && !mv.is_capture() {
                return false;
            }
            position.play_unchecked(mv);
        }
        true
    }

    answered_capture(after, reply, 0)
        && answered_capture(before, best, 1)
        && shed(before, best).is_some_and(|cost| cost >= lost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::fen::Fen;
    use shakmaty::{CastlingMode, FromSetup};

    fn shed_in(fen: &str, pv: &[&str]) -> Option<u32> {
        let setup = fen.parse::<Fen>().unwrap().into_setup();
        let position = Chess::from_setup(setup, CastlingMode::Standard).unwrap();
        let pv: Vec<String> = pv.iter().map(|m| (*m).to_string()).collect();
        shed(&position, &pv)
    }

    // White: Ke1, Qd1, Nc3. Black: Ke8, Qd8, pawn d5, pawn e6.
    const FEN: &str = "3qk3/8/4p3/3p4/8/2N5/8/3QK3 w - - 0 1";

    #[test]
    fn a_piece_taken_for_nothing_is_shed() {
        // Nxd5 exd5 and White never recaptures: a knight for a pawn.
        assert_eq!(
            shed_in(FEN, &["c3d5", "e6d5", "e1e2", "e8e7"]),
            Some(2),
            "knight for a pawn"
        );
    }

    #[test]
    fn a_deficit_the_mover_wins_back_at_once_does_not_count() {
        // Nxd5 exd5 Qxd5 Qxd5 would lose the queen, so the line stops after the recapture.
        assert_eq!(shed_in(FEN, &["c3d5", "e6d5", "d1d5"]), Some(1));
        // A plain queen trade: down nine for one ply, level after the answer.
        let trade = "3qk3/8/8/8/8/8/8/3QK3 w - - 0 1";
        assert_eq!(shed_in(trade, &["d1d8", "e8d8", "e1e2"]), Some(0));
        let offered = "3qk3/8/8/8/3Q4/4K3/8/8 w - - 0 1";
        assert_eq!(shed_in(offered, &["e3e4", "d8d4", "e4d4"]), Some(0));
    }

    #[test]
    fn a_later_loss_in_the_window_counts_and_one_beyond_it_does_not() {
        let quiet = ["e1f1", "e8f8", "f1e1", "f8e8"];
        let mut late = quiet.to_vec();
        late.extend(["c3b1", "d8a5", "d1d2", "a5d2"]);
        // The queen falls on ply eight, outside the seven that are read.
        assert_eq!(shed_in(FEN, &late), Some(0));
        assert_eq!(
            shed_in(
                FEN,
                &["d1d2", "d8a5", "e1e2", "a5c3", "e2e1", "c3d2", "e1d2"]
            ),
            Some(3)
        );
    }

    #[test]
    fn no_reply_line_means_unknown_not_zero() {
        assert_eq!(shed_in(FEN, &["c3d5"]), None);
        assert_eq!(shed_in(FEN, &[]), None);
        assert_eq!(shed_in(FEN, &["c3d5", "a1a1"]), None, "illegal reply");
    }
}
