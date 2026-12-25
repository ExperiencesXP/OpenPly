//! What a piece does from its new square.
use super::*;
use shakmaty::CastlingSide;

pub(super) fn recognize(c: &PositionChange<'_>) -> Vec<Candidate> {
    let mut list = Vec::new();
    list.extend(connected_rooks(c));
    list.extend(unpin(c));
    list.extend(castling_path(c));
    if c.played.is_castle() {
        return list;
    }
    list.extend(trade_offer(c));
    // The king cannot stand on a square where it can be taken.
    let lost = is_lost_on(c.after, c.to);
    if !lost {
        list.extend(protects(c));
        list.extend(first_defender(c));
        list.extend(reinforces(c));
    }
    if c.moved.role == Role::Pawn || has_sound_capture_on(c.after, c.to) {
        return list;
    }
    list.extend(pawn_target(c));
    list.extend(blockade(c));
    if c.moved.role != Role::King {
        list.extend(battery(c));
        list.extend(rook_lift(c));
        list.extend(king_pressure(c));
        list.extend(centralised(c));
        list.extend(knight_route(c));
        list.extend(new_squares(c));
        list.extend(way_cleared(c));
    }
    list
}

/// What the moved piece covers now and did not cover before.
fn fresh(c: &PositionChange<'_>) -> Bitboard {
    c.after.board().attacks_from(c.to) & !c.before.board().attacks_from(c.from)
}

pub(super) fn linked_rooks(b: &Board, us: Color) -> Option<(Square, Square)> {
    let home = Bitboard::from_rank(us.relative_rank(Rank::First));
    let rooks = b.rooks() & ours(b, us) & home;
    let (first, last) = (rooks.first()?, rooks.last()?);
    b.attacks_from(first)
        .contains(last)
        .then_some((first, last))
}

fn connected_rooks(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (a, b) = linked_rooks(c.after.board(), us)?;
    if linked_rooks(c.before.board(), us).is_some() {
        return None;
    }
    let spans = if c.played.is_castle() {
        say(
            c,
            "castling connects",
            &[
                "castling brings the king to {2} and connects the rooks on {0} and {1}.",
                "after castling, nothing stands between the rooks on {0} and {1}.",
                "the king goes to {2} and the rooks on {0} and {1} now protect each other.",
                "castling links the rooks on {0} and {1} along the back rank.",
            ],
            &[a, b, c.to],
            vec![],
        )
    } else {
        say(
            c,
            "connected rooks",
            &[
                "this connects the rooks on {0} and {1}.",
                "the back rank is clear between {0} and {1}, so the rooks now protect each other.",
                "with the {a} on {2}, nothing stands between the rooks on {0} and {1}.",
                "the {a} move links the rooks on {0} and {1}.",
            ],
            &[a, b, c.to],
            vec![piece(c.moved.role)],
        )
    }?;
    Some(Candidate::new("connected rooks", 39, spans).mark(a, b))
}

/// What a capturing piece does besides capturing comes after the capture itself.
fn beside_capture(c: &PositionChange<'_>, rank: u8) -> u8 {
    if c.played.is_capture() {
        rank.min(48)
    } else {
        rank
    }
}

/// The last piece between the king and a rook that may still castle has moved away.
fn castling_path(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    if matches!(c.moved.role, Role::King | Role::Rook | Role::Pawn) || fianchetto_idea(c).is_some()
    {
        return None;
    }
    let (old, b) = (c.before.board(), c.after.board());
    let (side, rook) = [CastlingSide::KingSide, CastlingSide::QueenSide]
        .into_iter()
        .find_map(|side| {
            let rook = c.after.castles().rook(us, side)?;
            let path = c.after.castles().path(us, side);
            ((path & old.occupied()) == Bitboard::from(c.from) && (path & b.occupied()).is_empty())
                .then_some((side, rook))
        })?;
    let king = b.king_of(us)?;
    let wing = if side == CastlingSide::KingSide {
        "kingside"
    } else {
        "queenside"
    };
    let spans = say(
        c,
        "castling path",
        &[
            "the {a} leaves {0} and clears the {b} for castling.",
            "nothing stands between the king on {1} and the rook on {2} any more, so the {b} is clear for castling.",
            "with the {a} off {0}, the squares between the king on {1} and the rook on {2} are free.",
            "the {a} was the last piece between the king on {1} and the rook on {2}.",
        ],
        &[c.from, king, rook],
        vec![piece(c.moved.role), word(wing)],
    )?;
    Some(Candidate::new("castling path", 42, spans).mark(king, rook))
}

/// Pieces of `side` that may not leave their line because of the king behind them, each with the
/// piece that pins it.
pub(super) fn pins(b: &Board, side: Color) -> Vec<(Square, Square)> {
    let Some(king) = b.king_of(side) else {
        return Vec::new();
    };
    let sliders = b.by_color(!side) & (b.queens() | b.rooks() | b.bishops());
    ordered(sliders, side)
        .into_iter()
        .filter_map(|from| {
            let held = (shakmaty::attacks::between(king, from) & b.occupied()).single_square()?;
            let sees = b.attacks_from(from).contains(held);
            let through = b
                .attacks_to(king, !side, b.occupied() ^ Bitboard::from(held))
                .contains(from);
            (b.color_at(held) == Some(side) && sees && through).then_some((held, from))
        })
        .collect()
}

fn unpin(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let now = pins(b, us);
    let (held, by) = pins(old, us).into_iter().find(|(held, by)| {
        b.piece_at(*held) == old.piece_at(*held)
            && b.piece_at(*by) == old.piece_at(*by)
            && old.role_at(*held) != Some(Role::Pawn)
            && now.iter().all(|(sq, _)| sq != held)
    })?;
    let spans = say(
        c,
        "unpin",
        &[
            "this frees the {a} on {0} from the pin by the {b} on {1}.",
            "the {a} on {0} is no longer pinned by the {b} on {1}.",
            "the {b} on {1} had the {a} on {0} pinned to the king. That pin is over.",
            "the {a} on {0} can move again, because the {b} on {1} no longer pins it to the king.",
        ],
        &[held, by],
        vec![piece(b.role_at(held)?), piece(b.role_at(by)?)],
    )?;
    Some(Candidate::new("unpin", 57, spans).mark(by, held))
}

/// The moved piece and one of the same worth can now take each other, and neither wins anything.
fn trade_offer(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.played.is_capture()
        || matches!(c.moved.role, Role::Pawn | Role::King)
        || is_lost_on(c.after, c.to)
    {
        return None;
    }
    let b = c.after.board();
    let us = c.moved.color;
    let back = c.after.clone().swap_turn().ok()?;
    let even = |pos: &Chess, from: Square, to: Square| {
        pos.capture_moves()
            .into_iter()
            .any(|mv| mv.from() == Some(from) && mv.to() == to && capture_gain(pos, mv) == 0)
    };
    let other = ordered(fresh(c) & b.by_color(!us), us)
        .into_iter()
        .find(|&s| {
            b.role_at(s)
                .is_some_and(|r| helpers::value(r) == helpers::value(c.moved.role))
                && even(c.after, s, c.to)
                && even(&back, c.to, s)
        })?;
    let spans = say(
        c,
        "trade offer",
        &[
            "the {a} on {0} offers a trade with the {b} on {1}.",
            "the {a} goes to {0} to face the {b} on {1}. Either side can now trade.",
            "from {0} the {a} challenges the {b} on {1} to an exchange.",
            "the {a} on {0} and the {b} on {1} can now take each other, an even trade.",
        ],
        &[c.to, other],
        vec![piece(c.moved.role), piece(b.role_at(other)?)],
    )?;
    Some(Candidate::new("trade offer", 45, spans).mark(c.to, other))
}

/// The other side's best capture on `target`, if it wins material.
fn winning_attacker(pos: &Chess, target: Square) -> Option<Square> {
    pos.capture_moves()
        .into_iter()
        .filter(|mv| mv.to() == target)
        .map(|mv| (capture_gain(pos, mv), mv))
        .filter(|(gain, _)| *gain > 0)
        .max_by_key(|(gain, mv)| (*gain, std::cmp::Reverse(helpers::value(mv.role()))))
        .and_then(|(_, mv)| mv.from())
}

/// A piece or pawn that could be won before the move, and no longer can because the moved piece
/// guards it.
fn protects(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let threat = c.before.clone().swap_turn().ok()?;
    let (target, by) = ordered(fresh(c) & ours(b, us) & old.occupied(), us)
        .into_iter()
        .rev()
        .filter(|s| !is_lost_on(c.after, *s))
        .filter_map(|s| Some((s, winning_attacker(&threat, s)?)))
        .filter(|(s, by)| {
            old.piece_at(*s) == b.piece_at(*s)
                && b.piece_at(*by) == old.piece_at(*by)
                && b.attacks_from(*by).contains(*s)
        })
        .max_by_key(|(s, _)| b.role_at(*s).map(helpers::value))?;
    let spans = say(
        c,
        "protects",
        &[
            "the {a} now protects the {b} on {0}, which the {c} on {1} attacks.",
            "the {c} on {1} was attacking the {b} on {0}. The {a} on {2} now guards it.",
            "from {2} the {a} covers the {b} on {0} against the {c} on {1}.",
            "the {a} comes to the defence of the {b} on {0}, the target of the {c} on {1}.",
        ],
        &[target, by, c.to],
        vec![
            piece(c.moved.role),
            piece(b.role_at(target)?),
            piece(b.role_at(by)?),
        ],
    )?;
    Some(
        Candidate::new("protects", beside_capture(c, 60), spans)
            .mark(c.to, target)
            .mark(by, target),
    )
}

/// A piece, or a pawn that has crossed to the fourth rank, that nothing guarded before.
fn first_defender(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let target = ordered(fresh(c) & ours(b, us) & old.occupied(), us)
        .into_iter()
        .rev()
        .filter(|&s| {
            let far = relative_rank(us, s) >= 3;
            match b.role_at(s) {
                // A piece on its first rank waits; it does not need guarding.
                Some(Role::Knight | Role::Bishop | Role::Rook) => relative_rank(us, s) > 0,
                Some(Role::Pawn) => far,
                _ => false,
            }
        })
        .find(|&s| {
            old.piece_at(s) == b.piece_at(s)
                && old.attacks_to(s, us, old.occupied()).is_empty()
                && !is_lost_on(c.after, s)
        })?;
    let spans = say(
        c,
        "first defender",
        &[
            "the {a} on {1} gives the {b} on {0} its first defender.",
            "nothing guarded the {b} on {0} before. Now the {a} on {1} does.",
            "from {1} the {a} looks after the {b} on {0}, which had no defender.",
            "the {b} on {0} was undefended, and the {a} on {1} now covers it.",
        ],
        &[target, c.to],
        vec![piece(c.moved.role), piece(b.role_at(target)?)],
    )?;
    Some(Candidate::new("first defender", 41, spans).mark(c.to, target))
}

/// Another guard for something that is attacked at least as often as it was defended.
fn reinforces(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let count =
        |board: &Board, s: Square, side: Color| board.attacks_to(s, side, board.occupied()).count();
    let target = ordered(fresh(c) & ours(b, us) & old.occupied(), us)
        .into_iter()
        .rev()
        .find(|&s| {
            let guards = count(old, s, us);
            old.piece_at(s) == b.piece_at(s)
                && guards > 0
                && count(b, s, us) == guards + 1
                && count(b, s, !us) >= guards
                && !is_lost_on(c.after, s)
        })?;
    let spans = say(
        c,
        "reinforces",
        &[
            "the {a} on {1} adds a defender to the {b} on {0}, now attacked {c} and defended {d}.",
            "with the {a} on {1}, the {b} on {0} is attacked {c} and defended {d}.",
            "the {b} on {0} is attacked {c}. The {a} on {1} means it is now defended {d}.",
            "from {1} the {a} gives the {b} on {0} extra support: attacked {c}, defended {d}.",
        ],
        &[target, c.to],
        vec![
            piece(c.moved.role),
            piece(b.role_at(target)?),
            times(count(b, target, !us)),
            times(count(b, target, us)),
        ],
    )?;
    Some(Candidate::new("reinforces", 42, spans).mark(c.to, target))
}

fn times(n: usize) -> Prose {
    let template = match n {
        1 => "once",
        2 => "twice",
        _ => "{n} times",
    };
    prose::say(template, &Slots::default(), vec![("n", number(n))])
}

/// A pawn the moved piece could win next, and that was not to be won before.
fn pawn_target(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let next = c.after.clone().swap_turn().ok()?;
    let target = ordered(fresh(c) & b.pawns() & b.by_color(!us), us)
        .into_iter()
        .rev()
        .find(|&s| {
            !is_lost_on(c.before, s)
                && next.capture_moves().into_iter().any(|mv| {
                    mv.from() == Some(c.to) && mv.to() == s && capture_gain(&next, mv) > 0
                })
        })?;
    // A developing move is introduced as one, with the target under "More".
    let rank = if development_idea(c).is_some() {
        29
    } else {
        beside_capture(c, 53)
    };
    let defenders = b.attacks_to(target, !us, b.occupied()).count();
    let squares = [target, c.to];
    let spans = if defenders == 0 {
        say(
            c,
            "pawn target",
            &[
                "the {a} on {1} now attacks the pawn on {0}, which has no defender.",
                "from {1} the {a} goes after the undefended pawn on {0}.",
                "the pawn on {0} is undefended, and the {a} on {1} now attacks it.",
                "the {a} takes aim at the pawn on {0}. Nothing protects it.",
            ],
            &squares,
            vec![piece(c.moved.role)],
        )
    } else {
        let attackers = b.attacks_to(target, us, b.occupied()).count();
        if attackers <= defenders {
            return None;
        }
        say(
            c,
            "pawn pressure",
            &[
                "the {a} on {1} joins the attack on the pawn on {0}, now attacked {b} and defended {c}.",
                "with the {a} on {1}, the pawn on {0} is attacked {b} and defended only {c}.",
                "the {a} adds pressure on {0}. The pawn there is attacked {b} and defended {c}.",
                "the pawn on {0} is defended {c}. The {a} on {1} means it is now attacked {b}.",
            ],
            &squares,
            vec![piece(c.moved.role), times(attackers), times(defenders)],
        )
    }?;
    Some(Candidate::new("pawn target", rank, spans).mark(c.to, target))
}

fn blockade(c: &PositionChange<'_>) -> Option<Candidate> {
    let them = !c.moved.color;
    let b = c.after.board();
    let pawn = ordered(b.pawns() & b.by_color(them) & file_mask(c.to.file()), them)
        .into_iter()
        .find(|&p| {
            relative_rank(them, p) + 1 == relative_rank(them, c.to)
                && relative_rank(them, p) >= 3
                && is_front_passed_pawn(b, them, p)
        })?;
    if c.before.board().piece_at(pawn) != b.piece_at(pawn) {
        return None;
    }
    let spans = say(
        c,
        "blockade",
        &[
            "the {a} on {0} blocks the passed pawn on {1}.",
            "the passed pawn on {1} cannot advance while the {a} stands on {0}.",
            "the {a} settles on {0}, right in front of the passed pawn on {1}.",
            "on {0} the {a} stops the passed pawn on {1} from going any further.",
        ],
        &[c.to, pawn],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("blockade", 55, spans).mark(pawn, c.to))
}

/// Two pieces that work on the same line, aimed at something. Two rooks on a file have their own
/// idea.
fn battery(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let moves_along = |s: Square, straight: bool| match b.role_at(s) {
        Some(Role::Queen) => true,
        Some(Role::Rook) => straight,
        Some(Role::Bishop) => !straight,
        _ => false,
    };
    let king = b.king_of(!us)?;
    let mut found: Vec<(u8, Square, Square, Square)> = Vec::new();
    for other in ordered(b.attacks_from(c.to) & ours(b, us), us) {
        let straight = other.file() == c.to.file() || other.rank() == c.to.rank();
        if !moves_along(c.to, straight)
            || !moves_along(other, straight)
            || shakmaty::attacks::aligned(c.from, c.to, other)
            || (b.role_at(other) == Some(Role::Rook) && c.moved.role == Role::Rook)
        {
            continue;
        }
        for (rear, front) in [(c.to, other), (other, c.to)] {
            for target in ordered(b.attacks_from(front) & b.by_color(!us) & !b.kings(), us) {
                if shakmaty::attacks::between(rear, target).contains(front) {
                    let near = target.distance(king) == 1;
                    let piece = b.role_at(target) != Some(Role::Pawn);
                    let score = 2 * u8::from(near) + u8::from(piece);
                    found.push((score, rear, front, target));
                }
            }
        }
    }
    let best = found.iter().map(|f| f.0).max()?;
    let (score, rear, front, target) = found.into_iter().find(|f| f.0 == best)?;
    let spans = say(
        c,
        "battery",
        &[
            "the {a} on {0} lines up behind the {b} on {1}. Both aim at the {c} on {2}.",
            "the {a} on {0} and the {b} on {1} form a battery against the {c} on {2}.",
            "the {b} on {1} and the {a} on {0} now work on the same line, towards the {c} on {2}.",
            "with the {a} on {0} backing up the {b} on {1}, there is a battery pointed at the {c} on {2}.",
        ],
        &[rear, front, target],
        vec![
            piece(b.role_at(rear)?),
            piece(b.role_at(front)?),
            piece(b.role_at(target)?),
        ],
    )?;
    Some(
        Candidate::new("battery", if score > 0 { 52 } else { 44 }, spans)
            .mark(rear, front)
            .mark(front, target),
    )
}

fn rook_lift(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let king = sheltered_king(b, !us)?;
    if c.moved.role != Role::Rook
        || c.from.file() != c.to.file()
        || relative_rank(us, c.from) > 1
        || !(2..=3).contains(&relative_rank(us, c.to))
        || c.to.file().distance(king.file()) <= 1
        || (b.queens() & ours(b, us)).is_empty()
    {
        return None;
    }
    let swing = b.attacks_from(c.to) & Bitboard::from_rank(c.to.rank()) & !b.occupied();
    let goal = ordered(swing, us)
        .into_iter()
        .filter(|s| s.file().distance(king.file()) <= 1)
        .min_by_key(|s| s.file().distance(king.file()))?;
    let spans = say(
        c,
        "rook lift",
        &[
            "the rook lifts to {0} and can swing across to {1}, towards the king on {2}.",
            "a rook lift: from {0} the rook can reach {1}, on the side of the king on {2}.",
            "the rook leaves the back of the board for {0}. The rank is open as far as {1}, near the king on {2}.",
            "on {0} the rook is ready to slide over to {1} and join play against the king on {2}.",
        ],
        &[c.to, goal, king],
        vec![],
    )?;
    Some(Candidate::new("rook lift", 52, spans).mark(c.to, goal))
}

/// A square right next to the opposing king that the piece did not cover before.
fn king_pressure(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let king = b.king_of(!us)?;
    if c.phase == Phase::Endgame
        || relative_rank(!us, king) > 1
        || (b.queens() & ours(b, us)).is_empty()
    {
        return None;
    }
    let ring = shakmaty::attacks::king_attacks(king);
    let near = ordered(fresh(c) & ring & !ours(b, us), us);
    // A pawn next to the king is the natural target; an empty square is an entry.
    let pawn = near
        .iter()
        .copied()
        .find(|s| b.role_at(*s) == Some(Role::Pawn));
    let target = pawn.or_else(|| near.into_iter().find(|s| b.role_at(*s).is_none()))?;
    let what = if pawn.is_some() {
        "the pawn on "
    } else {
        "the square "
    };
    let spans = say(
        c,
        "king pressure",
        &[
            "from {0} the {a} eyes {b}{1}, right next to the king on {2}.",
            "the {a} on {0} now points at {b}{1}, beside the king on {2}.",
            "the {a} on {0} bears on {b}{1}, one step from the king on {2}.",
            "on {0} the {a} looks towards the king on {2} and has {b}{1} in its reach.",
        ],
        &[c.to, target, king],
        vec![piece(c.moved.role), word(what)],
    )?;
    Some(Candidate::new("king pressure", 46, spans).mark(c.to, target))
}

/// The most central of `squares`, at most two.
pub(super) fn notable(squares: Bitboard, us: Color) -> Vec<Square> {
    let mut list = ordered(squares, us);
    list.reverse();
    list.sort_by_key(|s| {
        CENTRE
            .iter()
            .map(|middle| middle.distance(*s))
            .min()
            .unwrap_or(0)
    });
    list.truncate(2);
    list
}

/// New squares worth naming: in the centre or in the other half, and not held by an enemy pawn.
fn useful_squares(c: &PositionChange<'_>) -> Bitboard {
    let us = c.moved.color;
    let b = c.after.board();
    let far: Bitboard = Square::ALL
        .into_iter()
        .filter(|s| relative_rank(us, *s) >= 4)
        .collect();
    let held: Bitboard = Square::ALL
        .into_iter()
        .filter(|s| (b.attacks_to(*s, !us, b.occupied()) & b.pawns()).any())
        .collect();
    fresh(c) & (far | centre()) & !held & !ours(b, us)
}

fn centralised(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.played.is_capture()
        || !centre().contains(c.to)
        || centre().contains(c.from)
        || !(matches!(c.moved.role, Role::Knight | Role::Bishop)
            || c.moved.role == Role::Queen && c.phase != Phase::Opening)
    {
        return None;
    }
    let [first, second] = notable(useful_squares(c), c.moved.color)[..] else {
        return None;
    };
    let spans = say(
        c,
        "centralised",
        &[
            "the {a} takes a central post on {0} and now covers {1} and {2}.",
            "on {0} the {a} stands in the centre, with {1} and {2} newly in its reach.",
            "the {a} moves into the centre. From {0} it covers {1} and {2}, which it did not before.",
            "the {a} is centralised on {0}, where it also controls {1} and {2}.",
        ],
        &[c.to, first, second],
        vec![piece(c.moved.role)],
    )?;
    Some(
        Candidate::new("centralised", 43, spans)
            .mark(c.to, first)
            .mark(c.to, second),
    )
}

/// Where a knight can go next that it could not reach before, and stay there.
fn knight_route(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.moved.role != Role::Knight || c.played.is_capture() {
        return None;
    }
    let us = c.moved.color;
    let next = c.after.clone().swap_turn().ok()?;
    let goals: Bitboard = next
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.from() == Some(c.to) && !mv.is_capture())
        .filter(|mv| {
            let to = mv.to();
            (3..=5).contains(&relative_rank(us, to))
                && matches!(to.file(), File::C | File::D | File::E | File::F)
                && fresh(c).contains(to)
        })
        .filter(|mv| {
            next.clone()
                .play(*mv)
                .is_ok_and(|then| !has_sound_capture_on(&then, mv.to()))
        })
        .map(|mv| mv.to())
        .collect();
    let goals = notable(goals, us);
    let goal = *goals.first()?;
    let spans = if let Some(&other) = goals.get(1) {
        say(
            c,
            "knight route choice",
            &[
                "from {0} the knight can continue to {1} or {2}.",
                "the knight goes to {0}, one jump away from {1} and {2}.",
                "the knight on {0} has {1} and {2} within reach.",
                "{1} and {2} are now one jump away for the knight on {0}.",
            ],
            &[c.to, goal, other],
            vec![],
        )
    } else {
        say(
            c,
            "knight route",
            &[
                "from {0} the knight can continue to {1}.",
                "the knight goes to {0}, one jump away from {1}.",
                "the knight on {0} now has {1} within reach.",
                "{0} is a stepping stone for the knight. {1} is its next possible stop.",
            ],
            &[c.to, goal],
            vec![],
        )
    }?;
    Some(Candidate::new("knight route", 37, spans).mark(c.to, goal))
}

/// The plainest thing to say about a quiet piece move: the squares it covers now.
fn new_squares(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.played.is_capture() {
        return None;
    }
    let [first, second] = notable(useful_squares(c), c.moved.color)[..] else {
        return None;
    };
    let spans = say(
        c,
        "new squares",
        &[
            "from {0} the {a} now covers {1} and {2}.",
            "the {a} goes to {0}, where it bears on {1} and {2}.",
            "on {0} the {a} reaches {1} and {2}, which it did not cover from {3}.",
            "the {a} leaves {3} for {0} and adds {1} and {2} to the squares it covers.",
        ],
        &[c.to, first, second, c.from],
        vec![piece(c.moved.role)],
    )?;
    // A developing move is introduced as one.
    let rank = if development_idea(c).is_some() {
        29
    } else {
        33
    };
    Some(
        Candidate::new("new squares", rank, spans)
            .mark(c.to, first)
            .mark(c.to, second),
    )
}

/// The piece stood in front of one of its own pawns.
fn way_cleared(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.played.is_capture() || c.from.file() == c.to.file() {
        return None;
    }
    let us = c.moved.color;
    let next = c.after.clone().swap_turn().ok()?;
    let pawn = next
        .legal_moves()
        .into_iter()
        .find(|mv| {
            mv.role() == Role::Pawn
                && mv.to() == c.from
                && !mv.is_capture()
                && mv
                    .from()
                    .is_some_and(|p| relative_rank(us, p) + 1 == relative_rank(us, c.from))
        })?
        .from()?;
    let spans = say(
        c,
        "way cleared",
        &[
            "the {a} makes way on {0}, so the pawn on {1} can advance.",
            "with the {a} gone from {0}, the pawn on {1} is free to move up.",
            "moving the {a} off {0} unblocks the pawn on {1}.",
            "the {a} no longer stands in front of the pawn on {1}.",
        ],
        &[c.from, pawn],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("way cleared", 32, spans).mark(pawn, c.from))
}
