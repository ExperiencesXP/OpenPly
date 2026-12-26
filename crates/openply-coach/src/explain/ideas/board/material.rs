//! What a capture leaves on the board: bishops, queens, endings and the pawns around a king.
use super::*;

pub(super) fn recognize(c: &PositionChange<'_>) -> Vec<Candidate> {
    let Some(taken) = c.played.capture() else {
        return Vec::new();
    };
    let retakes: Vec<Role> = c
        .after
        .capture_moves()
        .into_iter()
        .filter(|mv| mv.to() == c.to)
        .map(|mv| mv.role())
        .collect();
    let swap = Swap {
        taken,
        gain: capture_gain(c.before, c.played),
        shapes_pawns: shapes_pawns(c),
        retakes,
    };
    [
        bishop_pair(c, &swap),
        opposite_bishops(c, &swap),
        ending(c, &swap),
        queens_off(c, &swap),
        trade_ahead(c, &swap),
        king_cover(c, &swap),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Below a capture row about pawns, also when that row comes twice in a row and gives way a little.
const SHAPED: u8 = 42;

struct Swap {
    taken: Role,
    gain: i32,
    /// The capture row already names a doubled, isolated or passed pawn, which says more.
    shapes_pawns: bool,
    /// The pieces that can take back.
    retakes: Vec<Role>,
}

impl Swap {
    /// A capture that takes a piece outright leads as "the knight takes the bishop". These ideas
    /// name the same capture and what it changed, so they go just before it.
    fn rank(&self, quiet: u8) -> u8 {
        match (self.gain >= 3, self.shapes_pawns) {
            (true, false) => quiet + 24,
            (true, true) => quiet + 18,
            (false, false) => quiet,
            (false, true) => SHAPED,
        }
    }

    fn is_settled(&self) -> bool {
        self.retakes.is_empty()
    }
}

fn shapes_pawns(c: &PositionChange<'_>) -> bool {
    let gain = capture_gain(c.before, c.played);
    match forced_pawn_recapture(c) {
        Some(forced) => {
            !forced_recapture_clauses(&forced, !forced.must_recapture, c.perspective, c.turn)
                .is_empty()
        }
        None => !direct_capture_clauses(c, gain).is_empty(),
    }
}

fn bishop_pair(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    let (us, them) = (c.moved.color, !c.moved.color);
    let (old, b) = (c.before.board(), c.after.board());
    let left = (b.bishops() & b.by_color(them)).count();
    if swap.taken != Role::Bishop
        || !has_both_bishops(old, them)
        || left != 1
        || (c.moved.role == Role::Bishop && !swap.is_settled())
    {
        return None;
    }
    let own = (b.bishops() & b.by_color(us)).count() == 2 && has_both_bishops(b, us);
    let spans = if own {
        say(
            c,
            "bishop pair",
            &[
                "the {a} takes the bishop on {0}. {M} {m:keep|keeps} both bishops and {o} {o:have|has} only one left.",
                "with the bishop on {0} gone, only {m} still {m:have|has} the bishop pair.",
                "the {a} removes the bishop on {0}, so the bishop pair now belongs to {m} alone.",
                "taking the bishop on {0} leaves {m} with two bishops against one.",
            ],
            &[c.to],
            vec![piece(c.moved.role)],
        )
    } else {
        say(
            c,
            "bishop pair broken",
            &[
                "the {a} takes the bishop on {0} and breaks up {op} bishop pair.",
                "with the bishop on {0} gone, {o} no longer {o:have|has} the bishop pair.",
                "the {a} captures on {0}, which leaves {o} with a single bishop.",
                "taking the bishop on {0} ends {op} bishop pair.",
            ],
            &[c.to],
            vec![piece(c.moved.role)],
        )
    }?;
    Some(Candidate::new("bishop pair", swap.rank(56), spans))
}

/// One bishop each, on squares of different colours, and no knights.
fn bishops_of_opposite_colours(b: &Board, us: Color) -> Option<(Square, Square)> {
    let own = (b.bishops() & b.by_color(us)).single_square()?;
    let other = (b.bishops() & b.by_color(!us)).single_square()?;
    (b.knights().is_empty() && own.is_light() != other.is_light()).then_some((own, other))
}

fn opposite_bishops(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    let b = c.after.board();
    let us = c.moved.color;
    let (own, other) = bishops_of_opposite_colours(b, us)?;
    if !swap.is_settled()
        || b.pawns().is_empty()
        || bishops_of_opposite_colours(c.before.board(), us).is_some()
    {
        return None;
    }
    let spans = say(
        c,
        "opposite bishops",
        &[
            "after the capture on {0} the bishops on {1} and {2} are the only minor pieces left, and they run on opposite colours.",
            "the capture on {0} leaves bishops of opposite colours on {1} and {2}. Neither can ever challenge the other.",
            "the {a} captures on {0}. Each side keeps one bishop, on {1} and {2}, and they never meet on the same colour.",
            "with the exchange on {0} done, the bishop on {1} and the bishop on {2} cover squares of different colours.",
        ],
        &[c.to, own, other],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("opposite bishops", swap.rank(57), spans))
}

/// The name of an ending and what is left in it. Both sides need the same kind of piece.
fn ending_kind(b: &Board) -> Option<(&'static str, &'static str)> {
    if b.pawns().is_empty() {
        return None;
    }
    let pieces = b.occupied() & !(b.pawns() | b.kings());
    if pieces.is_empty() {
        return Some(("pawn ending", "kings and pawns"));
    }
    let both = |of: Bitboard| {
        pieces == of
            && (of & b.white()).any()
            && (of & b.white()).count() == (of & b.black()).count()
    };
    if both(b.rooks()) {
        Some(("rook ending", "kings, rooks and pawns"))
    } else if both(b.queens()) {
        Some(("queen ending", "kings, queens and pawns"))
    } else if both(b.knights()) {
        Some(("knight ending", "kings, knights and pawns"))
    } else {
        None
    }
}

fn ending(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    let (name, left) = ending_kind(c.after.board())?;
    if !swap.is_settled() || ending_kind(c.before.board()).is_some_and(|(old, _)| old == name) {
        return None;
    }
    let spans = say(
        c,
        "named ending",
        &[
            "the {a} takes the {b} on {0}, and the game is now a {c}.",
            "the capture on {0} leads into a {c}, with only {d} left.",
            "after the {a} takes on {0}, only {d} remain: a {c}.",
            "taking the {b} on {0} simplifies to a {c}.",
        ],
        &[c.to],
        vec![
            piece(c.moved.role),
            piece(swap.taken),
            word(name),
            word(left),
        ],
    )?;
    Some(Candidate::new("named ending", swap.rank(60), spans))
}

fn queens_off(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    if swap.taken != Role::Queen {
        return None;
    }
    let queens = c.after.board().queens();
    if swap.is_settled() && queens.is_empty() {
        let spans = say(
            c,
            "queens off",
            &[
                "the {a} takes the queen on {0}, and there are no queens left on the board.",
                "with the capture on {0} both queens are gone.",
                "the {a} captures the last queen on {0}. The game goes on without queens.",
                "taking on {0} leaves both sides without a queen.",
            ],
            &[c.to],
            vec![piece(c.moved.role)],
        )?;
        return Some(Candidate::new("queens off", swap.rank(58), spans));
    }
    if c.moved.role != Role::Queen
        || swap.is_settled()
        || queens.count() != 1
        || c.after
            .capture_moves()
            .iter()
            .any(|mv| mv.to() == c.to && mv.promotion() == Some(Role::Queen))
    {
        return None;
    }
    let spans = say(
        c,
        "queen trade",
        &[
            "the queen from {1} takes the queen on {0}. After a recapture the game goes on without queens.",
            "this trades the queens on {0}.",
            "the queens come off with the exchange on {0}.",
            "the queen takes on {0} and can be recaptured, which leaves no queens on the board.",
        ],
        &[c.to, c.from],
        vec![],
    )?;
    // Above the check that a queen trade often comes with.
    let rank = if swap.shapes_pawns { SHAPED } else { 66 };
    Some(Candidate::new("queens off", rank, spans))
}

fn trade_ahead(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    let lead = helpers::material_lead(c.before, c.moved.color);
    if lead < 2
        || swap.gain != 0
        || swap.is_settled()
        || swap.taken == Role::Pawn
        || helpers::value(swap.taken) != helpers::value(c.moved.role)
    {
        return None;
    }
    let spans = say(
        c,
        "trade ahead",
        &[
            "{m} {m:are|is} {c} of material ahead and {m:offer|offers} to trade the {a} for the {b} on {0}. Fewer pieces make the lead count for more.",
            "the {a} takes the {b} on {0}. An even trade suits the side that is {c} of material ahead.",
            "trading the {a} for the {b} on {0} simplifies while {m} {m:are|is} {c} of material ahead.",
            "with a lead of {c}, {m} {m:exchange|exchanges} the {a} for the {b} on {0} and {m:keep|keeps} the lead with fewer pieces left.",
        ],
        &[c.to],
        vec![
            piece(c.moved.role),
            piece(swap.taken),
            crate::replies::points(lead),
        ],
    )?;
    Some(Candidate::new("trade ahead", swap.rank(57), spans))
}

fn king_cover(c: &PositionChange<'_>, swap: &Swap) -> Option<Candidate> {
    let them = !c.moved.color;
    let b = c.after.board();
    let king = sheltered_king(b, them)?;
    let (kr, pr) = (relative_rank(them, king), relative_rank(them, c.to));
    if swap.taken != Role::Pawn
        || c.played.is_en_passant()
        || c.to.file().distance(king.file()) > 1
        || pr <= kr
        || pr > 2
        || swap.retakes.contains(&Role::Pawn)
        || non_pawn_material(b, c.moved.color) < 9
    {
        return None;
    }
    let spans = say(
        c,
        "king cover",
        &[
            "the {a} takes the pawn on {0}, which was part of the cover of the king on {1}.",
            "with the pawn on {0} gone, the king on {1} has one pawn less in front of it.",
            "the {a} captures on {0} and opens up the pawn cover of the king on {1}.",
            "taking on {0} removes a pawn that sheltered the king on {1}.",
        ],
        &[c.to, king],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("king cover", swap.rank(57), spans).mark(c.from, c.to))
}
