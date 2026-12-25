//! The king as a piece, once the queens are gone.
use super::*;

pub(super) fn recognize(c: &PositionChange<'_>) -> Vec<Candidate> {
    let b = c.after.board();
    if c.moved.role != Role::King
        || c.played.is_castle()
        || c.before.is_check()
        || b.queens().any()
        || non_pawn_material(b, !c.moved.color) > 8
    {
        return Vec::new();
    }
    [escort(c), centre_walk(c)].into_iter().flatten().collect()
}

fn escort(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let pawn = ordered(b.pawns() & ours(b, us), us)
        .into_iter()
        .rev()
        .find(|p| {
            c.to.distance(*p) == 1 && c.from.distance(*p) > 1 && is_front_passed_pawn(b, us, *p)
        })?;
    let spans = say(
        c,
        "king escort",
        &[
            "the king reaches {0}, next to the passed pawn on {1}.",
            "the king joins the passed pawn on {1} and can walk along with it.",
            "from {0} the king supports the passed pawn on {1}.",
            "the passed pawn on {1} now has the king on {0} at its side.",
        ],
        &[c.to, pawn],
        vec![],
    )?;
    Some(Candidate::new("king escort", 51, spans).mark(c.to, pawn))
}

fn centre_walk(c: &PositionChange<'_>) -> Option<Candidate> {
    let away = |s: Square| CENTRE.iter().map(|middle| middle.distance(s)).min();
    if away(c.to) >= away(c.from) {
        return None;
    }
    let spans = say(
        c,
        "king activity",
        &[
            "the king walks from {0} to {1}, closer to the centre. Without queens on the board it can take part.",
            "with the queens gone the king becomes a piece to use, and {1} brings it nearer to the centre.",
            "the king heads for the centre by way of {1}.",
            "the king leaves {0} for {1} and gets closer to the middle of the board.",
        ],
        &[c.from, c.to],
        vec![],
    )?;
    Some(Candidate::new("king activity", 44, spans))
}
