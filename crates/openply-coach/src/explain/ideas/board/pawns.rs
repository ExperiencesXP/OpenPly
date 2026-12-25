//! What a pawn move opens, covers and takes away.
use super::*;

pub(super) fn recognize(c: &PositionChange<'_>) -> Vec<Candidate> {
    if c.moved.role != Role::Pawn {
        return Vec::new();
    }
    let mut list = Vec::new();
    list.extend(open_diagonal(c));
    if c.played.is_capture() || is_lost_on(c.after, c.to) {
        return list;
    }
    list.extend(luft(c));
    list.extend(pawn_storm(c));
    list.extend(denied_square(c));
    list.extend(space(c));
    list.extend(pawn_support(c));
    list.extend(push_support(c));
    list
}

fn guarded_by_pawns(b: &Board, side: Color, sq: Square) -> bool {
    (b.attacks_to(sq, side, b.occupied()) & b.pawns()).any()
}

fn open_diagonal(c: &PositionChange<'_>) -> Option<Candidate> {
    // Those say what the pawn is for; the diagonal is the smaller point.
    if center_pawn_idea(c).is_some() || fianchetto_idea(c).is_some() {
        return None;
    }
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let (bishop, before, after) = ordered(b.bishops() & ours(b, us), us)
        .into_iter()
        .filter(|&s| old.attacks_from(s).contains(c.from))
        .map(|s| (s, reach(old, s), reach(b, s)))
        .filter(|(_, before, after)| *after >= before + 2)
        .max_by_key(|(_, before, after)| after - before)?;
    let spans = say(
        c,
        "open diagonal",
        &[
            "moving the pawn from {0} opens a diagonal for the bishop on {1}. It now reaches {a}, up from {b}.",
            "the pawn leaves {0} and lets the bishop on {1} out: {a} instead of {b}.",
            "the bishop on {1} gets a longer diagonal now that {0} is clear, with {a} to choose from.",
            "with the pawn gone from {0}, the bishop on {1} reaches {a}.",
        ],
        &[c.from, bishop],
        vec![squares_word(after), squares_word(before)],
    )?;
    Some(Candidate::new("open diagonal", 38, spans).mark(bishop, c.from))
}

/// Squares in front of a king on its first rank that it could step to if it were checked there.
fn flights(b: &Board, us: Color, king: Square) -> Bitboard {
    let without = b.occupied() ^ Bitboard::from(king);
    let second = Bitboard::from_rank(us.relative_rank(Rank::Second));
    (shakmaty::attacks::king_attacks(king) & second & !ours(b, us))
        .into_iter()
        .filter(|s| b.attacks_to(*s, !us, without).is_empty())
        .collect()
}

fn luft(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let king = sheltered_king(b, us).filter(|k| relative_rank(us, *k) == 0)?;
    if c.before.castles().has_color(us)
        || (b.by_color(!us) & (b.queens() | b.rooks())).is_empty()
        || flights(old, us, king).any()
    {
        return None;
    }
    let exit = flights(b, us, king).first()?;
    let spans = say(
        c,
        "luft",
        &[
            "this gives the king on {0} an escape square on {1}, so the back rank is less of a worry.",
            "the pawn move makes room for the king: {1} is now open to it if a check comes along the back rank.",
            "the king on {0} had no way off the back rank. Now it has {1}.",
            "a little air for the king on {0}. It can step up to {1} when it needs to.",
        ],
        &[king, exit],
        vec![],
    )?;
    Some(Candidate::new("luft", 49, spans).mark(king, exit))
}

fn pawn_storm(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let king = sheltered_king(b, !us)?;
    let own = b.king_of(us)?;
    if c.after.castles().has_color(!us)
        || relative_rank(us, c.to) < 3
        || c.to.file().distance(king.file()) > 1
        || own.file().distance(c.to.file()) < 3
        || (b.queens() & ours(b, us)).is_empty()
    {
        return None;
    }
    let spans = say(
        c,
        "pawn storm",
        &[
            "the pawn on {0} marches towards the king on {1}, while the king on {2} stands far from it.",
            "a pawn storm: the pawn reaches {0} and heads for the king on {1}.",
            "the pawn advances to {0} against the king on {1}. It is not one of the pawns around the king on {2}.",
            "the pawn goes to {0} to open lines against the king on {1}.",
        ],
        &[c.to, king, own],
        vec![],
    )?;
    Some(Candidate::new("pawn storm", 50, spans).mark(c.to, king))
}

/// A square a knight or bishop could safely go to before, and where the pawn now takes it.
fn denied_square(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let earlier = c.before.clone().swap_turn().ok()?;
    let safe_step = |pos: &Chess, from: Square, to: Square| -> Option<bool> {
        let mv = pos
            .legal_moves()
            .into_iter()
            .find(|mv| mv.from() == Some(from) && mv.to() == to && !mv.is_capture())?;
        let then = pos.clone().play(mv).ok()?;
        Some(!is_lost_on(&then, to))
    };
    let minors = ordered(b.by_color(!us) & (b.knights() | b.bishops()), us);
    let squares = b.attacks_from(c.to) & !b.occupied();
    let (denied, piece) = ordered(squares, us)
        .into_iter()
        .filter(|s| relative_rank(!us, *s) >= 3 && !guarded_by_pawns(old, us, *s))
        .flat_map(|s| minors.iter().map(move |m| (s, *m)))
        .find(|(s, m)| {
            safe_step(&earlier, *m, *s) == Some(true) && safe_step(c.after, *m, *s) == Some(false)
        })?;
    let spans = say(
        c,
        "denied square",
        &[
            "the pawn on {0} takes the square {1} away from the {a} on {2}.",
            "with the pawn on {0} covering {1}, the {a} on {2} can no longer settle there.",
            "the pawn goes to {0} and keeps the {a} on {2} out of {1}.",
            "{1} was open to the {a} on {2}. The pawn on {0} now guards it.",
        ],
        &[c.to, denied, piece],
        vec![prose::piece(b.role_at(piece)?)],
    )?;
    Some(Candidate::new("denied square", 43, spans).mark(c.to, denied))
}

fn space(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    if !(4..=5).contains(&relative_rank(us, c.to))
        || !matches!(c.to.file(), File::C | File::D | File::E | File::F)
    {
        return None;
    }
    let support = ordered(b.attacks_to(c.to, us, b.occupied()) & b.pawns(), us)
        .into_iter()
        .next()?;
    let [left, right] = ordered(b.attacks_from(c.to), us)[..] else {
        return None;
    };
    let spans = say(
        c,
        "space",
        &[
            "the pawn gains space on {0}. The pawn on {1} supports it, and it covers {2} and {3}.",
            "with the pawn on {0}, {m} {m:claim|claims} more room and {m:control|controls} {2} and {3}.",
            "the pawn pushes on to {0}, backed by the pawn on {1}, and takes space.",
            "the pawn advances into the other half on {0}, where it covers {2} and {3}.",
        ],
        &[c.to, support, left, right],
        vec![],
    )?;
    Some(Candidate::new("space", 45, spans).mark(support, c.to))
}

fn pawn_support(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let front = ordered(b.attacks_from(c.to) & b.pawns() & ours(b, us), us)
        .into_iter()
        .find(|s| relative_rank(us, *s) >= 3 && !guarded_by_pawns(c.before.board(), us, *s))?;
    let spans = say(
        c,
        "pawn support",
        &[
            "the pawn on {0} backs up the pawn on {1}.",
            "the pawn on {1} now has a pawn behind it, on {0}.",
            "the pawn goes to {0} to support its neighbour on {1}.",
            "the pawns on {0} and {1} form a chain, with {0} holding {1}.",
        ],
        &[c.to, front],
        vec![],
    )?;
    Some(Candidate::new("pawn support", 43, spans).mark(c.to, front))
}

/// A central square that a neighbouring pawn can step to, and that no pawn covered before.
fn push_support(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let next = c.after.clone().swap_turn().ok()?;
    let mut pushes: Vec<(Square, Square)> = next
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.role() == Role::Pawn && !mv.is_capture())
        .filter_map(|mv| Some((mv.from()?, mv.to())))
        .filter(|(_, to)| {
            b.attacks_from(c.to).contains(*to)
                && (3..=4).contains(&relative_rank(us, *to))
                && matches!(to.file(), File::C | File::D | File::E | File::F)
                && !guarded_by_pawns(old, us, *to)
        })
        .collect();
    pushes.sort_by_key(|(from, to)| (!centre().contains(*to), from.file()));
    let (from, to) = *pushes.first()?;
    let spans = say(
        c,
        "push support",
        &[
            "the pawn on {0} covers {2} and supports a later push of the pawn from {1}.",
            "with {2} now covered from {0}, the pawn on {1} can think about advancing there.",
            "the pawn move to {0} gets {2} ready for the pawn on {1}.",
            "the pawn on {0} guards {2}, where the pawn on {1} may want to go next.",
        ],
        &[c.to, from, to],
        vec![],
    )?;
    Some(Candidate::new("push support", 34, spans).mark(from, to))
}
