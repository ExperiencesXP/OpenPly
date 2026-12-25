//! What a move gives up on the board. These are observations: the evaluation may have dropped for
//! another reason, and the wording never says otherwise.
use super::*;

pub(super) fn concessions(c: &PositionChange<'_>) -> Vec<Candidate> {
    [
        undefends(c),
        blockade_left(c),
        pair_given(c),
        king_squares(c),
        blocked_bishop(c),
        weak_square(c),
        moves_again(c),
        rim(c),
        rooks_cut(c),
        cover_given_up(c),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(super) fn loses_castling(c: &PositionChange<'_>) -> bool {
    let us = c.moved.color;
    c.phase != Phase::Endgame
        && !c.played.is_castle()
        && c.before.castles().has_color(us)
        && !c.after.castles().has_color(us)
        && (c.after.board().queens() & c.after.board().by_color(!us)).any()
}

/// The moved piece was guarding something that can be taken now.
fn undefends(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.after.is_check() || c.played.is_castle() {
        return None;
    }
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let earlier = c.before.clone().swap_turn().ok()?;
    let left = old.attacks_from(c.from) & !b.attacks_from(c.to) & ours(b, us) & !b.kings();
    let mut takes: Vec<Move> = c
        .after
        .capture_moves()
        .into_iter()
        .filter(|mv| {
            left.contains(mv.to())
                && old.piece_at(mv.to()) == b.piece_at(mv.to())
                && capture_gain(c.after, *mv) > 0
                && !is_lost_on(&earlier, mv.to())
        })
        .collect();
    takes.sort_by_key(|mv| {
        (
            std::cmp::Reverse(capture_gain(c.after, *mv)),
            helpers::value(mv.role()),
            mv.from().map(|s| (relative_rank(us, s), s.file())),
        )
    });
    let take = *takes.first()?;
    let target = take.to();
    let spans = say_move(
        c,
        "undefends",
        &[
            "the {a} no longer protects the {b} on {0}, so {san} is possible.",
            "the {a} was guarding the {b} on {0}. After it leaves {1}, {san} is possible.",
            "leaving {1} takes a defender away from the {b} on {0}, which allows {san}.",
            "the {b} on {0} had the {a} as a defender. With the {a} away from {1}, {san} takes it.",
        ],
        &[target, c.from],
        vec![piece(c.moved.role), piece(b.role_at(target)?)],
        Some(san_of(c.after, &uci_of(take))?),
    )?;
    let mut idea = Candidate::new("undefends", 50, spans);
    if let Some(from) = take.from() {
        idea.arrows.push(Arrow {
            from: from.to_string(),
            to: target.to_string(),
            color: ArrowColor::Blue,
        });
    }
    Some(idea)
}

fn blockade_left(c: &PositionChange<'_>) -> Option<Candidate> {
    let them = !c.moved.color;
    let b = c.after.board();
    if c.moved.role == Role::Pawn || c.before.is_check() {
        return None;
    }
    let pawn = c
        .after
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.role() == Role::Pawn && !mv.is_capture() && mv.to() == c.from)
        .filter_map(|mv| mv.from())
        .find(|p| {
            relative_rank(them, *p) + 1 == relative_rank(them, c.from)
                && relative_rank(them, *p) >= 3
                && is_front_passed_pawn(b, them, *p)
        })?;
    let spans = say(
        c,
        "blockade left",
        &[
            "the {a} leaves {0}, the square in front of the passed pawn on {1}.",
            "the {a} was blocking the passed pawn on {1}. Now the pawn can move to {0}.",
            "moving the {a} off {0} lets the passed pawn on {1} advance.",
            "with the {a} gone from {0}, nothing stands in front of the passed pawn on {1}.",
        ],
        &[c.from, pawn],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("blockade left", 49, spans).mark(pawn, c.from))
}

fn pair_given(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let taken = c.played.capture()?;
    if c.moved.role != Role::Bishop
        || taken == Role::Bishop
        || !has_both_bishops(c.before.board(), us)
        || !c.after.capture_moves().iter().any(|mv| mv.to() == c.to)
    {
        return None;
    }
    let other = (b.bishops() & ours(b, us) & !Bitboard::from(c.to)).single_square()?;
    let spans = say(
        c,
        "pair given",
        &[
            "the bishop takes the {a} on {0} and can be taken back, which costs {m} the bishop pair.",
            "after a recapture on {0}, {m} {m:have|has} only the bishop on {1} left.",
            "this gives up the bishop pair for the {a} on {0}.",
            "trading the bishop for the {a} on {0} leaves the bishop on {1} without its partner.",
        ],
        &[c.to, other],
        vec![piece(taken)],
    )?;
    Some(Candidate::new("pair given", 46, spans))
}

/// Squares beside the path of a pawn push that no pawn of its side can guard any more.
fn holes(c: &PositionChange<'_>) -> Vec<Square> {
    let us = c.moved.color;
    let b = c.after.board();
    if c.moved.role != Role::Pawn || c.played.is_capture() {
        return Vec::new();
    }
    let path = relative_rank(us, c.from) + 1..=relative_rank(us, c.to);
    let beside: Bitboard = neighbour_files(c.from.file())
        .into_iter()
        .filter(|s| path.contains(&relative_rank(us, *s)))
        .collect();
    // A pawn of its own on the square is cover enough.
    ordered(beside & !(b.pawns() & ours(b, us)), us)
        .into_iter()
        .filter(|s| {
            let guards = neighbour_files(s.file()) & b.pawns() & ours(b, us);
            guards
                .into_iter()
                .all(|p| relative_rank(us, p) >= relative_rank(us, *s))
        })
        .collect()
}

fn king_squares(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let king = sheltered_king(b, us)?;
    if (b.queens() & b.by_color(!us)).is_empty() || c.after.castles().has_color(us) {
        return None;
    }
    let near: Vec<Square> = holes(c)
        .into_iter()
        .filter(|s| s.distance(king) <= 2)
        .take(2)
        .collect();
    let first = *near.first()?;
    let spans = if let Some(&second) = near.get(1) {
        say(
            c,
            "king squares",
            &[
                "after the pawn leaves {0}, no pawn can guard {1} and {2} any more, close to the king on {3}.",
                "the pawn move weakens {1} and {2}, two squares near the king on {3}.",
                "{1} and {2} lose their last pawn guard, and the king on {3} stands close to them.",
                "with the pawn gone from {0}, the squares {1} and {2} near the king on {3} are out of reach for every pawn.",
            ],
            &[c.from, first, second, king],
            vec![],
        )
    } else {
        say(
            c,
            "king square",
            &[
                "after the pawn leaves {0}, no pawn can guard {1} any more, close to the king on {2}.",
                "the pawn move weakens {1}, a square near the king on {2}.",
                "{1} loses its last pawn guard, and the king on {2} stands close to it.",
                "with the pawn gone from {0}, the square {1} near the king on {2} is out of reach for every pawn.",
            ],
            &[c.from, first, king],
            vec![],
        )
    }?;
    Some(Candidate::new("king squares", 45, spans))
}

/// A hole in the middle that a knight or bishop of the other side could use.
fn weak_square(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let b = c.after.board();
    let hole = holes(c).into_iter().find(|s| {
        let bishops = b.bishops()
            & if s.is_light() {
                Bitboard::LIGHT_SQUARES
            } else {
                Bitboard::DARK_SQUARES
            };
        matches!(s.file(), File::C | File::D | File::E | File::F)
            && (2..=4).contains(&relative_rank(us, *s))
            && (b.by_color(!us) & (b.knights() | bishops)).any()
    })?;
    let spans = say(
        c,
        "weak square",
        &[
            "after the pawn leaves {0}, no pawn can guard {1} any more.",
            "the pawn move leaves a hole on {1}, a square no pawn can cover now.",
            "{1} loses its last pawn guard, so an enemy piece there could not be chased away by a pawn.",
            "with the pawn on {2}, the square {1} is out of reach for every pawn on that side.",
        ],
        &[c.from, hole, c.to],
        vec![],
    )?;
    Some(Candidate::new("weak square", 40, spans))
}

fn blocked_bishop(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    let (bishop, before, after) = ordered(b.bishops() & ours(b, us) & old.bishops(), us)
        .into_iter()
        .filter(|&s| s != c.to && old.attacks_from(s).contains(c.to))
        .map(|s| (s, reach(old, s), reach(b, s)))
        .filter(|(_, before, after)| after + 3 <= *before)
        .max_by_key(|(_, before, after)| before - after)?;
    let spans = say(
        c,
        "blocked bishop",
        &[
            "the {a} on {0} stands in the way of the bishop on {1}, which goes from {b} to {c}.",
            "with the {a} on {0}, the bishop on {1} reaches {c}, down from {b}.",
            "the {a} blocks the diagonal of the bishop on {1}. It had {b} and now has {c}.",
            "the bishop on {1} loses part of its diagonal to the {a} on {0}.",
        ],
        &[c.to, bishop],
        vec![
            piece(c.moved.role),
            squares_word(before),
            squares_word(after),
        ],
    )?;
    Some(Candidate::new("blocked bishop", 43, spans).mark(bishop, c.to))
}

/// A piece that is already out moves again while others wait on their first squares.
fn moves_again(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    if c.phase != Phase::Opening
        || c.played.is_capture()
        || c.after.is_check()
        || !matches!(c.moved.role, Role::Knight | Role::Bishop | Role::Queen)
        || (c.moved.role != Role::Queen && c.from.rank() == us.relative_rank(Rank::First))
    {
        return None;
    }
    let waiting = match home_minors(c.after.board(), us) {
        2 => "two",
        3 => "three",
        4 => "four",
        _ => return None,
    };
    // Stepping out of an attack is a reason of its own.
    let earlier = c.before.clone().swap_turn().ok()?;
    if is_lost_on(&earlier, c.from) {
        return None;
    }
    let spans = say(
        c,
        "moves again",
        &[
            "the {a} goes from {0} to {1} while {b} minor pieces still wait on their first squares.",
            "this spends a move on the {a}, with {b} minor pieces still at home.",
            "{b} minor pieces are still at home, and this turn goes to the {a}.",
            "the {a} moves to {1}, and {b} minor pieces have yet to join the game.",
        ],
        &[c.from, c.to],
        vec![piece(c.moved.role), word(waiting)],
    )?;
    Some(Candidate::new("moves again", 38, spans))
}

fn rim(c: &PositionChange<'_>) -> Option<Candidate> {
    let edge = |s: Square| matches!(s.file(), File::A | File::H);
    if c.moved.role != Role::Knight || c.played.is_capture() || !edge(c.to) || edge(c.from) {
        return None;
    }
    let lost = c.before.board().attacks_from(c.from) & centre();
    let lost = ordered(lost, c.moved.color);
    let first = *lost.first()?;
    let spans = if let Some(&second) = lost.get(1) {
        say(
            c,
            "knight on the rim",
            &[
                "the knight goes to the edge on {0} and gives up its hold on {1} and {2}.",
                "from the edge on {0} the knight no longer covers {1} and {2}.",
                "the knight leaves {3} for the side of the board, and {1} and {2} lose its cover.",
                "on {0} the knight is far from the centre. It covered {1} and {2} before.",
            ],
            &[c.to, first, second, c.from],
            vec![],
        )
    } else {
        say(
            c,
            "knight to the rim",
            &[
                "the knight goes to the edge on {0} and gives up its hold on {1}.",
                "from the edge on {0} the knight no longer covers {1}.",
                "the knight leaves {2} for the side of the board, and {1} loses its cover.",
                "on {0} the knight is far from the centre. It covered {1} before.",
            ],
            &[c.to, first, c.from],
            vec![],
        )
    }?;
    Some(Candidate::new("knight on the rim", 37, spans))
}

fn rooks_cut(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (first, last) = pieces::linked_rooks(c.before.board(), us)?;
    let b = c.after.board();
    // One of the two rooks moving is no wall between them.
    if c.moved.role == Role::Rook || !shakmaty::attacks::between(first, last).contains(c.to) {
        return None;
    }
    let spans = say(
        c,
        "rooks cut",
        &[
            "the {a} on {0} stands between the rooks on {1} and {2}.",
            "the rooks on {1} and {2} were connected. The {a} on {0} now separates them.",
            "with the {a} on {0}, the rooks on {1} and {2} no longer protect each other.",
            "the {a} goes to {0} and cuts the link between the rooks on {1} and {2}.",
        ],
        &[c.to, first, last],
        vec![piece(b.role_at(c.to)?)],
    )?;
    Some(Candidate::new("rooks cut", 39, spans))
}

/// The piece reaches fewer squares than before, and these are the ones that mattered most.
fn cover_given_up(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.moved.color;
    let (old, b) = (c.before.board(), c.after.board());
    if c.played.is_capture()
        || matches!(c.moved.role, Role::Pawn | Role::King)
        || reach(b, c.to) >= reach(old, c.from)
    {
        return None;
    }
    let far: Bitboard = Square::ALL
        .into_iter()
        .filter(|s| relative_rank(us, *s) >= 4)
        .collect();
    let gone = old.attacks_from(c.from) & !b.attacks_from(c.to) & (far | centre()) & !ours(b, us);
    let [first, second] = pieces::notable(gone, us)[..] else {
        return None;
    };
    let spans = say(
        c,
        "cover given up",
        &[
            "the {a} leaves {0} and no longer covers {1} and {2}.",
            "from {3} the {a} does less: {1} and {2} are no longer in its reach.",
            "moving the {a} from {0} to {3} gives up its control of {1} and {2}.",
            "on {0} the {a} covered {1} and {2}. From {3} it does not.",
        ],
        &[c.from, first, second, c.to],
        vec![piece(c.moved.role)],
    )?;
    Some(Candidate::new("cover given up", 34, spans))
}

/// What the engine's reply does that it could not do, or not as well, after the better move.
pub(super) fn allowed(c: &PositionChange<'_>, ctx: &PlyCtx) -> Option<Candidate> {
    let (san, uci) = ctx.engine_reply.clone()?;
    let reply = move_in(c.after, &uci)?;
    let (_, best) = ctx.best.as_ref()?;
    let better = c.before.clone().play(move_in(c.before, best)?).ok()?;
    let mut ideas = [gains_time(c.after, reply), pins_down(c.after, reply)];
    let elsewhere = move_in(&better, &uci).filter(|mv| mv.role() == reply.role());
    if let Some(same) = elsewhere {
        let known = [gains_time(&better, same), pins_down(&better, same)];
        for (idea, known) in ideas.iter_mut().zip(known) {
            if known.is_some() {
                *idea = None;
            }
        }
    }
    let then = c.after.clone().play(reply).ok()?;
    let mark = |mut idea: Candidate| {
        if let Some(from) = reply.from() {
            idea.arrows.push(Arrow {
                from: from.to_string(),
                to: reply.to().to_string(),
                color: ArrowColor::Blue,
            });
        }
        idea
    };
    if let Some(target) = ideas[0] {
        let spans = say_move(
            c,
            "allows tempo",
            &[
                "this allows {san}, which attacks the {a} on {0}.",
                "the answer {san} hits the {a} on {0}.",
                "{o} can reply {san} and attack the {a} on {0}.",
                "after {san} the {a} on {0} is under attack.",
            ],
            &[target],
            vec![piece(then.board().role_at(target)?)],
            Some((san, uci)),
        )?;
        return Some(mark(Candidate::new("allows tempo", 47, spans)));
    }
    if let Some(held) = ideas[1] {
        let spans = say_move(
            c,
            "allows pin",
            &[
                "this allows {san}, which pins the {a} on {0} to the king.",
                "the answer {san} pins the {a} on {0}, with the king behind it.",
                "{o} can reply {san}, and the {a} on {0} is pinned to the king.",
                "after {san} the {a} on {0} cannot leave its line, because of the king behind it.",
            ],
            &[held],
            vec![piece(then.board().role_at(held)?)],
            Some((san, uci)),
        )?;
        return Some(mark(Candidate::new("allows pin", 47, spans)));
    }
    // The square the reply uses was guarded by the piece that moved away.
    let to = reply.to();
    let guarded = c.before.board().attacks_from(c.from).contains(to)
        && !c.after.board().attacks_from(c.to).contains(to)
        && to != c.from;
    let safe_there = elsewhere.is_some_and(|mv| {
        better
            .clone()
            .play(mv)
            .is_ok_and(|then| !is_lost_on(&then, to))
    });
    if reply.is_capture()
        || !guarded
        || safe_there
        || is_lost_on(&then, to)
        || better.board().piece_at(c.from) != c.before.board().piece_at(c.from)
    {
        return None;
    }
    let spans = say_move(
        c,
        "square freed",
        &[
            "the {a} no longer guards {0}, and {san} makes use of it.",
            "on {1} the {a} kept {0} covered. Now {san} is possible.",
            "with the {a} gone from {1}, the square {0} is open for {san}.",
            "leaving {1} gives up control of {0}, which allows {san}.",
        ],
        &[to, c.from],
        vec![piece(c.moved.role)],
        Some((san, uci)),
    )?;
    Some(mark(Candidate::new("square freed", 46, spans)))
}

/// The most valuable piece that the move `mv` threatens to win and that was not to be won before.
fn gains_time(pos: &Chess, mv: Move) -> Option<Square> {
    if mv.is_capture() || mv.is_castle() {
        return None;
    }
    let them = pos.turn();
    let after = pos.clone().play(mv).ok()?;
    if is_lost_on(&after, mv.to()) {
        return None;
    }
    let next = after.clone().swap_turn().ok()?;
    let mut hit: Vec<Square> = next
        .capture_moves()
        .into_iter()
        .filter(|cap| {
            cap.from() == Some(mv.to())
                && cap.capture().is_some_and(|role| role != Role::Pawn)
                && capture_gain(&next, *cap) > 0
                && !is_lost_on(pos, cap.to())
        })
        .map(|cap| cap.to())
        .collect();
    hit.sort_by_key(|s| {
        (
            std::cmp::Reverse(after.board().role_at(*s).map(helpers::value)),
            relative_rank(them, *s),
            s.file(),
        )
    });
    hit.first().copied()
}

/// The knight, bishop, rook or queen that `mv` pins to its king.
fn pins_down(pos: &Chess, mv: Move) -> Option<Square> {
    let side = !pos.turn();
    let after = pos.clone().play(mv).ok()?;
    if is_lost_on(&after, mv.to()) {
        return None;
    }
    pieces::pins(after.board(), side)
        .into_iter()
        .find(|(held, by)| *by == mv.to() && after.board().role_at(*held) != Some(Role::Pawn))
        .map(|(held, _)| held)
}
