//! Compare legal replies on the two boards. Continuation moves are plain SAN:
//! only the recommended first move is playable from the current review position.

use openply_analysis::see::capture_gain;
use openply_core::MoveClass;
use shakmaty::{Position, Role};

use crate::brilliant::move_in;
use crate::copy::{self, Slots};
use crate::helpers::{san_of, takes_checker, uci_of};
use crate::ply::PlyCtx;
use crate::prose::{self, Part, Prose, piece, text, word};

/// One wording of a lesson as plain text: `{name}` takes the value paired with it.
fn tell(ctx: &PlyCtx, key: &str, pool: &[&'static str], parts: Vec<Part>) -> Prose {
    copy::fact(ctx.wording_turn(), key, pool, &Slots::default(), parts)
}

fn san(value: String) -> Prose {
    text(value).into()
}

pub(crate) fn alternative(ctx: &PlyCtx, best: &str) -> Option<Prose> {
    if ctx.mate_reply.is_none() && ctx.punish.is_none() && ctx.best_pv.get(2) != Some(&ctx.uci) {
        return None;
    }
    let candidate = move_in(&ctx.before, best)?;
    let position = ctx.before.clone().play(candidate).ok()?;

    // Check whether the very same mating attempt now has a legal answer.
    if let Some((_, attack)) = &ctx.mate_reply {
        let reply = move_in(&position, attack)?;
        let checked = position.clone().play(reply).ok()?;
        if !checked.is_check() {
            return None;
        }
        let answer = checked
            .legal_moves()
            .into_iter()
            .min_by_key(|m| (m.to() != reply.to(), m.role() != Role::King))?;
        let how = if takes_checker(&checked, answer) {
            "takes the checking piece"
        } else if answer.role() == Role::King {
            "moves the king out of check"
        } else {
            "blocks the check"
        };
        return Some(tell(
            ctx,
            "mate answered",
            &[
                "Against {a}, {b} {how} and prevents immediate mate.",
                "{a} is no longer mate, because {b} {how}.",
                "If {a}, then {b} {how}, so it is not mate.",
                "The same attack with {a} falls short: {b} {how}.",
            ],
            vec![
                ("a", san(san_of(&position, attack)?.0)),
                ("b", san(san_of(&checked, &uci_of(answer))?.0)),
                ("how", word(how)),
            ],
        ));
    }

    // The played capture may still be available after an intermediate check.
    if position.is_check()
        && let [first, reply, later, ..] = ctx.best_pv.as_slice()
        && first == best
        && later == &ctx.uci
        && let Some(victim) = move_in(&ctx.before, later)?.capture()
    {
        let next = position.clone().play(move_in(&position, reply)?).ok()?;
        if move_in(&next, later)?.capture() == Some(victim) {
            return Some(tell(
                ctx,
                "check first",
                &[
                    "Give check first. After {reply}, {take} still takes the {v}.",
                    "The check comes first, and after {reply} there is still {take}, taking the {v}.",
                    "First the check, then the capture: after {reply}, {take} takes the {v}.",
                    "The capture can wait for the check: after {reply}, {take} still wins the {v}.",
                ],
                vec![
                    ("reply", san(san_of(&position, reply)?.0)),
                    ("take", san(san_of(&next, later)?.0)),
                    ("v", prose::later(victim, ctx.to)),
                ],
            ));
        }
    }

    // A concrete recapture is more useful than merely saying a square is defended.
    let (_, attack) = ctx.punish.as_ref()?;
    let original = move_in(&ctx.after, attack)?;
    let retry = move_in(&position, attack)?;
    let victim = retry.capture()?;
    if retry.is_en_passant()
        || retry.promotion().is_some()
        || original.capture() != Some(victim)
        || capture_gain(&position, retry) > 0
    {
        return None;
    }
    let next = position.clone().play(retry).ok()?;
    let answer = next
        .legal_moves()
        .into_iter()
        .filter(|m| m.is_capture() && m.to() == retry.to())
        .find(|m| capture_gain(&next, *m) >= openply_analysis::see::role_value(victim))?;
    Some(tell(
        ctx,
        "recapture",
        &[
            "It protects the {v}. If {a}, {b} takes the {r} in return.",
            "It gives the {v} a defender: {a} is met by {b}, which takes the {r}.",
            "The {v} is protected after it: {b} answers {a} and takes the {r}.",
            "It is ready for {a}, because {b} then takes the {r} back for the {v}.",
        ],
        vec![
            ("v", prose::later(victim, retry.to())),
            ("a", san(san_of(&position, attack)?.0)),
            ("b", san(san_of(&next, &uci_of(answer))?.0)),
            ("r", piece(retry.role())),
        ],
    ))
}

/// Give a reason to remember a line, without assuming the opponent must follow it.
pub(crate) fn continuation(ctx: &PlyCtx) -> Option<Prose> {
    let [first, reply, follow, ..] = ctx.best_pv.as_slice() else {
        return None;
    };
    let (first_san, best) = ctx.best.as_ref()?;
    if first != best || (first != &ctx.uci && follow == &ctx.uci) {
        return None;
    }
    // san_line already stopped at the first illegal move. Reuse its SAN and
    // only reconstruct a position when we need to price a capture.
    let mut line = ctx.pv_text.split_whitespace();
    let reply_san = line.nth(1)?;
    let follow_san = line.next()?;
    let line_class = if first == &ctx.uci {
        Some(ctx.class)
    } else {
        ctx.best_class
    };
    let purpose = if follow_san.ends_with('#') {
        word("delivers checkmate")
    } else if follow_san.contains(['x', '=']) {
        let pos = ctx.before.clone().play(move_in(&ctx.before, first)?).ok()?;
        let response = move_in(&pos, reply)?;
        let next = pos.play(response).ok()?;
        let finish = move_in(&next, follow)?;
        if let Some(role) = finish.promotion() {
            prose::say(
                "promotes the pawn to a {p}",
                &Slots::default(),
                vec![("p", piece(role))],
            )
        } else {
            let role = finish.capture()?;
            if role == Role::Pawn || capture_gain(&next, finish) <= 0 {
                return None;
            }
            prose::say(
                "takes the {v}",
                &Slots::default(),
                vec![("v", prose::later(role, finish.to()))],
            )
        }
    } else if line_class == Some(MoveClass::Brilliant) && follow_san.ends_with('+') {
        word("gives check")
    } else {
        return None;
    };
    Some(tell(
        ctx,
        "continuation",
        &[
            "after {san}, if the reply is {reply}, {follow} {purpose}.",
            "if {san} is met by {reply}, {follow} {purpose}.",
            "look one step past {san}: after {reply}, {follow} {purpose}.",
            "should {reply} follow {san}, then {follow} {purpose}.",
            "the idea behind {san} shows after {reply}, when {follow} {purpose}.",
        ],
        vec![
            ("san", san(first_san.clone())),
            ("reply", san(reply_san.to_string())),
            ("follow", san(follow_san.to_string())),
            ("purpose", purpose),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use crate::{
        coach_notes,
        testkit::{Script, analysis_for, game_from_fen_san, plain},
    };
    use openply_core::MoveClass::{Best, Blunder, Miss};

    #[test]
    fn intermediate_check_preserves_the_capture_only_in_a_legal_line() {
        let game = game_from_fen_san(
            "test:order",
            "r1bqkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 8",
            &["Qxd8+"],
        );
        for (reply, expected) in [("e8e7", true), ("e8a1", false)] {
            let mut analysis = analysis_for(
                &game,
                &[Script::new(1, Miss, 0.75, 0.6).best("c4f7", &["c4f7", "e8e7", "d1d8"])],
            );
            analysis.plies[0].best_pv[1] = reply.into();
            let better = plain(&coach_notes(&game, &analysis)[0].better);
            assert_eq!(
                crate::testkit::says(
                    &better,
                    &["after Ke7|After Ke7", "Qxd8+", "the queen on d8"]
                ),
                expected,
                "{better}"
            );
        }
    }

    #[test]
    fn explains_the_defence_against_the_same_mating_attempt() {
        let game = game_from_fen_san(
            "test:back-rank",
            "4r1k1/5ppp/8/8/8/8/P4PPP/6K1 w - - 0 1",
            &["a3"],
        );
        let analysis = analysis_for(
            &game,
            &[Script::new(1, Blunder, 0.5, 0.0).best("h2h3", &["h2h3"])],
        );
        let better = plain(&coach_notes(&game, &analysis)[0].better);
        assert!(
            crate::testkit::says(&better, &["Re1+", "Kh2 moves the king out of check"]),
            "{better}"
        );
    }

    #[test]
    fn a_king_that_takes_something_else_does_not_take_the_checking_piece() {
        // d6 cuts the bishop off, and the king can take the knight on h2. The rook gives check.
        let fen = "1b2r1k1/8/8/3P4/8/8/P4PPn/6K1 w - - 0 1";
        let game = game_from_fen_san("test:other-capture", fen, &["a3"]);
        let analysis = analysis_for(
            &game,
            &[Script::new(1, Blunder, 0.5, 0.0).best("d5d6", &["d5d6"])],
        );
        let better = plain(&coach_notes(&game, &analysis)[0].better);
        assert!(
            crate::testkit::says(&better, &["Re1+", "Kxh2 moves the king out of check"]),
            "{better}"
        );
        let game = game_from_fen_san("test:other-capture", fen, &["d6"]);
        let analysis = analysis_for(&game, &[Script::new(1, Best, 0.5, 0.5)]);
        let note = crate::testkit::note_text(&coach_notes(&game, &analysis)[0]);
        assert!(note.contains("Kxh2"), "{note}");
        assert!(!note.contains("captures the attacker"), "{note}");
    }

    #[test]
    fn shows_the_recapture_that_makes_the_defence_work() {
        let game = game_from_fen_san(
            "test:guard",
            "3r2k1/8/8/8/3B4/8/P4PPP/4R1K1 w - - 0 1",
            &["a3", "Rxd4"],
        );
        let analysis = analysis_for(
            &game,
            &[
                Script::new(1, Blunder, 0.5, 0.1).best("e1d1", &["e1d1"]),
                Script::new(2, Best, 0.9, 0.9).best("d8d4", &["d8d4"]),
            ],
        );
        let better = plain(&coach_notes(&game, &analysis)[0].better);
        assert!(
            crate::testkit::says(&better, &["he bishop on d4", "Rxd4", "the rook"]),
            "{better}"
        );
    }

    #[test]
    fn a_successful_fork_has_a_concrete_payoff() {
        let game = game_from_fen_san("test:fork", "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1", &["Nc7+"]);
        let analysis = analysis_for(
            &game,
            &[Script::new(1, Best, 0.5, 0.5).best("d5c7", &["d5c7", "e8d7", "c7a8"])],
        );
        assert!(
            coach_notes(&game, &analysis)[0]
                .deeper
                .iter()
                .any(|row| crate::testkit::says(
                    &plain(row),
                    &["Kd7", "Nxa8 takes the rook on a8"]
                ))
        );
    }
}
